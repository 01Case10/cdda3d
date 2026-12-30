//! Chunk frustum culling, slice 4 (billboards + fx, D3=A) —
//! `crates/engine/tests/frustum_overlay_gate.rs`.
//!
//! The plan's slice-4 gates (§3 Slice 4), reusing the slice-1
//! `Frustum` for the overlay passes that composite over the world
//! frame — the only per-frame world cost the live RT loop still
//! pays in full:
//!
//! (i)   an entity behind the camera never reaches `build_frame`
//!       (asserted on the filtered list, not on pixels);
//! (ii)  a tall entity with feet off-screen but head on-screen
//!       is kept (the two-point test's whole point);
//! (iii) a wide sprite at the screen edge is kept even when its
//!       anchor AND its top point are both outside the frustum
//!       — the probe that decides the filter's shape (see below);
//! (iv)  the filter keeps every actually-visible entity of the
//!       fixture crowd at the default camera (ground truth: the
//!       built instance's corners projected to NDC, an
//!       independent path from the `Frustum` type);
//! (v)   an fx instance fully behind the camera / off-screen is
//!       filtered before the field pass, and one straddling a
//!       plane is kept (sphere test);
//! (vi)  the billboard + fx capture with culling is pixel-
//!       identical to the unculled capture (production
//!       `render_frame` vs an in-test unfiltered reference that
//!       replays the same world + overlay draws).
//!
//! On (iii) — the shape question. The plan specifies the
//! two-point test (anchor or top inside). A billboard is a
//! camera-facing quad, not a point: the hulk's sprite is 2 tiles
//! wide, so its anchor can sit just outside the left plane while
//! up to a tile of sprite is still on-screen. The literal
//! two-point form would cull that hulk and pop it at the screen
//! edge. Test (iii) is the probe: it searches for exactly that
//! configuration (anchor + top outside, a built corner inside
//! NDC) and demands the filter keep it. If the two-point form
//! fails (iii), the filter must test the quad's extent instead
//! (its world AABB against the frustum — a superset of the
//! two-point kept set, so (i)/(ii)/(iv) still hold), and the
//! deviation is the probe's verdict, not a guess.
//!
//! GPU halves serialize on a lock and skip LOUDLY when no wgpu
//! adapter exists, mirroring frustum_gate.rs. Run standalone
//! with --nocapture: GPU suites go vacuous under parallel
//! adapter contention.

use std::sync::Mutex;

use billboard::atlas::fixture_atlas;
use billboard::instance::{instance_corners, item_instances, tile_feet, FakeEntity};
use billboard::render::{AlphaMode, BillboardPass, Camera as BbCamera};
use glam::Vec3;

