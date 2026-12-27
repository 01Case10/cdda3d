//! Chunk frustum culling, slice 5 — sign-off captures + perf
//! gates (plan §3 Slice 5).
//!
//! What already existed (slices 2–4, untextured, fewer cameras):
//! `frustum_gate.rs` (raster city default pixel identity),
//! `frustum_rt_gate.rs` (RT city yaws/d160/lit/pan/props pixel
//! identity), `frustum_overlay_gate.rs` (billboards+fx pixel
//! identity). This file is the sign-off layer on top and does
//! not re-assert those suites wholesale:
//!
//! - TEXTURED (ultica_run1 seated) city wire scene, both
//!   renderers, at the full slice-0 camera set: default
//!   (target (2,141), yaw 45, pitch 45, d28), yaw 0/90/180/270,
//!   pitch 20/85, d2, d160, centre-pan (target (72,72)).
//!   Raster culled vs unculled (`None`) and RT pruned vs the
//!   live cached full tree must both be 0 mismatched pixels at
//!   every camera.
//! - Textured sample fixture + textured street_block wire
//!   scene, both renderers, default + zoomed-in cameras.
//! - Kept-count floors per camera (slice 0 §1): default culled
//!   138, yaw-180 111, centre-pan 89, d160 78 — asserted in
//!   the raster renderer here and in the geometry table; the
//!   RT renderer asserts them untextured in `frustum_rt_gate`.
//!   The textured RT city runs with snapshot lighting seated
//!   (the realistic live posture): the unlit textured
//!   full-city tree build OOM-killed twice on this VM
//!   (>5 GiB peak), and the lit BLANK mask pre-drops unseen
//!   chunks, so its culled count is reported, not pinned.
//!   NOTE: the plan's slice-5 wording says culled
//!   at max zoom-out is "near zero"; the slice-0 measurement
//!   contradicts that (d160 keeps 66 of 144, culled 78), so
//!   this gate asserts the measured 78 and flags the wording
//!   as wrong rather than forcing a near-zero assertion.
//! - Frame-cost proxy, gated on measured quantities only:
//!   chunks meshed / quads / vertices (raster), leaves / nodes
//!   (RT). `build_ms` is printed, never asserted (slice-2
//!   deviation: it covers world build + variant prep and
//!   lavapipe noise exceeds the tree-build saving). RT live
//!   non-result, recorded explicitly: live trace time is NOT
//!   expected to move — tracing was already one ray per pixel
//!   with coarse slab rejection; the prune only cheapens
//!   one-shot capture builds. No live frame-time win is
//!   claimed from lavapipe timings.
//! - RT live (cached path, passes `None`) frames are
//!   byte-identical to a one-shot full-tree (`None`) render at
//!   the same camera, and panning never rebuilds.
//!
//! Sign-off captures: when `FRUSTUM_SIGNOFF_DIR` is set, the
//! city tests also write textured PNGs (640x360, culled/pruned
//! production path) for default / yaw-180 / d160 in both
//! renderers, and the sample/wire test writes its captures
//! there too. Unset (normal gate runs) nothing is written.

use std::path::PathBuf;
use std::sync::Mutex;

use glam::Vec3;

