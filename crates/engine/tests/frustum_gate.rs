//! Chunk frustum culling, slice 3 (raster mesh-time, D1=A) —
//! `crates/engine/tests/frustum_gate.rs`.
//!
//! The plan's slice-3 gates (§3 Slice 3) plus the raster
//! pixel-identity check slice 5 will demand of both renderers:
//!
//! (i)   the slice-1 unit cases, run as integration tests
//!       against the shipped module;
//! (ii)  a mesh-level gate on the sample scene and a wire city
//!       scene: with a frustum that contains the whole scene,
//!       `culled_chunks == 0` and quads == the unculled baseline;
//! (iii) with the default camera on the city scene,
//!       `culled_chunks` is at least the slice-0 measured floor
//!       (138 culled, 6 kept) and quads drop by at least the
//!       measured fraction;
//! (iv)  a camera pointed away from the scene culls everything
//!       except chunks containing / straddling the eye, and the
//!       resulting mesh is empty or near-empty without panicking
//!       on an empty `PassMeshes`;
//! (v)   raster pixel identity: the culled capture at the
//!       default city camera is 0 mismatched pixels vs the
//!       unculled preparation rendered through the same world
//!       pass.
//!
//! Note on (iv)'s camera: the plan says "yaw 180 from the
//! default", which is the away-facing yaw only when "the
//! default" is `OrbitCamera::default()` (target the origin,
//! looking south into the city at yaw 0, north off-map at yaw
//! 180). From the slice-0 default camera (target the SW
//! corner (2,141), yaw 0) the away-facing yaw is 0 itself —
//! yaw 180 from there looks north INTO the city and keeps 33
//! chunks (slice 0 measured). So (iv) uses the plan's literal
//! camera (target origin, yaw 180) AND a true-empty camera
//! (target far south of the city, looking further south),
//! and (iii)'s default camera is the slice-0 one.

use std::path::PathBuf;
use std::sync::Mutex;

use glam::Vec3;
use mesher::scale::WorldScale;