use engine::camera::OrbitCamera;
use engine::capture::CaptureArgs;
use engine::cutaway::CutawayMode;
use engine::frame::{self, BillboardScene};
use engine::frustum::Frustum;
use engine::fxwire;
use engine::render::{self, Renderer, CAPTURE_FORMAT};
use engine::scene_prep::prepare_raster_house_v;
use fx::render::FieldInstGpu;

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn loud_skip(gate: &str, reason: &str) {
    let banner = format!(
        "================================================================\n\
         {gate}: NOT RUN — {reason}\n\
         This run proves NOTHING about slice 4. The gate only\n\
         counts on a machine with a wgpu adapter (lavapipe counts).\n\
         ================================================================"
    );
    eprintln!("{banner}");
    println!("{banner}");
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    pollster::block_on(async {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .ok()?;
        let name = adapter.get_info().name.clone();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("frustum-overlay-gate-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()?;
        Some((device, queue, name))
    })
}

/// Project a world point to NDC. `None` = behind the camera
/// (clip w <= 0), which no on-screen point can be.
fn project_ndc(vp: glam::Mat4, p: Vec3) -> Option<Vec3> {
    let clip = vp * p.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    Some(Vec3::new(clip.x, clip.y, clip.z) / clip.w)
}

fn in_ndc(ndc: Vec3) -> bool {
    (-1.0..=1.0).contains(&ndc.x) && (-1.0..=1.0).contains(&ndc.y) && (0.0..=1.0).contains(&ndc.z)
}

/// The sprite's top height above its anchor, in world units,
/// computed from the atlas alone (no pixel work): the union of
/// the base + overlay layer rects in tile-pixel space, whose top
/// edge is `min offset_y`; the canvas top sits
/// `(32 - min_y) / 32` above the feet line. `None` = no layer
/// resolves (the composite would be a 1x1 transparent image).
fn sprite_top_height(atlas: &billboard::atlas::SpriteAtlas, e: &FakeEntity) -> Option<f32> {
    let mut ids = vec![e.sprite_id.clone()];
    ids.extend(e.overlays.iter().cloned());
    let mut min_oy: Option<i32> = None;
    for id in &ids {
        if let Some(uv) = atlas.get_resolved(id) {
            min_oy = Some(min_oy.map_or(uv.offset_y, |m: i32| m.min(uv.offset_y)));
        }
    }
    min_oy.map(|oy| (32.0 - oy as f32) / 32.0)
}

fn bb_camera(cam: &OrbitCamera) -> BbCamera {
    BbCamera {
        target: cam.target,
        yaw_deg: cam.yaw_deg,
        pitch_deg: cam.pitch_deg,
        distance: cam.distance,
    }
}

/// The engine camera `render_frame` will use for these args
/// (mirrors the frame's own construction).
fn cam_for(args: &CaptureArgs) -> OrbitCamera {
    let mut camera = OrbitCamera::new(Vec3::new(args.camera_target.0, 1.0, -args.camera_target.1));
    camera.yaw_deg = args.yaw_deg;
    camera.pitch_deg = args.pitch_deg;
    camera.distance = args.distance;
    camera.clamp();
    camera
}

fn count_mismatched(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    assert_eq!(a.dimensions(), b.dimensions(), "frame sizes differ");
    a.pixels().zip(b.pixels()).filter(|(p, q)| p != q).count()
}

// ---------------------------------------------------------------------
// (i) An entity behind the camera never reaches build_frame
// ---------------------------------------------------------------------

#[test]
fn billboard_entity_behind_camera_never_reaches_build_frame() {
    let atlas = fixture_atlas();
    let cam = OrbitCamera::default();
    let frustum = Frustum::from_camera(&cam, 16.0 / 9.0);
    let vp = cam.view_projection(16.0 / 9.0);
    // Search tiles for one whose anchor projects behind the
    // camera (clip w <= 0) and one in view, so the case is found
    // by geometry, not by a hand-picked tile that might stop
    // being behind the camera if the default moves.
    let mut behind: Option<FakeEntity> = None;
    let mut visible: Option<FakeEntity> = None;
    // Level-0 tiles can only be behind the default camera ~40
    // tiles north of it (the eye sits ~20 up, so a ground tile
    // needs p.y + p.z > ~40 to fall behind the camera plane) —
    // hence the wide range.
    'search: for x in -60..60 {
        for y in -60..60 {
            let e = FakeEntity::creature(1, "mon_zombie", [x, y, 0]);
            let anchor = tile_feet(e.pos);
            match project_ndc(vp, anchor) {
                None => {
                    if behind.is_none() {
                        behind = Some(e);
                    }
                }
                Some(ndc) => {
                    if in_ndc(ndc) && visible.is_none() {
                        visible = Some(e);
                    }
                }
            }
            if behind.is_some() && visible.is_some() {
                break 'search;
            }
        }
    }
    let behind = behind.expect("no tile found behind the default camera");
    let visible = visible.expect("no tile found in view of the default camera");
    println!(
        "behind tile {:?}, visible tile {:?}",
        behind.pos, visible.pos
    );
    // Both points of the behind entity are outside (its top is
    // 1 tile above its anchor, still behind the camera).
    assert!(!frustum.contains_point(tile_feet(behind.pos)));
    assert!(!frustum.contains_point(tile_feet(behind.pos) + Vec3::Y));
    let scene = BillboardScene {
        atlas: atlas.clone(),
        entities: vec![behind.clone(), visible.clone()],
        items: Vec::new(),
        time_s: 0.0,
        decorations: Vec::new(),
        decor_atlas: None,
        base_lift: 0.0,
    };
    let kept = frame::filter_billboard_entities(&scene, &frustum, cam.eye());
    println!("kept {} of 2 entities", kept.len());
    assert_eq!(kept.len(), 1, "the behind-camera entity must be filtered");
    assert_eq!(kept[0].id, visible.id);
    assert_eq!(kept[0].pos, visible.pos);
    // The kept list is exactly what build_frame receives: one
    // instance, no shadow work for the culled entity.
    let built = billboard::scene::build_frame(&scene.atlas, &kept, &bb_camera(&cam), 0.0);
    assert_eq!(built.instances.len(), 1, "build_frame must see 1 entity");
    assert_eq!(built.instances[0].entity_id, visible.id);
}

// ---------------------------------------------------------------------
// (ii) A tall entity with feet off-screen but head on-screen is kept
// ---------------------------------------------------------------------

