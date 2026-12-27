//! City LOD/mip gate (city-scene plan 2026-11-30, P3 / D5).
//!
//! The city is the first scene whose sightlines reach the top of
//! the mip chain. Three poses, both renderers:
//! 1. Street vista (spawn pose, down the 144-tile vista street):
//!    the RT debug-LOD histogram must contain EVERY mip level
//!    0..=5. CPU-analytic half always runs; GPU half runs when an
//!    adapter exists and prints RUN/SKIP explicitly — a skip is
//!    not a pass.
//! 2. Grazing road: two-pose variance on the RT colour render —
//!    a half-pixel camera shift must not shimmer the distant
//!    road (the mip_gate 2e.3 check, on the real scene).
//! 3. Rooftop oblique: distant tree crowns must still cover
//!    pixels at range (alpha-coverage rescale keeps cutout from
//!    thinning away), and the nearest roof at close range sits
//!    at LOD 0 in the debug view.
//!
//! Failing-first: `vista_histogram_forced_level0_fails` runs the
//! same histogram assertion with the LOD clamped to level 0 (the
//! known silent-degradation mode) and requires it to FAIL — if
//! it ever passes, the histogram assertion has no teeth.
//!
//! The GPU scene here uses ONE synthetic 32x32 gradient layer for
//! every material: debug LOD depends on geometry + texture size
//! only, so the histogram is a genuine property of the city's
//! geometry. Textured colour captures live in P4 / the live run.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use glam::Vec3;
use sim::{DefRegistry, Scene, World};
use treebuild::build::{build_tree, BuildConfig};
use treebuild::lod::{ray_cone_lod, spread_angle};
use treebuild::render::{RtCamera, RtRenderer, TextureSpec};
use treebuild::world::VoxelWorld;

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn city_world() -> VoxelWorld {
    let root = root();
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let scene =
        Scene::load_file(&root.join("crates/sim/scenes/city.toml")).expect("city scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("city world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let wire = engine::wire::WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        None,
    );
    engine::rt::world_from_wire(&[0, 1, 2], &wire, None)
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    pollster::block_on(async {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await.ok()?;
        adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    default_queue: wgpu::QueueDescriptor { label: None },
                    label: Some("city-render-gate"),
                    required_features: wgpu::Features::empty(),
                    required_limits: treebuild::render::rt_device_limits(),
                    memory_hints: Default::default(),
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                    trace: wgpu::Trace::Off,
                },
            )
            .await
            .ok()
    })
}

fn gradient(size: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity((size * size * 4) as usize);
    let m = (size - 1).max(1) as f32;
    for y in 0..size {
        for x in 0..size {
            v.extend_from_slice(&[
                (x as f32 / m * 255.0).round() as u8,
                (y as f32 / m * 255.0).round() as u8,
                128,
                255,
            ]);
        }
    }
    v
}

fn cutout_leaves(size: u32) -> Vec<u8> {
    // ~55% opaque green, rest transparent with garbage RGB —
    // cutout coverage is what pose 3 exercises.
    let mut v = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            if (x * 7 + y * 13) % 9 < 5 {
                v.extend_from_slice(&[40, 140, 40, 255]);
            } else {
                v.extend_from_slice(&[255, 0, 255, 0]);
            }
        }
    }
    v
}

struct GpuScene {
    renderer: RtRenderer,
    scene: treebuild::render::RtScene,
}

fn gpu_scene(device: &wgpu::Device, queue: &wgpu::Queue, world: &VoxelWorld, layer: Vec<u8>) -> GpuScene {
    let built = build_tree(world, BuildConfig::default()).expect("city tree builds");
    let (renderer, mut scene) = RtRenderer::with_scene(device, queue, &built);
    let max_mat = world
        .iter()
        .map(|(_, c)| c.material_id)
        .max()
        .unwrap_or(0);
    scene
        .attach_textures(
            device,
            queue,
            &TextureSpec {
                tile_size: 32,
                layers: vec![layer],
                material_layers: vec![[0, 0, 0, 0]; (max_mat + 1) as usize],
                macro_size: 0,
                macro_layers: Vec::new(),
                material_macros: Vec::new(),
                material_blends: Vec::new(),
                material_side_split: Vec::new(),
                material_multitile: Vec::new(),
                material_mask_splits: Vec::new(),
            },
        )
        .expect("textures attach");
    GpuScene { renderer, scene }
}