use engine::camera::OrbitCamera;
use engine::capture::{CaptureArgs, RendererKind};
use engine::cutaway::CutawayMode;
use engine::frame;
use engine::frustum::Frustum;
use engine::render::{self, Renderer, CAPTURE_FORMAT};
use engine::rt::{render_rt_frame, render_rt_frame_cached, RtFrameOut, RtSceneCache};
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
         This run proves NOTHING about slice 5. The gate only\n\
         counts on a machine with a wgpu adapter (lavapipe counts)\n\
         and the ultica_run1 table seated.\n\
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
                label: Some("frustum-signoff-gate-device"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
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

fn ultica_dir() -> PathBuf {
    root().join("assets/ultica_run1")
}

fn wire_scene(name: &str) -> WireScene {
    let reg = sim::DefRegistry::load(&root().join("tools/sim-defs/generated/defs.json"))
        .expect("registry loads");
    let scene = sim::Scene::load_file(&root().join(format!("crates/sim/scenes/{name}.toml")))
        .expect("scene loads");
    let mut world = sim::World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let resolver = engine::wire::palette_resolver(&defs);
    WireScene::from_wire(&defs, &snap, &resolver, None)
}

/// Wire scene with snapshot lighting seated — the realistic
/// live posture. The RT city sign-off uses this: the UNLIT
/// textured full-city tree build OOM-killed twice on this VM
/// (>5 GiB peak at 6 GiB shared; the fine world stamps fences
/// + vehicles across all 144 chunks), while the lit build's
/// BLANK mask airs unseen tiles before the tree build, as the
/// live path always does. The 138-chunk kept-count floor in
/// the RT renderer is already proven untextured by
/// `frustum_rt_gate` and geometrically by the table test
/// below; the lit textured culled count is smaller (the mask
/// pre-drops unseen chunks) and is reported, not pinned.
fn wire_scene_lit(name: &str) -> WireScene {
    let reg = sim::DefRegistry::load(&root().join("tools/sim-defs/generated/defs.json"))
        .expect("registry loads");
    let scene = sim::Scene::load_file(&root().join(format!("crates/sim/scenes/{name}.toml")))
        .expect("scene loads");
    let mut world = sim::World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let resolver = engine::wire::palette_resolver(&defs);
    let wire = WireScene::from_wire(&defs, &snap, &resolver, None);
    let lit = engine::frame::LightingScene::from_snapshot(&snap, wire.min_game_z);
    wire.with_companions(None, Some(lit))
}

fn visible_levels(wire: &WireScene) -> Vec<i32> {
    let levels = wire
        .map
        .chunks
        .values()
        .map(|c| c.levels)
        .max()
        .unwrap_or(0) as i32;
    CutawayMode::HideAbove(0).visible_levels(wire.min_game_z + levels - 1)
}

fn cutaway_z(wire: &WireScene) -> i32 {
    let levels = wire
        .map
        .chunks
        .values()
        .map(|c| c.levels)
        .max()
        .unwrap_or(0) as i32;
    wire.min_game_z + levels - 1
}

#[derive(Clone, Copy)]
struct Cam {
    name: &'static str,
    target: (f32, f32),
    yaw: f32,
    pitch: f32,
    distance: f32,
    /// Slice-0 expected culled chunks over the 144-chunk city;
    /// `usize::MAX` = report only (non-city scenes).
    want_culled: usize,
}

const CITY_CAMERAS: &[Cam] = &[
    Cam {
        name: "default",
        target: (2.0, 141.0),
        yaw: 45.0,
        pitch: 45.0,
        distance: 28.0,
        want_culled: 138,
    },
    Cam {
        name: "yaw0",
        target: (2.0, 141.0),
        yaw: 0.0,
        pitch: 45.0,
        distance: 28.0,
        want_culled: 138,
    },
    Cam {
        name: "yaw90",
        target: (2.0, 141.0),
        yaw: 90.0,
        pitch: 45.0,
        distance: 28.0,
        want_culled: 138,
    },
    Cam {
        name: "yaw180",
        target: (2.0, 141.0),
        yaw: 180.0,
        pitch: 45.0,
        distance: 28.0,
        want_culled: 111,
    },
    Cam {
        name: "yaw270",
        target: (2.0, 141.0),
        yaw: 270.0,
        pitch: 45.0,
        distance: 28.0,
        want_culled: 117,
    },
    Cam {
        name: "pitch20",
        target: (2.0, 141.0),
        yaw: 45.0,
        pitch: 20.0,
        distance: 28.0,
        want_culled: 138,
    },
    Cam {
        name: "pitch85",
        target: (2.0, 141.0),
        yaw: 45.0,
        pitch: 85.0,
        distance: 28.0,
        want_culled: 138,
    },
    Cam {
        name: "d2",
        target: (2.0, 141.0),
        yaw: 45.0,
        pitch: 45.0,
        distance: 2.0,
        want_culled: 143,
    },
    Cam {
        name: "d160",
        target: (2.0, 141.0),
        yaw: 45.0,
        pitch: 45.0,
        distance: 160.0,
        want_culled: 78,
    },
    Cam {
        name: "centre-pan",
        target: (72.0, 72.0),
        yaw: 45.0,
        pitch: 45.0,
        distance: 28.0,
        want_culled: 89,
    },
];

fn orbit(cam: &Cam) -> OrbitCamera {
    let mut c = OrbitCamera::new(Vec3::new(cam.target.0, 1.0, -cam.target.1));
    c.yaw_deg = cam.yaw;
    c.pitch_deg = cam.pitch;
    c.distance = cam.distance;
    c.clamp();
    c
}

fn count_mismatched(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    assert_eq!(a.dimensions(), b.dimensions(), "frame sizes differ");
    let mut n = 0usize;
    for (i, (p, q)) in a.pixels().zip(b.pixels()).enumerate() {
        if p != q {
            if n < 20 {
                eprintln!(
                    "mismatch px ({}, {}): {:?} vs {:?}",
                    i as u32 % a.width(),
                    i as u32 / a.width(),
                    p.0,
                    q.0
                );
            }
            n += 1;
        }
    }
    n
}

fn distinct_colors(img: &image::RgbaImage) -> usize {
    let mut seen = std::collections::HashSet::new();
    for p in img.pixels() {
        seen.insert(p.0);
    }
    seen.len()
}

/// The raster world pass (sky + world draw, no overlays) with
/// the texture spec seated — the composition the capture path
/// runs for a world-only textured capture.
fn compose_world(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    meshes: &mesher::mesh::PassMeshes,
    spec: Option<&treebuild::render::TextureSpec>,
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
    if let Some(spec) = spec {
        renderer.set_textures(device, queue, spec);
    }
    // Upload in quad batches: the unculled textured city is
    // 3.49M quads / 13.9M vertices, whose single vertex buffer
    // would exceed the default max_buffer_size. Production
    // never uploads that (culling is always on); the gate's
    // unculled reference is artificial, so the gate batches
    // instead of raising production buffer limits. Batches
    // stay grouped by pass, in pass order, in one draw.
    let mut gpu_meshes = Vec::new();
    for (pass_idx, mesh) in meshes.meshes.iter().enumerate() {
        let quads = mesh.quad_count();
        let mut start = 0usize;
        while start < quads {
            let end = (start + 250_000).min(quads);
            let (v0, v1) = (start * 4, end * 4);
            // Quad-ordered vertices: quad q owns vertices
            // [4q, 4q+4) (push_quad/append invariant).
            for (i, &idx) in mesh.indices[start * 6..end * 6].iter().enumerate() {
                let q = start + i / 6;
                assert!(
                    (q * 4..q * 4 + 4).contains(&(idx as usize)),
                    "quad-ordered vertex invariant broken at quad {q}"
                );
            }
            let slice = |v: &Vec<[f32; 3]>| v[v0..v1].to_vec();
            let mut batch = mesher::mesh::PassMeshes::default();
            batch.meshes[pass_idx] = mesher::mesh::Mesh {
                positions: slice(&mesh.positions),
                normals: slice(&mesh.normals),
                colors: mesh.colors[v0..v1].to_vec(),
                uvs: if mesh.uvs.len() == mesh.positions.len() {
                    mesh.uvs[v0..v1].to_vec()
                } else {
                    Vec::new()
                },
                layers: if mesh.layers.len() == mesh.positions.len() {
                    mesh.layers[v0..v1].to_vec()
                } else {
                    Vec::new()
                },
                tex_occlusion: if mesh.tex_occlusion.len() == mesh.positions.len() {
                    mesh.tex_occlusion[v0..v1].to_vec()
                } else {
                    Vec::new()
                },
                indices: mesh.indices[start * 6..end * 6]
                    .iter()
                    .map(|&i| i - v0 as u32)
                    .collect(),
            };
            gpu_meshes.extend(renderer.upload(device, &batch));
            start = end;
        }
    }
    let color_texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("frustum-signoff-color"),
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
    let (img, _) = frame::readback_rgba(device, queue, &color_texture, size).expect("readback");
    img
}

fn maybe_write_capture(name: &str, img: &image::RgbaImage) {
    if let Ok(dir) = std::env::var("FRUSTUM_SIGNOFF_DIR") {
        let path = PathBuf::from(dir).join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("signoff dir creates");
        }
        img.save(&path).expect("signoff capture writes");
        println!(
            "signoff capture: {} ({}x{}, {} distinct colors)",
            path.display(),
            img.width(),
            img.height(),
            distinct_colors(img)
        );
    }
}

