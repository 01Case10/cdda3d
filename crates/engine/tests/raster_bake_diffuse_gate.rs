//! Raster bake-diffuse regression gate (2026-12-23).
//!
//! The bug: the raster shader's TEXTURED branch
//! (`shade_fragment` in `engine::render`) read the vertex
//! colour — the pure Phase 7 bake multiplier that
//! `lighting::bake_pass_meshes` stores for textured vertices —
//! only as the emitter ceiling:
//!
//! ```text
//! texel.rgb * occ * (shade + emit * bake_ceil)
//! ```
//!
//! The diffuse term never took the bake, so a textured surface
//! rendered at `texel * shade` whatever the game's lit level:
//! sheltered interiors and basements (LOW band, bake ~0.18-0.28)
//! rendered ~0.92x albedo at noon AND midnight (measured on the
//! multistorey sanity captures: interior median luminance 81.7
//! at noon = 81.7 at midnight). The flat branch always applied
//! the bake (its vertex colour is albedo x bake), and the
//! design formula (docs/phase10-sky-gi.md §5.2) is
//! albedo x shade x baked_light for both.
//!
//! The fix multiplies the whole textured term by the bake:
//! `texel.rgb * occ * bake_ceil * (shade + emit)` — the emitter
//! term is then exactly the pre-fix `emit * bake_ceil` (no
//! double cap), and the diffuse gains the bake it was missing.
//! The textured water branch had the same hole (its base was
//! the bare texel where the flat base is albedo x bake) and
//! takes the same multiplier.
//!
//! This gate renders the emitter fixture scene (sample-scene
//! south yard at midnight) TEXTURED with NO emitters and
//! compares the DARK-patch centre tile (11, 18) against the
//! LIT beam-pool tiles. Same grass texel, same sky factor,
//! same shade — the only difference between the two regions is
//! the bake, so pre-fix they measure equal and post-fix the
//! DARK centre sits at a small fraction of the pool. The flat
//! render of the same scene is the parity control: it always
//! applied the bake, so its DARK/pool ratio is the shape the
//! textured ratio must now match (within the texel-vs-flat
//! albedo difference, which cancels inside each ratio).
//!
//! GPU note: like every GPU gate here, a missing adapter (or
//! the gitignored asset pack) prints NOT RUN and passes
//! vacuously — on this VM the adapter is lavapipe side-loaded
//! via VK_ICD_FILENAMES; the recorded runs had the adapter.

use engine::capture::CaptureArgs;
use engine::frame::{readback_rgba, render_frame, BakeMode, EmitterScene};

/// LIT grass tiles around the DARK patch (the emitter gate's
/// pool set, minus nothing — same fixture, same camera).
const POOL: &[(i32, i32)] = &[
    (7, 17),
    (8, 17),
    (7, 19),
    (8, 19),
    (13, 17),
    (13, 19),
    (14, 18),
    (15, 18),
];
/// Centre of the fixture's 3x3 DARK patch (10..=12, 17..=19).
const DARK_TILE: (i32, i32) = (11, 18);

fn gpu() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(instance_desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let info = adapter.get_info();
    let name = format!("{} ({:?}, {:?})", info.name, info.device_type, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        default_queue: wgpu::QueueDescriptor { label: None },
        label: Some("raster-bake-diffuse-gate-device"),
        required_features: wgpu::Features::empty(),
        required_limits: treebuild::render::rt_device_limits(),
        memory_hints: Default::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        trace: wgpu::Trace::Off,
    }))
    .ok()?;
    Some((device, queue, name))
}