#[test]
fn billboard_tall_entity_feet_off_head_on_is_kept() {
    let atlas = fixture_atlas();
    // The hulk is 2 tiles tall (offset -32 in tile-pixel space).
    let hulk = FakeEntity::creature(7, "mon_hulk", [6, 6, 0]);
    let height = sprite_top_height(&atlas, &hulk).expect("hulk resolves in the fixture atlas");
    assert!(
        (height - 2.0).abs() < 1e-6,
        "hulk top must be 2.0 above its anchor, got {height}"
    );
    // Search camera pitch/yaw and tiles for a configuration
    // where the anchor is below the bottom plane (NDC y < -1)
    // while the top point is on-screen. The search is the
    // construction: no hand-picked camera is trusted.
    let mut found: Option<(OrbitCamera, FakeEntity)> = None;
    // The feet-off window is narrow and sits near the eye's
    // ground position (up to ~26 tiles from the target at pitch
    // 20), not near the target — hence the wide tile range.
    'search: for pitch in [20.0, 30.0, 45.0, 60.0, 75.0, 85.0] {
        for yaw in (0..360).step_by(15) {
            for x in -30..30 {
                for y in -30..30 {
                    let mut cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
                    cam.yaw_deg = yaw as f32;
                    cam.pitch_deg = pitch;
                    cam.distance = 28.0;
                    cam.clamp();
                    let vp = cam.view_projection(16.0 / 9.0);
                    let e = FakeEntity::creature(7, "mon_hulk", [x, y, 0]);
                    let anchor = tile_feet(e.pos);
                    let top = anchor + Vec3::Y * height;
                    let anchor_ndc = project_ndc(vp, anchor);
                    let top_ndc = project_ndc(vp, top);
                    let anchor_below = matches!(anchor_ndc, Some(n) if n.y < -1.0);
                    let top_in = matches!(top_ndc, Some(n) if in_ndc(n));
                    if anchor_below && top_in {
                        found = Some((cam, e));
                        break 'search;
                    }
                }
            }
        }
    }
    let (cam, e) = found.expect("no feet-off/head-on configuration found in the search");
    let frustum = Frustum::from_camera(&cam, 16.0 / 9.0);
    let anchor = tile_feet(e.pos);
    assert!(
        !frustum.contains_point(anchor),
        "anchor must be outside the frustum at {:?}",
        e.pos
    );
    assert!(
        frustum.contains_point(anchor + Vec3::Y * height),
        "top must be inside the frustum at {:?}",
        e.pos
    );
    println!(
        "tall case: hulk at {:?}, yaw {}, pitch {}",
        e.pos, cam.yaw_deg, cam.pitch_deg
    );
    let scene = BillboardScene {
        atlas,
        entities: vec![e.clone()],
        items: Vec::new(),
        time_s: 0.0,
        decorations: Vec::new(),
        decor_atlas: None,
        base_lift: 0.0,
    };
    let kept = frame::filter_billboard_entities(&scene, &frustum, cam.eye());
    assert_eq!(
        kept.len(),
        1,
        "a tall entity whose head is on-screen must be kept"
    );
    assert_eq!(kept[0].pos, e.pos);
}

// ---------------------------------------------------------------------
// (iii) A wide sprite at the screen edge is kept (the shape probe)
// ---------------------------------------------------------------------