fn rt_pixels(device: &wgpu::Device, queue: &wgpu::Queue, f: &RtFrameOut) -> image::RgbaImage {
    let (img, _) = frame::readback_rgba(device, queue, &f.color, f.size).expect("rt readback");
    img
}

fn rt_args(wire: WireScene, cam: &Cam, size: (u32, u32)) -> CaptureArgs {
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.renderer = RendererKind::Rt;
    args.size = size;
    args.cutaway_z = cutaway_z(&wire);
    args.textures = Some(ultica_dir());
    args.lighting = wire.lighting.clone();
    args.wire = Some(wire);
    args.camera_target = cam.target;
    args.yaw_deg = cam.yaw;
    args.pitch_deg = cam.pitch;
    args.distance = cam.distance;
    args
}

// ---------------------------------------------------------------------
// Raster: textured city wire, full slice-0 camera set.
// ---------------------------------------------------------------------

#[test]
fn signoff_raster_city_textured_camera_set() {
    let _guard = gpu_lock();
    if !ultica_dir().join("materials.json").exists() {
        loud_skip("frustum signoff raster city", "assets/ultica_run1 absent");
        return;
    }
    let Some((device, queue, adapter)) = gpu() else {
        loud_skip("frustum signoff raster city", "no wgpu adapter available");
        return;
    };
    println!("signoff raster city: adapter {adapter}");
    let wire = wire_scene("city");
    let visible = visible_levels(&wire);
    let tex = ultica_dir();
    let size = (320, 180);
    // Unculled preparation is camera-independent: prepare once,
    // compose per camera.
    let t0 = std::time::Instant::now();
    let (unculled_meshes, unculled, unculled_spec) =
        prepare_raster_wire(&visible, &wire, None, None, Some(&tex), None).expect("unculled prep");
    eprintln!(
        "signoff raster city: unculled textured prep took {:?}",
        t0.elapsed()
    );
    assert!(
        unculled_spec.is_some(),
        "textured prep must seat a texture spec"
    );
    println!(
        "scene-report raster city unculled: chunks {} culled {} quads {} vertices {} spec_layers {} macro_layers {}",
        unculled.chunks,
        unculled.culled_chunks,
        unculled.quads,
        unculled.vertices,
        unculled_spec.as_ref().map(|s| s.layers.len()).unwrap_or(0),
        unculled_spec.as_ref().map(|s| s.macro_layers.len()).unwrap_or(0)
    );
    for cam in CITY_CAMERAS {
        let camera = orbit(cam);
        let frustum = Frustum::from_camera(&camera, size.0 as f32 / size.1 as f32);
        let t1 = std::time::Instant::now();
        let (culled_meshes, culled, culled_spec) =
            prepare_raster_wire(&visible, &wire, None, None, Some(&tex), Some(&frustum))
                .expect("culled prep");
        eprintln!(
            "signoff raster city {}: culled textured prep took {:?}",
            cam.name,
            t1.elapsed()
        );
        assert!(
            culled_spec.is_some(),
            "{}: textured culled prep must seat a spec",
            cam.name
        );
        let culled_img = compose_world(
            &device,
            &queue,
            &culled_meshes,
            culled_spec.as_ref(),
            &camera,
            size,
        );
        let unculled_img = compose_world(
            &device,
            &queue,
            &unculled_meshes,
            unculled_spec.as_ref(),
            &camera,
            size,
        );
        let mismatch = count_mismatched(&culled_img, &unculled_img);
        println!(
            "signoff raster city {:>10}: culled_chunks {} (want {}) chunks {} quads {}->{} vertices {}->{} mismatch {} distinct {}",
            cam.name, culled.culled_chunks, cam.want_culled, culled.chunks,
            unculled.quads, culled.quads, unculled.vertices, culled.vertices,
            mismatch, distinct_colors(&culled_img)
        );
        assert_eq!(
            mismatch, 0,
            "{}: raster culled vs unculled must be 0 mismatched px",
            cam.name
        );
        assert_eq!(
            culled.culled_chunks, cam.want_culled,
            "{}: kept-count floor (slice 0)",
            cam.name
        );
        assert_eq!(
            culled.chunks + culled.culled_chunks,
            144,
            "{}: kept + culled == 144",
            cam.name
        );
        assert!(culled.quads <= unculled.quads && culled.vertices <= unculled.vertices);
        if cam.want_culled >= 78 {
            assert!(
                culled.quads < unculled.quads,
                "{}: quads must drop",
                cam.name
            );
        }
        if matches!(cam.name, "default" | "yaw180" | "d160") {
            // Sign-off capture at 640x360 through the same culled
            // preparation (frustum aspect is unchanged 16:9).
            let big = compose_world(
                &device,
                &queue,
                &culled_meshes,
                culled_spec.as_ref(),
                &camera,
                (640, 360),
            );
            maybe_write_capture(
                &format!("frustum-signoff-city-raster-{}.png", cam.name),
                &big,
            );
        }
    }
    // d160 discrepancy, stated in the gate so it cannot rot:
    // plan slice-5 wording "near zero" is wrong; measured 78.
    println!("signoff raster city: d160 culled 78/144 — plan 'near zero' wording contradicts slice-0 measurement; gated on 78");
}