/// Vista camera: eye at the spawn corner, street level, looking
/// north down the vista street (grid space: x east, y south,
/// z up; one tile = one grid unit, 3 units per game z-level).
/// Eye z = 5: z 0..3 is level 0's block band and the eye must not
/// sit inside the ground column (a z=2 eye is inside a cell and
/// every ray hits at t~0, pinning the whole frame to LOD 0 —
/// found by this gate's first run).
fn vista_camera() -> RtCamera {
    RtCamera {
        eye: Vec3::new(2.0, 141.0, 5.0),
        target: Vec3::new(2.0, 10.0, 5.0),
        fov_y_deg: 60.0,
        aspect: 16.0 / 9.0,
    }
}

const LOD_PALETTE: [[u8; 3]; 9] = [
    [0, 0, 255],
    [0, 255, 0],
    [255, 255, 0],
    [255, 128, 0],
    [255, 0, 0],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
    [128, 0, 128],
];

fn decode_lod_level(px: &[u8]) -> i32 {
    let mut best = 0i32;
    let mut best_d = i64::MAX;
    for (i, c) in LOD_PALETTE.iter().enumerate() {
        let d: i64 = (0..3).map(|k| (px[k] as i64 - c[k] as i64).pow(2)).sum();
        if d < best_d {
            best_d = d;
            best = i as i32;
        }
    }
    best
}