#[test]
fn billboard_wide_sprite_at_screen_edge_is_kept() {
    let atlas = fixture_atlas();
    let hulk = FakeEntity::creature(7, "mon_hulk", [6, 6, 0]);
    let height = sprite_top_height(&atlas, &hulk).expect("hulk resolves");
    // Sweep yaw and tiles for a hulk whose anchor AND top are
    // both outside the frustum, while a built corner of its quad
    // is still on-screen in NDC — the configuration where the
    // literal two-point test culls a visible sprite.
    let mut found: Option<(OrbitCamera, FakeEntity)> = None;
    // The target sits at the centre of the view, so tiles near
    // it never approach an edge — the sweep must cover tiles
    // ~25 tiles out, where the frustum's side planes actually
    // fall. Candidates are pruned by plane distance first (the
    // anchor outside exactly one side plane, by less than the
    // hulk's half-width) so build_frame only runs a few times.
    'search: for yaw in (0..360).step_by(2) {
        for x in -30..30 {
            for y in -30..30 {
                let mut cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
                cam.yaw_deg = yaw as f32;
                cam.pitch_deg = 45.0;
                cam.distance = 28.0;
                cam.clamp();
                let frustum = Frustum::from_camera(&cam, 16.0 / 9.0);
                let e = FakeEntity::creature(7, "mon_hulk", [x, y, 0]);
                let anchor = tile_feet(e.pos);
                let top = anchor + Vec3::Y * height;
                if frustum.contains_point(anchor) || frustum.contains_point(top) {
                    continue;
                }
                let dists: Vec<f32> = frustum
                    .planes()
                    .iter()
                    .map(|pl| pl.distance_to(anchor))
                    .collect();
                let outside: Vec<usize> = dists
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| **d < -1e-3)
                    .map(|(i, _)| i)
                    .collect();
                // Exactly one side plane (left 0 / right 1), and
                // the anchor less than the hulk's half-width
                // (1.0) outside it — otherwise no corner can
                // reach back inside.
                if outside.len() != 1 || (outside[0] != 0 && outside[0] != 1) {
                    continue;
                }
                if dists[outside[0]] < -1.0 {
                    continue;
                }
                // Ground truth, independent of the Frustum type:
                // build the real instance and project its corners.
                let built = billboard::scene::build_frame(
                    &atlas,
                    std::slice::from_ref(&e),
                    &bb_camera(&cam),
                    0.0,
                );
                assert_eq!(built.instances.len(), 1);
                let inst = &built.instances[0];
                let vp = cam.view_projection(16.0 / 9.0);
                let any_corner_in = instance_corners(inst, cam.eye())
                    .iter()
                    .any(|c| matches!(project_ndc(vp, *c), Some(n) if in_ndc(n)));
                if any_corner_in {
                    found = Some((cam, e));
                    break 'search;
                }
            }
        }
    }
    let (cam, e) =
        found.expect("probe found no edge case — widen the sweep, do not pass vacuously");
    let frustum = Frustum::from_camera(&cam, 16.0 / 9.0);
    println!(
        "wide-sprite case: hulk at {:?}, yaw {} — anchor and top outside, a corner on-screen",
        e.pos, cam.yaw_deg
    );
    let scene = BillboardScene {
        atlas,
        entities: vec![e.clone()],
        items: Vec::new(),
        time_s: 0.0,
        decorations: Vec::new(),
        decor_atlas: None,
        base_lift: 0.0,
    };
    let kept = frame::filter_billboard_entities(&scene, &frustum, cam.eye());
    assert_eq!(
        kept.len(),
        1,
        "a hulk with a corner on-screen must be kept even though its anchor and top are outside"
    );
}

// ---------------------------------------------------------------------
// (iv) Every actually-visible crowd entity is kept
// ---------------------------------------------------------------------