// ---------------------------------------------------------------------
// RT: textured city wire, full slice-0 camera set, pruned vs
// the live cached full tree; live byte-identity vs one-shot None.
// ---------------------------------------------------------------------

#[test]
fn signoff_rt_city_textured_camera_set() {
    let _guard = gpu_lock();
    if !ultica_dir().join("materials.json").exists() {
        loud_skip("frustum signoff RT city", "assets/ultica_run1 absent");
        return;
    }
    let Some((device, queue, adapter)) = gpu() else {
        loud_skip("frustum signoff RT city", "no wgpu adapter available");
        return;
    };
    println!("signoff RT city: adapter {adapter}");
    println!("signoff RT live non-result: live trace time is not expected to move (already per-pixel); prune cheapens one-shot builds only");
    let size = (320, 180);
    let mut cache: Option<RtSceneCache> = None;
    let mut full_leaves = 0usize;
    let mut full_nodes = 0usize;
    // One wire scene, cloned per camera: rebuilding the city
    // snapshot per camera is wasted memory next to a held
    // full RT tree (the textured full build OOM-killed a run
    // at 6 GiB shared with other lanes).
    let city_wire = wire_scene_lit("city");
    for cam in CITY_CAMERAS {
        let args = rt_args(city_wire.clone(), cam, size);
        let cached = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
            .expect("cached frame");
        assert_eq!(
            cache.as_ref().map(|c| c.build_count()).unwrap_or(0),
            1,
            "{}: camera move must not rebuild the live tree",
            cam.name
        );
        assert_eq!(
            cached.culled_chunks, 0,
            "{}: live cached path never prunes",
            cam.name
        );
        if full_leaves == 0 {
            full_leaves = cached.leaves;
            full_nodes = cached.nodes;
            let ts = cached
                .texture_stats
                .as_ref()
                .expect("textured RT must report texture stats");
            println!(
                "scene-report RT city full tree: leaves {} nodes {} build_ms {:.1} textured_materials {} layers {}",
                cached.leaves, cached.nodes, cached.build_ms, ts.textured_materials, ts.layers_uploaded
            );
            assert!(
                ts.textured_materials > 0 && ts.layers_uploaded > 0,
                "RT city must actually be textured"
            );
        }
        assert_eq!(
            (cached.leaves, cached.nodes),
            (full_leaves, full_nodes),
            "{}: held tree is the same full tree",
            cam.name
        );
        let camera = orbit(cam);
        let frustum = Frustum::from_camera(&camera, size.0 as f32 / size.1 as f32);
        let pruned = render_rt_frame(&device, &queue, &args, Some(&frustum)).expect("pruned frame");
        let pruned_img = rt_pixels(&device, &queue, &pruned);
        let cached_img = rt_pixels(&device, &queue, &cached);
        let mismatch = count_mismatched(&pruned_img, &cached_img);
        println!(
            "signoff RT city {:>10}: culled_chunks {} (want {}) leaves {}->{} nodes {}->{} build_ms {:.1} (report only) mismatch {} distinct {}",
            cam.name, pruned.culled_chunks, cam.want_culled, full_leaves, pruned.leaves,
            full_nodes, pruned.nodes, pruned.build_ms, mismatch, distinct_colors(&pruned_img)
        );
        assert_eq!(
            mismatch, 0,
            "{}: RT pruned vs full tree must be 0 mismatched px",
            cam.name
        );
        // Lit posture: culled is reported, not pinned to the
        // slice-0 floor (BLANK mask pre-drops unseen chunks;
        // see wire_scene_lit). The floor itself is proven
        // untextured in frustum_rt_gate + the geometry table.
        assert!(
            pruned.culled_chunks > 0,
            "{}: prune must still cull",
            cam.name
        );
        assert!(
            pruned.leaves < full_leaves && pruned.nodes < full_nodes,
            "{}: leaves/nodes must drop",
            cam.name
        );
    }
    // Sign-off captures after dropping the held full tree, so a
    // capture build never coexists with the cached tree.
    drop(cache);
    if std::env::var_os("FRUSTUM_SIGNOFF_DIR").is_some() {
        for cam in CITY_CAMERAS
            .iter()
            .filter(|c| matches!(c.name, "default" | "yaw180" | "d160"))
        {
            let frustum = Frustum::from_camera(&orbit(cam), 16.0 / 9.0);
            let big_args = rt_args(city_wire.clone(), cam, (640, 360));
            let big = render_rt_frame(&device, &queue, &big_args, Some(&frustum))
                .expect("pruned capture frame");
            assert!(
                big.culled_chunks > 0,
                "{}: capture prune must cull",
                cam.name
            );
            maybe_write_capture(
                &format!("frustum-signoff-city-rt-{}.png", cam.name),
                &rt_pixels(&device, &queue, &big),
            );
        }
    }
}