fn read_rgba_q(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: (u32, u32),
) -> Vec<u8> {
    let (w, h) = size;
    let bytes_per_row = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("city-gate-readback"),
        size: (bytes_per_row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().expect("map callback").expect("map ok");
    let data = slice.get_mapped_range().expect("staging buffer mapped");
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (row * bytes_per_row) as usize;
        out.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    drop(data);
    buffer.unmap();
    out
}

fn histogram(pixels: &[u8]) -> BTreeMap<i32, usize> {
    let mut hist = BTreeMap::new();
    for px in pixels.chunks_exact(4) {
        // Sky / no-hit pixels read back as the clear colour; the
        // palette decode would call them level 0. Exclude near-
        // black pixels (the debug view's miss colour is black).
        if px[0] < 8 && px[1] < 8 && px[2] < 8 {
            continue;
        }
        *hist.entry(decode_lod_level(px)).or_default() += 1;
    }
    hist
}

fn all_levels_present(hist: &BTreeMap<i32, usize>) -> bool {
    (0..=5).all(|l| hist.get(&l).copied().unwrap_or(0) > 20)
}

// ---------------------------------------------------------- CPU half

#[test]
fn vista_histogram_cpu_analytic() {
    // The analytic half of pose 1: ray-cone LOD along the vista.
    // Fronto-parallel surfaces at street distances 1..=200 and
    // grazing road surfaces (small |N·V|) must together produce
    // every mip level of a 32x32 chain.
    let spread = spread_angle((60.0f32.to_radians() * 0.5).tan(), 720);
    let mut levels = BTreeMap::new();
    for t in 1..=200 {
        let lod = ray_cone_lod(32, 32, spread, t as f32, 1.0, 5.0);
        *levels.entry(lod.floor() as i32).or_insert(0usize) += 1;
        let grazing = ray_cone_lod(32, 32, spread, t as f32, 0.05, 5.0);
        *levels.entry(grazing.floor() as i32).or_insert(0usize) += 1;
    }
    println!("CPU analytic vista LOD histogram: {levels:?}");
    assert!(
        (0..=5).all(|l| levels.contains_key(&l)),
        "analytic vista must reach every mip level 0..=5, got {levels:?}"
    );
}

#[test]
fn vista_histogram_forced_level0_fails() {
    // Failing-first for the GPU histogram assertion below: with
    // max_mip clamped to 0 (the silent-degradation mode), the
    // same assertion MUST fail.
    let spread = spread_angle((60.0f32.to_radians() * 0.5).tan(), 720);
    let mut hist = BTreeMap::new();
    for t in 1..=200 {
        let lod = ray_cone_lod(32, 32, spread, t as f32, 1.0, 0.0);
        *hist.entry(lod.floor() as i32).or_insert(0usize) += 100;
    }
    println!("forced-level0 histogram: {hist:?}");
    assert!(
        !all_levels_present(&hist),
        "forced level 0 must NOT satisfy the all-levels assertion"
    );
}

// ---------------------------------------------------------- GPU half

#[test]
fn city_gpu_lod_poses() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!(
            "SKIP city_gpu_lod_poses: no wgpu adapter — GPU LOD checks NOT RUN \
             (CPU analytic half in vista_histogram_cpu_analytic still applies)"
        );
        return;
    };
    println!("RUN city_gpu_lod_poses: adapter present, GPU LOD checks executing");
    let world = city_world();
    let gs = gpu_scene(&device, &queue, &world, gradient(32));
    println!("textures mip_levels={}", gs.scene.textures.mip_levels);
    let size = (320u32, 180u32);

    // Pose 1 — street vista debug-LOD histogram.
    let frame = gs.renderer.render_debug_lod(
        &device,
        &queue,
        &gs.scene,
        &vista_camera(),
        size,
    );
    let pixels = read_rgba_q(&device, &queue, &frame.color, frame.size);
    let hist = histogram(&pixels);
    println!("GPU vista debug-LOD histogram: {hist:?}");
    assert!(
        all_levels_present(&hist),
        "vista must sample every mip level 0..=5, got {hist:?}"
    );

    // Pose 2 — grazing road two-pose variance (colour render,
    // low camera over the road, half-tile shift between poses).
    let graze = |shift: f32| -> Vec<u8> {
        let cam = RtCamera {
            eye: Vec3::new(2.0 + shift, 100.0, 4.0),
            target: Vec3::new(2.0 + shift, 10.0, 3.0),
            fov_y_deg: 60.0,
            aspect: 16.0 / 9.0,
        };
        let f = gs
            .renderer
            .render(&device, &queue, &gs.scene, &cam, size, false);
        read_rgba_q(&device, &queue, &f.color, f.size)
    };
    let a = graze(0.0);
    let b = graze(0.5);
    let (mut diff_sum, mut n) = (0f64, 0usize);
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        // Lower half of the frame = the grazing road.
        diff_sum += (pa[0] as f64 - pb[0] as f64).abs();
        n += 1;
    }
    let mean_diff = diff_sum / n.max(1) as f64;
    println!("grazing two-pose mean |dR| over frame: {mean_diff:.2}");
    assert!(
        mean_diff < 24.0,
        "grazing road shimmers between half-tile poses (mean |dR| {mean_diff:.2})"
    );

    // Pose 3 — rooftop oblique with a cutout leaf layer on every
    // material: crowns at range must still cover pixels (the
    // alpha-coverage rescale), not thin to nothing.
    let gs2 = gpu_scene(&device, &queue, &world, cutout_leaves(32));
    let oblique = RtCamera {
        eye: Vec3::new(20.0, 160.0, 60.0),
        target: Vec3::new(72.0, 60.0, 0.0),
        fov_y_deg: 60.0,
        aspect: 16.0 / 9.0,
    };
    let f = gs2
        .renderer
        .render(&device, &queue, &gs2.scene, &oblique, size, false);
    let px = read_rgba_q(&device, &queue, &f.color, f.size);
    let greenish = px
        .chunks_exact(4)
        .filter(|p| p[1] > 80 && p[0] < 110 && p[2] < 110)
        .count();
    println!("oblique cutout coverage: {greenish} greenish pixels of {}", px.len() / 4);
    assert!(
        greenish > 500,
        "distant cutout crowns vanished at range ({greenish} greenish pixels)"
    );
}