#[test]
fn billboard_filter_keeps_every_visible_crowd_entity() {
    let scene = BillboardScene::fixture_crowd();
    let mut args = CaptureArgs {
        size: (320, 180),
        camera_target: (6.0, 6.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 28.0,
        cutaway_z: 0,
        ..CaptureArgs::default()
    };
    args.fx_post = false;
    let cam = cam_for(&args);
    let frustum = Frustum::from_camera(&cam, 320.0 / 180.0);
    let vp = cam.view_projection(320.0 / 180.0);
    // Ground truth: build the real instances (lifted, as drawn)
    // and project anchor + corners to NDC.
    let built = billboard::scene::build_frame(
        &scene.atlas,
        &scene.entities,
        &bb_camera(&cam),
        scene.time_s,
    );
    let mut visible_ids = Vec::new();
    for inst in &built.instances {
        let mut lifted = inst.clone();
        lifted.anchor.y += scene.base_lift;
        let anchor_in = matches!(project_ndc(vp, lifted.anchor), Some(n) if in_ndc(n));
        let corner_in = instance_corners(&lifted, cam.eye())
            .iter()
            .any(|c| matches!(project_ndc(vp, *c), Some(n) if in_ndc(n)));
        if anchor_in || corner_in {
            visible_ids.push(inst.entity_id);
        }
    }
    let kept = frame::filter_billboard_entities(&scene, &frustum, cam.eye());
    let kept_ids: Vec<u64> = kept.iter().map(|e| e.id).collect();
    println!(
        "crowd: {} entities, {} visible by NDC, {} kept",
        scene.entities.len(),
        visible_ids.len(),
        kept_ids.len()
    );
    for id in &visible_ids {
        assert!(
            kept_ids.contains(id),
            "entity {id} is visible by NDC projection but the filter dropped it"
        );
    }
}

// ---------------------------------------------------------------------
// (v) Fx sphere test: behind culled, straddling kept
// ---------------------------------------------------------------------

fn field_inst(center: [f32; 3], size: f32) -> FieldInstGpu {
    FieldInstGpu {
        center,
        size,
        base_color: [1.0, 0.5, 0.0],
        density: 0.85,
        emissive: [0.0; 3],
        emissive_strength: 0.0,
        noise_scale: 3.0,
        noise_speed: 1.5,
        class_id: 0,
        seed: 0.0,
        drift: [0.0; 3],
        heat: 0.0,
        link: 0.0,
        _pad: [0.0; 3],
    }
}

#[test]
fn fx_instance_behind_camera_filtered_straddling_kept() {
    let cam = OrbitCamera::default();
    let frustum = Frustum::from_camera(&cam, 16.0 / 9.0);
    let eye = cam.eye();
    let forward = (cam.target - eye).normalize();
    let (right, _) = cam.ground_axes();
    // Well behind the camera: 10 tiles back along the view axis,
    // far beyond the sphere radius (size 1.6).
    let behind = field_inst((eye - forward * 10.0).to_array(), 1.6);
    // Just behind the near plane: 0.05 in front of the eye is
    // 0.05 behind the near plane (0.1) — inside the sphere
    // radius, so the volume straddles the plane and is kept.
    let straddling = field_inst((eye + forward * 0.05).to_array(), 1.6);
    // Dead centre of the view.
    let inside = field_inst(cam.target.to_array(), 1.6);
    // Far off to the side, beyond the sphere radius.
    let off_side = field_inst((cam.target + right * 100.0).to_array(), 1.6);
    // A large volume whose centre is outside but whose sphere
    // reaches in: centre 3 tiles past the far side of the
    // target, radius 10.
    let big_reach = field_inst((cam.target + right * 3.0).to_array(), 10.0);
    assert!(
        !fxwire::field_instance_visible(&behind, &frustum),
        "instance 10 tiles behind the camera must be filtered"
    );
    assert!(
        fxwire::field_instance_visible(&straddling, &frustum),
        "instance straddling the near plane must be kept"
    );
    assert!(
        fxwire::field_instance_visible(&inside, &frustum),
        "instance at the target must be kept"
    );
    assert!(
        !fxwire::field_instance_visible(&off_side, &frustum),
        "instance 100 tiles off-axis must be filtered"
    );
    // The big sphere's centre is outside the frustum (past the
    // right plane at the target's depth by ~3 tiles) but its
    // radius reaches back in — kept only if the radius really
    // bridges the gap; assert what the plane distances say
    // rather than assuming: it is kept iff every plane distance
    // is >= -10.
    let big_expected = frustum
        .planes()
        .iter()
        .all(|pl| pl.distance_to(Vec3::from_array(big_reach.center)) >= -10.0);
    assert_eq!(
        fxwire::field_instance_visible(&big_reach, &frustum),
        big_expected,
        "large sphere kept iff its radius bridges every plane"
    );
    // The sphere predicate agrees with the frustum's own sphere
    // test at the same radius.
    for inst in [&behind, &straddling, &inside, &off_side] {
        assert_eq!(
            fxwire::field_instance_visible(inst, &frustum),
            frustum.intersects_sphere(Vec3::from_array(inst.center), inst.size),
            "fx predicate must match Frustum::intersects_sphere at radius = size"
        );
    }
}

// ---------------------------------------------------------------------
// (vi) Pixel identity: production vs unfiltered reference
// ---------------------------------------------------------------------

/// The raster world pass, in-test, returning the color + depth
/// textures the overlay draws need — the same preparation and
/// the same frustum the production capture uses, so the two arms
/// differ only in the overlay filter.
fn render_world(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera: &OrbitCamera,
    size: (u32, u32),
    frustum: &Frustum,
) -> (wgpu::Texture, wgpu::Texture) {
    let visible = CutawayMode::HideAbove(0).visible_levels(0);
    let (meshes, _mstats, spec) =
        prepare_raster_house_v(&visible, None, None, Some(frustum)).expect("house meshes");
    let mut renderer = Renderer::new(device, CAPTURE_FORMAT);
    let aspect = size.0 as f32 / size.1 as f32;
    let view_proj = camera.view_projection(aspect);
    renderer.set_view_projection(queue, view_proj, camera.eye());
    renderer.set_sky(
        queue,
        &lighting::SkyUniforms::neutral(),
        view_proj.inverse(),
        size,
    );
    renderer.set_emitters(queue, &lighting::EmitterUniforms::empty());
    if let Some(spec) = &spec {
        renderer.set_textures(device, queue, spec);
    }
    let gpu_meshes = renderer.upload(device, &meshes);
    let color_texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("overlay-gate-color"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: CAPTURE_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let color_view = color_texture.create_view(&Default::default());
    let (depth_texture, depth_view) = render::create_depth_texture(device, size);
    renderer.draw(device, queue, &gpu_meshes, &color_view, &depth_view);
    (color_texture, depth_texture)
}

/// One billboard draw over an existing color+depth pair — a
/// verbatim replay of `draw_billboards`' drawing half, so the
/// reference arm differs from production only in the entity
/// list it is handed (unfiltered vs the production filter).
fn draw_billboards_copy(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &BillboardScene,
    entities: &[FakeEntity],
    camera: &OrbitCamera,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    size: (u32, u32),
) {
    let bb_cam = bb_camera(camera);
    let built = billboard::scene::build_frame(&scene.atlas, entities, &bb_cam, scene.time_s);
    let mut built = built;
    let lift = scene.base_lift;
    for inst in &mut built.instances {
        inst.anchor.y += lift;
    }
    for sh in &mut built.shadows {
        sh.center.y += lift;
    }
    let aspect = size.0 as f32 / size.1.max(1) as f32;
    let view_proj = camera.view_projection(aspect);
    let eye = camera.eye();
    let mut pass = BillboardPass::new(device, CAPTURE_FORMAT, render::DEPTH_FORMAT);
    pass.prepare_with_view_proj(
        device,
        queue,
        view_proj,
        eye,
        scene.time_s,
        &built.packed,
        &built.instances,
        &built.shadows,
    );
    draw_billboard_pass_copy(device, queue, &pass, color_view, depth_view);
    if !scene.items.is_empty() {
        let mut inst: Vec<_> = scene
            .items
            .iter()
            .flat_map(|items| item_instances(items, &scene.atlas, eye))
            .collect();
        for i in &mut inst {
            i.anchor.y += lift;
        }
        if !inst.is_empty() {
            pass.prepare_with_view_proj(
                device,
                queue,
                view_proj,
                eye,
                scene.time_s,
                &scene.atlas.image,
                &inst,
                &[],
            );
            draw_billboard_pass_copy(device, queue, &pass, color_view, depth_view);
        }
    }
    if !scene.decorations.is_empty() {
        let datlas = scene.decor_atlas.as_ref().unwrap_or(&scene.atlas);
        let mut inst = billboard::decor::decoration_instances(&scene.decorations, datlas, eye);
        for i in &mut inst {
            i.anchor.y += lift;
        }
        if !inst.is_empty() {
            pass.prepare_with_view_proj(
                device,
                queue,
                view_proj,
                eye,
                scene.time_s,
                &datlas.image,
                &inst,
                &[],
            );
            draw_billboard_pass_copy(device, queue, &pass, color_view, depth_view);
        }
    }
}

fn draw_billboard_pass_copy(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pass: &BillboardPass,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("overlay-gate-billboard-encoder"),
    });
    {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay-gate-billboard-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.draw(&mut rpass, AlphaMode::Blend);
    }
    queue.submit([encoder.finish()]);
}