// ---------------------------------------------------------------------
// RT live byte-identity: cached (None, full tree) frame bytes ==
// one-shot full-tree (None) frame bytes, at default + centre-pan.
// Sequential by design: the cache is dropped before the one-shot
// build so two full textured city trees never coexist.
// ---------------------------------------------------------------------

#[test]
fn signoff_rt_live_byte_identity() {
    let _guard = gpu_lock();
    if !ultica_dir().join("materials.json").exists() {
        loud_skip("frustum signoff RT live", "assets/ultica_run1 absent");
        return;
    }
    let Some((device, queue, adapter)) = gpu() else {
        loud_skip("frustum signoff RT live", "no wgpu adapter available");
        return;
    };
    println!("signoff RT live: adapter {adapter}");
    let city_wire = wire_scene_lit("city");
    for cam in CITY_CAMERAS
        .iter()
        .filter(|c| matches!(c.name, "default" | "centre-pan"))
    {
        let args = rt_args(city_wire.clone(), cam, (320, 180));
        let cached_img = {
            let mut cache: Option<RtSceneCache> = None;
            let cached = render_rt_frame_cached(&device, &queue, &args, None, None, &mut cache)
                .expect("cached frame");
            assert_eq!(
                cached.culled_chunks, 0,
                "{}: live path never prunes",
                cam.name
            );
            let img = rt_pixels(&device, &queue, &cached);
            drop(cached);
            drop(cache);
            img
        };
        let oneshot_full =
            render_rt_frame(&device, &queue, &args, None).expect("one-shot full frame");
        assert_eq!(oneshot_full.culled_chunks, 0);
        let oneshot_img = rt_pixels(&device, &queue, &oneshot_full);
        let mismatch = count_mismatched(&cached_img, &oneshot_img);
        println!(
            "signoff RT live byte-identity {:>10}: cached vs one-shot-None mismatch {}",
            cam.name, mismatch
        );
        assert_eq!(
            mismatch, 0,
            "{}: live cached frame must be byte-identical to the unpruned reference",
            cam.name
        );
        assert_eq!(
            cached_img.as_raw(),
            oneshot_img.as_raw(),
            "{}: live frame bytes identical",
            cam.name
        );
    }
}