/// The headlight-car fixture frame WITHOUT emitters: midnight
/// sky + night light grid seated, per-vertex bake (the shipped
/// default and the textured path's baker).
fn scene_args(textures: Option<std::path::PathBuf>) -> CaptureArgs {
    let scene = EmitterScene::headlight_car();
    let mut args = CaptureArgs {
        snapshot: "sample-scene".to_string(),
        camera_target: (11.0, 18.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 28.0,
        size: (480, 360),
        textures,
        ..CaptureArgs::default()
    };
    scene.seat_companions(&mut args);
    if let Some(lit) = &mut args.lighting {
        lit.bake_mode = BakeMode::PerVertex;
    }
    args
}

fn srgb_decode(c: u8) -> f64 {
    let v = c as f64 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn lum_srgb(px: [u8; 4]) -> f64 {
    0.299 * srgb_decode(px[0]) + 0.587 * srgb_decode(px[1]) + 0.114 * srgb_decode(px[2])
}

/// Mean linear luminance over a small disc at the projection
/// of a tile's ground-top centre (the emitter gate's sampler).
fn tile_lum(args: &CaptureArgs, img: &image::RgbaImage, tile: (i32, i32), radius: i32) -> f64 {
    let mut camera = engine::camera::OrbitCamera::new(glam::Vec3::new(
        args.camera_target.0,
        1.0,
        -args.camera_target.1,
    ));
    camera.yaw_deg = args.yaw_deg;
    camera.pitch_deg = args.pitch_deg;
    camera.distance = args.distance;
    camera.clamp();
    let (w, h) = (args.size.0 as f32, args.size.1 as f32);
    let vp = camera.view_projection(w / h);
    let p = glam::Vec3::new(tile.0 as f32 + 0.5, 1.0, -(tile.1 as f32 + 0.5));
    let clip = vp * p.extend(1.0);
    assert!(clip.w > 0.0, "tile {tile:?} behind the camera");
    let ndc = clip.truncate() / clip.w;
    let cx = (ndc.x * 0.5 + 0.5) * w;
    let cy = (1.0 - (ndc.y * 0.5 + 0.5)) * h;
    let mut sum = 0.0;
    let mut n = 0usize;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let (x, y) = (cx as i32 + dx, cy as i32 + dy);
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                continue;
            }
            sum += lum_srgb(img.get_pixel(x as u32, y as u32).0);
            n += 1;
        }
    }
    assert!(n >= 8, "tile {tile:?} disc too small: {n}px");
    sum / n as f64
}

fn region_lum(args: &CaptureArgs, img: &image::RgbaImage, tiles: &[(i32, i32)]) -> f64 {
    tiles.iter().map(|&t| tile_lum(args, img, t, 3)).sum::<f64>() / tiles.len() as f64
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    textures: Option<std::path::PathBuf>,
) -> (CaptureArgs, image::RgbaImage) {
    let args = scene_args(textures);
    let frame = render_frame(device, queue, &args).expect("raster frame");
    let (img, _) = readback_rgba(device, queue, &frame.texture, frame.size).expect("readback");
    (args, img)
}

#[test]
fn textured_diffuse_takes_the_bake() {
    let Some((device, queue, name)) = gpu() else {
        println!("NOT RUN: no adapter");
        return;
    };
    println!("adapter: {name}");
    let tex_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1");
    if !tex_dir.join("materials.json").exists() {
        println!("NOT RUN: assets/ultica_run1 not present");
        return;
    }

    // Textured: pre-fix the DARK centre and the LIT pool carry
    // the same texel under the same shade and measure equal
    // (ratio ~1.0 — the bug); post-fix the DARK centre takes
    // its DARK-band bake and sits far below the pool.
    let (args, img) = render(&device, &queue, Some(tex_dir));
    let pool = region_lum(&args, &img, POOL);
    let dark = tile_lum(&args, &img, DARK_TILE, 2);
    println!(
        "textured midnight, no emitters: pool {pool:.4}, DARK centre {dark:.4}, ratio {:.3}",
        dark / pool
    );
    assert!(
        pool > 0.002,
        "pool must be measurably lit (not a both-black pass): {pool:.4}"
    );
    assert!(
        dark < pool * 0.5,
        "textured DARK tile must take its bake and sit below half the LIT pool: \
         dark {dark:.4} vs pool {pool:.4} (ratio {:.3})",
        dark / pool
    );

    // Flat parity control: the flat branch always applied the
    // bake, so its ratio is the reference shape. The textured
    // ratio must land in the same regime (not merely below
    // 0.5 by accident of a dark texel — the texel cancels
    // inside the ratio).
    let (args, img) = render(&device, &queue, None);
    let fpool = region_lum(&args, &img, POOL);
    let fdark = tile_lum(&args, &img, DARK_TILE, 2);
    println!(
        "flat midnight, no emitters: pool {fpool:.4}, DARK centre {fdark:.4}, ratio {:.3}",
        fdark / fpool
    );
    assert!(
        fdark < fpool * 0.5,
        "flat control: DARK tile below half the pool: dark {fdark:.4} vs pool {fpool:.4}"
    );
    assert!(
        dark / pool < (fdark / fpool) * 2.0 + 0.05,
        "textured ratio {:.3} must match the flat bake ratio {:.3} regime",
        dark / pool,
        fdark / fpool
    );
}