/// The fx field draw, in-test — the same instances, sort, depth
/// copy and FieldPass draw `composite_overlays` runs, so the
/// reference arm differs from production only in the instance
/// list (unfiltered vs the production filter).
fn draw_fields_copy(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    instances: &[FieldInstGpu],
    camera: &OrbitCamera,
    color_texture: &wgpu::Texture,
    depth_texture: &wgpu::Texture,
    depth_view: &wgpu::TextureView,
    size: (u32, u32),
    fx_time: f32,
) {
    if instances.is_empty() {
        return;
    }
    let aspect = size.0 as f32 / size.1 as f32;
    let depth_copy = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("overlay-gate-depth-copy"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: render::DEPTH_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let depth_copy_view = depth_copy.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("overlay-gate-depth-copy-encoder"),
    });
    encoder.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            texture: depth_texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyTextureInfo {
            texture: &depth_copy,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let color_view = color_texture.create_view(&Default::default());
    let pass = fx::passes::FieldPass::new(device, CAPTURE_FORMAT, render::DEPTH_FORMAT);
    let uniforms = fx::passes::FieldUniforms::new(
        camera.view_projection(aspect),
        camera.eye(),
        fx_time,
        fx::passes::soft_fade_z(camera.distance, 0.35),
    );
    let prepared = pass.prepare(device, instances, &uniforms, &depth_copy_view);
    pass.draw(device, queue, &prepared, &color_view, depth_view);
}