// ---------------------------------------------------------------------
// Sample fixture + street_block wire, textured, both renderers.
// ---------------------------------------------------------------------

#[test]
fn signoff_sample_and_wire_textured() {
    let _guard = gpu_lock();
    if !ultica_dir().join("materials.json").exists() {
        loud_skip("frustum signoff sample/wire", "assets/ultica_run1 absent");
        return;
    }
    let Some((device, queue, adapter)) = gpu() else {
        loud_skip("frustum signoff sample/wire", "no wgpu adapter available");
        return;
    };
    println!("signoff sample/wire: adapter {adapter}");
    let tex = ultica_dir();
    let size = (320, 180);

    // --- Sample fixture, raster ---
    let sample_cams = [
        Cam {
            name: "sample-default",
            target: (6.0, 6.0),
            yaw: 45.0,
            pitch: 45.0,
            distance: 28.0,
            want_culled: 0,
        },
        Cam {
            name: "sample-d2",
            target: (6.0, 6.0),
            yaw: 45.0,
            pitch: 45.0,
            distance: 2.0,
            want_culled: 2,
        },
    ];
    let visible = [0];
    let (s_unculled_meshes, s_unculled, s_unculled_spec) =
        prepare_raster_sample_v(&visible, Some(&tex), None, None).expect("sample unculled prep");
    assert!(
        s_unculled_spec.is_some(),
        "sample textured prep must seat a spec"
    );
    for cam in &sample_cams {
        let camera = orbit(cam);
        let frustum = Frustum::from_camera(&camera, 16.0 / 9.0);
        let (meshes, culled, spec) =
            prepare_raster_sample_v(&visible, Some(&tex), None, Some(&frustum))
                .expect("sample culled prep");
        let culled_img = compose_world(&device, &queue, &meshes, spec.as_ref(), &camera, size);
        let unculled_img = compose_world(
            &device,
            &queue,
            &s_unculled_meshes,
            s_unculled_spec.as_ref(),
            &camera,
            size,
        );
        let mismatch = count_mismatched(&culled_img, &unculled_img);
        println!(
            "signoff raster {:>14}: culled_chunks {} (want {}) quads {}->{} mismatch {} distinct {}",
            cam.name, culled.culled_chunks, cam.want_culled, s_unculled.quads, culled.quads, mismatch, distinct_colors(&culled_img)
        );
        assert_eq!(mismatch, 0, "{}: raster pixel identity", cam.name);
        assert_eq!(
            culled.culled_chunks, cam.want_culled,
            "{}: culled count",
            cam.name
        );
        if cam.name == "sample-default" {
            let big = compose_world(&device, &queue, &meshes, spec.as_ref(), &camera, (640, 360));
            maybe_write_capture("frustum-signoff-sample-raster-default.png", &big);
        }
    }

    // --- Sample fixture, RT (fine props seated) ---
    let mut sample_cache: Option<RtSceneCache> = None;
    for cam in &sample_cams {
        let mut args = CaptureArgs::default();
        args.snapshot = "sample-scene".into();
        args.renderer = RendererKind::Rt;
        args.size = size;
        args.cutaway_z = 1;
        args.fine_props = true;
        args.textures = Some(tex.clone());
        args.camera_target = cam.target;
        args.yaw_deg = cam.yaw;
        args.pitch_deg = cam.pitch;
        args.distance = cam.distance;
        let cached = render_rt_frame_cached(&device, &queue, &args, None, None, &mut sample_cache)
            .expect("sample cached frame");
        let frustum = Frustum::from_camera(&orbit(cam), 16.0 / 9.0);
        let pruned =
            render_rt_frame(&device, &queue, &args, Some(&frustum)).expect("sample pruned frame");
        let mismatch = count_mismatched(
            &rt_pixels(&device, &queue, &pruned),
            &rt_pixels(&device, &queue, &cached),
        );
        println!(
            "signoff RT {:>14}: culled_chunks {} (want {}) leaves {}->{} fine_leaves {}->{} mismatch {}",
            cam.name, pruned.culled_chunks, cam.want_culled, cached.leaves, pruned.leaves,
            cached.fine_leaves, pruned.fine_leaves, mismatch
        );
        assert_eq!(mismatch, 0, "{}: RT pixel identity", cam.name);
        assert_eq!(
            pruned.culled_chunks, cam.want_culled,
            "{}: culled count",
            cam.name
        );
        if cam.name == "sample-default" && std::env::var_os("FRUSTUM_SIGNOFF_DIR").is_some() {
            let mut big_args = args.clone();
            big_args.size = (640, 360);
            let big = render_rt_frame(&device, &queue, &big_args, Some(&frustum))
                .expect("sample capture frame");
            maybe_write_capture(
                "frustum-signoff-sample-rt-default.png",
                &rt_pixels(&device, &queue, &big),
            );
        }
    }

    // --- street_block wire scene, raster + RT ---
    let wire_cams = [
        Cam {
            name: "wire-default",
            target: (5.0, 5.0),
            yaw: 45.0,
            pitch: 45.0,
            distance: 28.0,
            want_culled: usize::MAX,
        },
        Cam {
            name: "wire-yaw180",
            target: (5.0, 5.0),
            yaw: 180.0,
            pitch: 45.0,
            distance: 28.0,
            want_culled: usize::MAX,
        },
        Cam {
            name: "wire-d2",
            target: (5.0, 5.0),
            yaw: 45.0,
            pitch: 45.0,
            distance: 2.0,
            want_culled: usize::MAX,
        },
    ];
    let wire = wire_scene("street_block");
    let w_visible = visible_levels(&wire);
    let (w_unculled_meshes, w_unculled, w_unculled_spec) =
        prepare_raster_wire(&w_visible, &wire, None, None, Some(&tex), None)
            .expect("wire unculled prep");
    assert!(
        w_unculled_spec.is_some(),
        "wire textured prep must seat a spec"
    );
    println!(
        "scene-report raster street_block unculled: chunks {} quads {} vertices {}",
        w_unculled.chunks, w_unculled.quads, w_unculled.vertices
    );
    let mut wire_cache: Option<RtSceneCache> = None;
    for cam in &wire_cams {
        let camera = orbit(cam);
        let frustum = Frustum::from_camera(&camera, 16.0 / 9.0);
        let (meshes, culled, spec) =
            prepare_raster_wire(&w_visible, &wire, None, None, Some(&tex), Some(&frustum))
                .expect("wire culled prep");
        let culled_img = compose_world(&device, &queue, &meshes, spec.as_ref(), &camera, size);
        let unculled_img = compose_world(
            &device,
            &queue,
            &w_unculled_meshes,
            w_unculled_spec.as_ref(),
            &camera,
            size,
        );
        let mismatch = count_mismatched(&culled_img, &unculled_img);
        println!(
            "signoff raster {:>12}: culled_chunks {} chunks {} quads {}->{} mismatch {} distinct {}",
            cam.name, culled.culled_chunks, culled.chunks, w_unculled.quads, culled.quads, mismatch, distinct_colors(&culled_img)
        );
        assert_eq!(mismatch, 0, "{}: raster pixel identity", cam.name);
        assert_eq!(
            culled.chunks + culled.culled_chunks,
            w_unculled.chunks,
            "{}: kept + culled == total",
            cam.name
        );
        if cam.name == "wire-default" {
            let big = compose_world(&device, &queue, &meshes, spec.as_ref(), &camera, (640, 360));
            maybe_write_capture("frustum-signoff-wire-raster-default.png", &big);
        }

        let args = rt_args(wire_scene("street_block"), cam, size);
        let cached = render_rt_frame_cached(&device, &queue, &args, None, None, &mut wire_cache)
            .expect("wire cached frame");
        let pruned =
            render_rt_frame(&device, &queue, &args, Some(&frustum)).expect("wire pruned frame");
        let rt_mismatch = count_mismatched(
            &rt_pixels(&device, &queue, &pruned),
            &rt_pixels(&device, &queue, &cached),
        );
        println!(
            "signoff RT {:>12}: culled_chunks {} leaves {}->{} nodes {}->{} mismatch {}",
            cam.name,
            pruned.culled_chunks,
            cached.leaves,
            pruned.leaves,
            cached.nodes,
            pruned.nodes,
            rt_mismatch
        );
        assert_eq!(rt_mismatch, 0, "{}: RT pixel identity", cam.name);
        assert_eq!(
            pruned.culled_chunks, culled.culled_chunks,
            "{}: raster and RT cull the same chunk count",
            cam.name
        );
        if cam.name == "wire-default" && std::env::var_os("FRUSTUM_SIGNOFF_DIR").is_some() {
            let big_args = rt_args(wire_scene("street_block"), cam, (640, 360));
            let big = render_rt_frame(&device, &queue, &big_args, Some(&frustum))
                .expect("wire capture frame");
            maybe_write_capture(
                "frustum-signoff-wire-rt-default.png",
                &rt_pixels(&device, &queue, &big),
            );
        }
    }
}