use engine::camera::OrbitCamera;
use engine::capture::{CaptureArgs, RendererKind};
use engine::cutaway::CutawayMode;
use engine::frame::{self};
use engine::frustum::{ChunkAabb, Frustum};
use engine::render::{self, Renderer, CAPTURE_FORMAT};
use engine::scene_prep::{prepare_raster_sample_v, prepare_raster_wire};
use engine::wire::WireScene;

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn loud_skip(gate: &str, reason: &str) {
    let banner = format!(
        "================================================================\n\
         {gate}: NOT RUN — {reason}\n\
         This run proves NOTHING about slice 3. The gate only\n\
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
                label: Some("frustum-gate-device"),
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

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn defs_path() -> PathBuf {
    root().join("tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    root().join(format!("crates/sim/scenes/{name}.toml"))
}

/// The wire city (144x144, 12x12 chunks) with no props, trees,
/// textures or lighting — the untextured no-props arm of
/// `prepare_raster_wire`, deterministic, no asset dependencies.
fn city_wire() -> WireScene {
    let reg = sim::DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = sim::Scene::load_file(&scene_path("city")).expect("city scene loads");
    let mut world = sim::World::from_scene(&reg, &scene).expect("city world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    // Bind the resolver: it borrows `defs`, and a tail-expression
    // temporary would drop after `defs` (E0597).
    let resolver = engine::wire::palette_resolver(&defs);
    WireScene::from_wire(&defs, &snap, &resolver, None)
}

/// `visible_levels` covering the wire world's whole z window,
/// so the gate compares culling, never a cutaway difference.
fn city_visible(wire: &WireScene) -> Vec<i32> {
    let levels = wire
        .map
        .chunks
        .values()
        .map(|c| c.levels)
        .max()
        .unwrap_or(0) as i32;
    CutawayMode::HideAbove(0).visible_levels(wire.min_game_z + levels - 1)
}

/// The slice-0 default camera: player tile (2,141) at the SW
/// corner, yaw 0 (looking grid-south, off-map), pitch 45, d28.
fn city_default_camera() -> OrbitCamera {
    OrbitCamera::new(Vec3::new(2.0, 1.0, -141.0))
}

fn frustum_16_9(cam: &OrbitCamera) -> Frustum {
    Frustum::from_camera(cam, 16.0 / 9.0)
}

fn count_mismatched(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    assert_eq!(a.dimensions(), b.dimensions(), "frame sizes differ");
    a.pixels().zip(b.pixels()).filter(|(p, q)| p != q).count()
}

/// The `render_frame_inner` raster world pass, in-test: sky pass
/// + world draw, no overlays — exactly the composition the
/// capture path runs for a world-only capture (neutral sky, no
/// emitters, no textures). Used to render an *un*culled
/// preparation through the same pass the culled capture takes,
/// so (v) compares pixels, not mesh counts.
fn compose_world(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    meshes: &mesher::mesh::PassMeshes,
    camera: &OrbitCamera,
    size: (u32, u32),
) -> image::RgbaImage {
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
    let gpu_meshes = renderer.upload(device, meshes);
    let color_texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("frustum-gate-color"),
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
    let (_depth_texture, depth_view) = render::create_depth_texture(device, size);
    renderer.draw(device, queue, &gpu_meshes, &color_view, &depth_view);
    let (img, _) =
        frame::readback_rgba(device, queue, &color_texture, size).expect("gate readback");
    img
}

// ---------------------------------------------------------------------
// (i) Slice-1 unit cases, as integration tests
// ---------------------------------------------------------------------

#[test]
fn unit_plane_extraction_known_camera() {
    let f = frustum_16_9(&OrbitCamera::default());
    let planes = f.planes();
    // Hand-computed in f64 (slice 1): left plane normal and
    // distance, near plane normal and distance.
    let tol = 2e-3;
    let n = planes[0].normal;
    assert!(
        (n.x - 0.697835).abs() <= tol
            && (n.y - -0.506471).abs() <= tol
            && (n.z - -0.506471).abs() <= tol,
        "left normal {n:?}"
    );
    assert!((planes[0].distance - 20.055234).abs() <= tol);
    let n = planes[4].normal;
    assert!(
        (n.x - 0.0).abs() <= tol
            && (n.y - -0.707107).abs() <= tol
            && (n.z - -0.707107).abs() <= tol,
        "near normal {n:?}"
    );
    assert!((planes[4].distance - 27.9).abs() <= tol);
    for p in planes {
        assert!((p.normal.length() - 1.0).abs() <= 1e-5, "unit normals");
    }
}

#[test]
fn unit_near_plane_probe_and_aabb_cases() {
    let mut cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
    cam.yaw_deg = 45.0;
    let f = frustum_16_9(&cam);
    let eye = cam.eye();
    let forward = (cam.target - eye).normalize();
    // Near-plane probe (slice 0 audit §4): 0.05 in front of the
    // eye is before the near plane (0.1) and must be outside.
    assert!(f.contains_point(cam.target));
    assert!(f.contains_point(eye + forward * 5.0));
    assert!(f.contains_point(eye + forward * 0.2));
    assert!(!f.contains_point(eye + forward * 0.05));
    assert!(!f.contains_point(eye - forward * 5.0));
    assert!(!f.contains_point(eye + forward * 700.0));
    // AABB: fully inside, fully outside each plane, straddling,
    // behind the camera, containing the eye, degenerate point.
    let cam0 = OrbitCamera::default();
    let f0 = frustum_16_9(&cam0);
    let (right, _) = cam0.ground_axes();
    let fwd0 = (cam0.target - cam0.eye()).normalize();
    let up = Vec3::new(0.0, 0.70710678, -0.70710678);
    let around = |c: Vec3, h: f32| (c - Vec3::splat(h), c + Vec3::splat(h));
    let (mn, mx) = around(Vec3::ZERO, 1.0);
    assert!(f0.intersects_aabb(mn, mx), "box at target is inside");
    let (mn, mx) = around(cam0.target - right * 200.0, 5.0);
    assert!(!f0.intersects_aabb(mn, mx), "past the left plane");
    let (mn, mx) = around(cam0.target + right * 200.0, 5.0);
    assert!(!f0.intersects_aabb(mn, mx), "past the right plane");
    let (mn, mx) = around(cam0.target + up * 200.0, 5.0);
    assert!(!f0.intersects_aabb(mn, mx), "past the top plane");
    let (mn, mx) = around(cam0.target - up * 200.0, 5.0);
    assert!(!f0.intersects_aabb(mn, mx), "past the bottom plane");
    let (mn, mx) = around(cam0.eye() + fwd0 * 0.05, 0.01);
    assert!(!f0.intersects_aabb(mn, mx), "before the near plane");
    let (mn, mx) = around(cam0.eye() + fwd0 * 700.0, 5.0);
    assert!(!f0.intersects_aabb(mn, mx), "past the far plane");
    let (mn, mx) = (
        cam0.target + right * 20.0 - Vec3::splat(2.0),
        cam0.target + right * 40.0 + Vec3::splat(2.0),
    );
    assert!(f0.intersects_aabb(mn, mx), "straddling the right plane");
    let (mn, mx) = around(cam0.eye() - fwd0 * 10.0, 1.0);
    assert!(!f0.intersects_aabb(mn, mx), "behind the camera");
    let (mn, mx) = around(cam0.eye(), 5.0);
    assert!(f0.intersects_aabb(mn, mx), "box containing the eye");
    assert!(f0.intersects_aabb(Vec3::ZERO, Vec3::ZERO), "degenerate at target");
    assert!(
        !f0.intersects_aabb(cam0.eye(), cam0.eye()),
        "degenerate at the eye is before the near plane"
    );
}

#[test]
fn unit_y_z_sign_regression() {
    // Slice 0 measured kept-chunk sets, city target (2,141),
    // 3 levels, 144 chunks. A flipped y→z sign keeps the north
    // edge at yaw 0 instead of the south edge.
    let cam = city_default_camera();
    let f = frustum_16_9(&cam);
    let scale = WorldScale::default();
    let mut kept = Vec::new();
    for cx in 0..12 {
        for cy in 0..12 {
            let (min, max) = ChunkAabb::for_chunk([cx, cy], 3, scale);
            if f.intersects_aabb(min, max) {
                kept.push([cx, cy]);
            }
        }
    }
    assert_eq!(
        kept,
        vec![[0, 10], [0, 11], [1, 10], [1, 11], [2, 10], [2, 11]],
        "yaw 0 must keep exactly the six south-edge chunks"
    );
    let mut cam180 = city_default_camera();
    cam180.yaw_deg = 180.0;
    let f180 = frustum_16_9(&cam180);
    let mut kept180 = Vec::new();
    for cx in 0..12 {
        for cy in 0..12 {
            let (min, max) = ChunkAabb::for_chunk([cx, cy], 3, scale);
            if f180.intersects_aabb(min, max) {
                kept180.push([cx, cy]);
            }
        }
    }
    assert_eq!(kept180.len(), 33, "yaw 180 must keep 33 chunks");
}

// ---------------------------------------------------------------------
// (ii) A frustum containing the whole scene culls nothing
// ---------------------------------------------------------------------

#[test]
fn whole_scene_frustum_culls_nothing_sample() {
    let visible = [0];
    let (_, unculled, _) =
        prepare_raster_sample_v(&visible, None, None, None).expect("sample prep");
    // Top-down from max distance: the 24x24 sample (2x2 chunks)
    // is far inside the frustum.
    let mut cam = OrbitCamera::new(Vec3::new(12.0, 1.0, -12.0));
    cam.pitch_deg = 85.0;
    cam.distance = 160.0;
    let f = frustum_16_9(&cam);
    let (_, culled, _) =
        prepare_raster_sample_v(&visible, None, None, Some(&f)).expect("sample prep culled");
    println!(
        "sample whole-scene: unculled quads {}, culled quads {}, culled_chunks {}",
        unculled.quads, culled.quads, culled.culled_chunks
    );
    assert_eq!(culled.culled_chunks, 0, "whole-scene frustum culls nothing");
    assert_eq!(culled.quads, unculled.quads, "quads == unculled baseline");
    assert_eq!(culled.chunks, unculled.chunks);
}

#[test]
fn whole_scene_frustum_culls_nothing_city() {
    let wire = city_wire();
    let visible = city_visible(&wire);
    let (_, unculled, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, None).expect("city prep");
    // Top-down from max distance over the city centre: the whole
    // 144x144 city is inside the frustum.
    let mut cam = OrbitCamera::new(Vec3::new(72.0, 1.0, -72.0));
    cam.pitch_deg = 85.0;
    cam.distance = 160.0;
    let f = frustum_16_9(&cam);
    let (_, culled, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, Some(&f)).expect("city prep");
    println!(
        "city whole-scene: unculled chunks {} quads {}, culled chunks {} quads {}, culled_chunks {}",
        unculled.chunks, unculled.quads, culled.chunks, culled.quads, culled.culled_chunks
    );
    assert_eq!(culled.culled_chunks, 0, "whole-scene frustum culls nothing");
    assert_eq!(culled.quads, unculled.quads, "quads == unculled baseline");
    assert_eq!(culled.chunks, unculled.chunks);
}

// ---------------------------------------------------------------------
// (iii) Default city camera: slice-0 floor
// ---------------------------------------------------------------------

#[test]
fn city_default_camera_culls_138() {
    let wire = city_wire();
    let visible = city_visible(&wire);
    let (_, unculled, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, None).expect("city prep");
    let f = frustum_16_9(&city_default_camera());
    let (_, culled, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, Some(&f)).expect("city prep");
    println!(
        "city default: unculled chunks {} quads {}, culled chunks {} quads {}, culled_chunks {}",
        unculled.chunks, unculled.quads, culled.chunks, culled.quads, culled.culled_chunks
    );
    assert_eq!(
        culled.culled_chunks, 138,
        "slice-0 floor: 138 culled, 6 kept"
    );
    assert_eq!(culled.chunks, 6, "exactly the six south-edge chunks meshed");
    assert!(
        culled.quads * 4 <= unculled.quads,
        "quads must drop by at least 3/4 (culled {} vs unculled {})",
        culled.quads,
        unculled.quads
    );
}

// ---------------------------------------------------------------------
// (iv) Camera pointed away: near-empty mesh, no panic
// ---------------------------------------------------------------------

#[test]
fn camera_pointed_away_culls_nearly_everything() {
    let wire = city_wire();
    let visible = city_visible(&wire);
    let (_, unculled, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, None).expect("city prep");
    // The plan's literal camera: target the origin (NW corner),
    // yaw 180 — looking grid-north, off-map. Only chunks
    // containing / straddling the eye survive.
    let mut cam = OrbitCamera::new(Vec3::ZERO);
    cam.yaw_deg = 180.0;
    let f = frustum_16_9(&cam);
    let (_, culled, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, Some(&f)).expect("city prep");
    println!(
        "city yaw-180-from-origin: unculled quads {}, culled quads {}, culled_chunks {}, chunks {}",
        unculled.quads, culled.quads, culled.culled_chunks, culled.chunks
    );
    assert!(
        culled.culled_chunks >= 130,
        "away-facing camera culls nearly everything (culled {})",
        culled.culled_chunks
    );
    assert!(
        culled.quads * 10 <= unculled.quads,
        "away-facing quads near-empty (culled {} vs unculled {})",
        culled.quads,
        unculled.quads
    );
}

#[test]
fn camera_far_outside_looking_away_meshes_nothing() {
    let wire = city_wire();
    let visible = city_visible(&wire);
    // Target far south of the city (y=200 > 144), looking further
    // south: no chunk AABB can intersect the frustum.
    let cam = OrbitCamera::new(Vec3::new(72.0, 1.0, -200.0));
    let f = frustum_16_9(&cam);
    let (meshes, stats, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, Some(&f)).expect("city prep");
    println!(
        "city far-away: culled_chunks {}, chunks {}, quads {}",
        stats.culled_chunks, stats.chunks, stats.quads
    );
    assert_eq!(stats.culled_chunks, 144, "every chunk culled");
    assert_eq!(stats.chunks, 0, "no chunk meshed");
    assert_eq!(stats.quads, 0, "no quads");
    assert!(
        meshes.meshes.iter().all(|m| m.is_empty()),
        "empty PassMeshes, not a partial one"
    );
}

#[test]
fn empty_mesh_uploads_and_draws_sky_only() {
    let _guard = gpu_lock();
    let Some((device, queue, _name)) = gpu() else {
        loud_skip("frustum empty-mesh draw", "no wgpu adapter available");
        return;
    };
    let wire = city_wire();
    let visible = city_visible(&wire);
    let cam = OrbitCamera::new(Vec3::new(72.0, 1.0, -200.0));
    let f = frustum_16_9(&cam);
    let (meshes, stats, _) =
        prepare_raster_wire(&visible, &wire, None, None, None, Some(&f)).expect("city prep");
    assert_eq!(stats.quads, 0);
    // The upload path skips empty meshes — assert it, do not
    // assume it — and drawing the empty set is just the sky pass.
    let renderer = Renderer::new(&device, CAPTURE_FORMAT);
    let gpu_meshes = renderer.upload(&device, &meshes);
    assert!(gpu_meshes.is_empty(), "upload of empty meshes is empty");
    let size = (320, 180);
    let img = compose_world(&device, &queue, &meshes, &cam, size);
    assert_eq!(img.dimensions(), size);
    let centre = img.get_pixel(160, 90).0;
    assert_ne!(centre, [0, 0, 0, 0], "sky-only frame is not blank");
    println!("empty draw: sky-only frame ok, centre pixel {centre:?}");
}

// ---------------------------------------------------------------------
// (v) Raster pixel identity at the default city camera
// ---------------------------------------------------------------------

#[test]
fn raster_culled_capture_is_pixel_identical() {
    let _guard = gpu_lock();
    let Some((device, queue, _name)) = gpu() else {
        loud_skip("frustum pixel identity", "no wgpu adapter available");
        return;
    };
    let wire = city_wire();
    let visible = city_visible(&wire);
    let cam = city_default_camera();
    let size = (320, 180);
    let cutaway_z = wire.min_game_z
        + wire
            .map
            .chunks
            .values()
            .map(|c| c.levels)
            .max()
            .unwrap_or(0) as i32
        - 1;
    let args = CaptureArgs {
        snapshot: "wire".to_string(),
        wire: Some(wire),
        renderer: RendererKind::Raster,
        size,
        camera_target: (2.0, 141.0),
        yaw_deg: 0.0,
        pitch_deg: 45.0,
        distance: 28.0,
        cutaway_z,
        ..CaptureArgs::default()
    };
    // (a) The real capture path (which now always culls).
    let outcome = frame::render_frame(&device, &queue, &args).expect("culled render_frame");
    let (capture_img, _) =
        frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
            .expect("capture readback");
    println!(
        "pixel identity: capture stats {:?}",
        outcome.stats.mesh_stats
    );
    // (b) The same culled preparation, through the in-test world
    // pass — this validates the harness against the real path.
    let wire_ref = args.wire.as_ref().expect("wire seated");
    let f = frustum_16_9(&cam);
    let (culled_meshes, culled_stats, _) =
        prepare_raster_wire(&visible, wire_ref, None, None, None, Some(&f))
            .expect("culled prep");
    let harness_img = compose_world(&device, &queue, &culled_meshes, &cam, size);
    let harness_mismatch = count_mismatched(&capture_img, &harness_img);
    println!(
        "pixel identity: harness-vs-capture {harness_mismatch} mismatched px, culled_chunks {}",
        culled_stats.culled_chunks
    );
    assert_eq!(
        harness_mismatch, 0,
        "in-test composition must reproduce the capture path exactly"
    );
    // (c) The unculled preparation, same pass, same camera.
    let (unculled_meshes, unculled_stats, _) =
        prepare_raster_wire(&visible, wire_ref, None, None, None, None).expect("unculled prep");
    let unculled_img = compose_world(&device, &queue, &unculled_meshes, &cam, size);
    let mismatch = count_mismatched(&capture_img, &unculled_img);
    println!(
        "pixel identity: culled vs unculled {mismatch} mismatched px \
         (culled quads {} vs unculled quads {}, culled_chunks {})",
        culled_stats.quads, unculled_stats.quads, culled_stats.culled_chunks
    );
    assert_eq!(
        mismatch, 0,
        "culled vs unculled raster capture must be pixel-identical"
    );
}