fn overlay_args() -> CaptureArgs {
    let mut args = CaptureArgs {
        size: (320, 180),
        camera_target: (6.0, 6.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 28.0,
        cutaway_z: 0,
        ..CaptureArgs::default()
    };
    args.fx_post = false;
    args.effects_defs = Some(fx::effect::demo_defs());
    args.fx_fields = true;
    // The fixture crowd, plus off-screen extras the filter must
    // drop: zombies behind the camera and a hulk far off-map, so
    // the pixel test exercises a real cull, not a no-op. Items
    // are dropped from the scene (they are not filtered — out of
    // scope for this slice) so `stats.billboards` counts
    // entities only and the test can assert the filtered count.
    let mut scene = BillboardScene::fixture_crowd();
    scene.items.clear();
    scene
        .entities
        .push(FakeEntity::creature(101, "mon_zombie", [6, -20, 0]));
    scene
        .entities
        .push(FakeEntity::creature(102, "mon_zombie", [-20, 6, 0]));
    scene
        .entities
        .push(FakeEntity::creature(103, "mon_hulk", [40, 40, 0]));
    args.billboards = Some(scene);
    args
}

/// One camera's pixel-identity check: production `render_frame`
/// (filter active) vs an in-test unfiltered reference (the same
/// world pass, then the same overlay draws with every instance /
/// entity), plus a filtered-copy replay that validates the
/// reference itself. Returns (entities kept, fx instances kept,
/// fx instances total) for the caller's vacuity asserts.
fn check_pixel_identity(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    label: &str,
) -> (usize, usize, usize) {
    let size = args.size;
    let cam = cam_for(args);
    let frustum = Frustum::from_camera(&cam, size.0 as f32 / size.1 as f32);
    let scene = args.billboards.as_ref().expect("billboard scene seated");

    // Production: the real capture path, filter active.
    let outcome = frame::render_frame(device, queue, args).expect("render_frame");
    let (prod_img, _) = frame::readback_rgba(device, queue, &outcome.texture, outcome.size)
        .expect("readback production");
    let kept = frame::filter_billboard_entities(scene, &frustum, cam.eye());
    println!(
        "{label}: production billboards drawn {}, filter kept {} of {} entities",
        outcome.stats.billboards,
        kept.len(),
        scene.entities.len()
    );
    assert_eq!(
        outcome.stats.billboards as usize,
        kept.len(),
        "{label}: production must draw exactly the filtered entity count (items empty)"
    );

    // Reference, unfiltered: the same world pass, then the same
    // overlay draws with every instance / entity.
    let fields = fxwire::fake_house_fields(&fx::effect::demo_defs()).expect("fake house fields");
    let mut all_instances = fxwire::sorted_instances(&fields, cam.eye());
    fxwire::sort_instances(&mut all_instances, cam.eye());
    let (color, depth) = render_world(device, queue, &cam, size, &frustum);
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    draw_fields_copy(
        device,
        queue,
        &all_instances,
        &cam,
        &color,
        &depth,
        &depth_view,
        size,
        args.fx_time,
    );
    draw_billboards_copy(
        device,
        queue,
        scene,
        &scene.entities,
        &cam,
        &color_view,
        &depth_view,
        size,
    );
    let (unfiltered_img, _) =
        frame::readback_rgba(device, queue, &color, size).expect("readback unfiltered reference");
    let mismatched = count_mismatched(&prod_img, &unfiltered_img);
    println!("{label}: production vs unfiltered reference: {mismatched} mismatched px");
    assert_eq!(
        mismatched, 0,
        "{label}: culled overlay capture must be pixel-identical to the unculled capture"
    );

    // The copy itself is faithful: the same reference replay
    // with the filtered lists must reproduce production exactly.
    let mut kept_instances: Vec<FieldInstGpu> = all_instances
        .iter()
        .filter(|i| fxwire::field_instance_visible(i, &frustum))
        .cloned()
        .collect();
    fxwire::sort_instances(&mut kept_instances, cam.eye());
    let (color2, depth2) = render_world(device, queue, &cam, size, &frustum);
    let color_view2 = color2.create_view(&Default::default());
    let depth_view2 = depth2.create_view(&Default::default());
    draw_fields_copy(
        device,
        queue,
        &kept_instances,
        &cam,
        &color2,
        &depth2,
        &depth_view2,
        size,
        args.fx_time,
    );
    draw_billboards_copy(
        device,
        queue,
        scene,
        &kept,
        &cam,
        &color_view2,
        &depth_view2,
        size,
    );
    let (filtered_copy_img, _) =
        frame::readback_rgba(device, queue, &color2, size).expect("readback filtered copy");
    let copy_mismatched = count_mismatched(&prod_img, &filtered_copy_img);
    println!("{label}: production vs filtered-copy replay: {copy_mismatched} mismatched px");
    assert_eq!(
        copy_mismatched, 0,
        "{label}: the in-test replay must reproduce production exactly, or the reference proves nothing"
    );
    println!(
        "{label}: fx instances kept {} of {}",
        kept_instances.len(),
        all_instances.len()
    );
    (kept.len(), kept_instances.len(), all_instances.len())
}

#[test]
fn overlay_capture_pixel_identical() {
    let _guard = gpu_lock();
    let Some((device, queue, _name)) = gpu() else {
        loud_skip("overlay pixel identity", "no wgpu adapter available");
        return;
    };
    let args = overlay_args();
    // Default camera: the house in view, two of the three
    // off-screen extras culled — the mixed case.
    let (kept, _kept_fx, total_fx) = check_pixel_identity(&device, &queue, &args, "yaw 45");
    assert!(
        kept < args.billboards.as_ref().unwrap().entities.len(),
        "the default camera must actually cull something, or the pixel test is vacuous"
    );
    // Mixed camera: at the default camera no field is culled
    // at all (the fields sit at the target, the centre of every
    // view — yaw alone can never cull them), so the fx pixel
    // check would be vacuous there. Search for a camera that
    // splits the field set — some fields culled, some kept —
    // using the public predicate, then run the pixel check at
    // it. The search is the construction: no hand-picked camera
    // is trusted.
    let fields = fxwire::fake_house_fields(&fx::effect::demo_defs()).expect("fake house fields");
    let mut mixed: Option<CaptureArgs> = None;
    'search: for tx in (0..44).step_by(4) {
        for ty in (0..44).step_by(4) {
            for yaw in (0..360).step_by(45) {
                for distance in [2.0, 8.0, 28.0] {
                    let mut cam = OrbitCamera::new(Vec3::new(tx as f32, 1.0, -(ty as f32)));
                    cam.yaw_deg = yaw as f32;
                    cam.pitch_deg = 45.0;
                    cam.distance = distance;
                    cam.clamp();
                    let frustum =
                        Frustum::from_camera(&cam, args.size.0 as f32 / args.size.1 as f32);
                    let instances = fxwire::sorted_instances(&fields, cam.eye());
                    let kept_fx = instances
                        .iter()
                        .filter(|i| fxwire::field_instance_visible(i, &frustum))
                        .count();
                    if kept_fx > 0 && kept_fx < instances.len() {
                        let mut mixed_args = args.clone();
                        mixed_args.camera_target = (tx as f32, ty as f32);
                        mixed_args.yaw_deg = yaw as f32;
                        mixed_args.distance = distance;
                        mixed = Some(mixed_args);
                        println!(
                            "mixed-fx camera: target ({tx},{ty}) yaw {yaw} d{distance}: \
                             fx kept {kept_fx} of {}",
                            instances.len()
                        );
                        break 'search;
                    }
                }
            }
        }
    }
    let mixed = mixed.expect("no camera found that splits the field set");
    let (kept_rev, kept_fx_rev, _) = check_pixel_identity(&device, &queue, &mixed, "mixed fx");
    assert!(
        kept_fx_rev < total_fx,
        "the mixed camera must cull at least one field, or its fx check is vacuous"
    );
    assert!(
        kept_rev < args.billboards.as_ref().unwrap().entities.len(),
        "the mixed camera must cull at least one entity"
    );
    println!("mixed fx: fx kept {kept_fx_rev} of {total_fx}, entities kept {kept_rev}");

    // Guard against a vacuous pass: the overlays must actually
    // draw something in the default-camera scene.
    let size = args.size;
    let cam = cam_for(&args);
    let frustum = Frustum::from_camera(&cam, size.0 as f32 / size.1 as f32);
    let outcome = frame::render_frame(&device, &queue, &args).expect("render_frame");
    let (prod_img, _) = frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
        .expect("readback production");
    let (color3, _) = render_world(&device, &queue, &cam, size, &frustum);
    let (world_only_img, _) =
        frame::readback_rgba(&device, &queue, &color3, size).expect("readback world-only");
    let overlay_pixels = count_mismatched(&prod_img, &world_only_img);
    println!("overlays change {overlay_pixels} px vs world-only");
    assert!(
        overlay_pixels > 100,
        "overlays must visibly change the frame, or the pixel test is vacuous"
    );
}