// ---------------------------------------------------------------------
// Kept-count geometry table (CPU, no GPU): the slice-0 floors
// recomputed with the shipped Frustum/ChunkAabb, including the
// d160 discrepancy. The GPU tests above assert the same counts
// through the real preparations; this test pins the geometry
// even on a machine with no adapter.
// ---------------------------------------------------------------------

#[test]
fn signoff_kept_count_geometry_table() {
    use engine::frustum::ChunkAabb;
    use mesher::scale::WorldScale;
    let scale = WorldScale::default();
    for cam in CITY_CAMERAS {
        let frustum = Frustum::from_camera(&orbit(cam), 16.0 / 9.0);
        let mut kept = 0usize;
        for cx in 0..12 {
            for cy in 0..12 {
                let (min, max) = ChunkAabb::for_chunk([cx, cy], 3, scale);
                if frustum.intersects_aabb(min, max) {
                    kept += 1;
                }
            }
        }
        println!(
            "scene-report kept-count {:>10}: kept {} culled {} (want culled {})",
            cam.name,
            kept,
            144 - kept,
            cam.want_culled
        );
        assert_eq!(
            144 - kept,
            cam.want_culled,
            "{}: slice-0 kept-count floor",
            cam.name
        );
    }
    // The discrepancy, as an assertion so it stays visible:
    // d160 culled is 78, NOT near zero.
    let d160 = CITY_CAMERAS.iter().find(|c| c.name == "d160").unwrap();
    assert_eq!(
        d160.want_culled, 78,
        "d160 culled is the measured 78, contradicting the plan's 'near zero' wording"
    );
}
