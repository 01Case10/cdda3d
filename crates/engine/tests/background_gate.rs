//! Black-unseen GPU gates (Joey, 2026-12-24): the sky box is
//! for lighting and for a player outside; unseen space reads
//! as black tiles in raster AND RT.
//!
//! - Inside (Auto, house centre): background corners black,
//!   interior geometry patch identical to the ForceSky frame
//!   (geometry wins; sky lighting unchanged).
//! - BLANK patch inside: black under Auto, sky under
//!   ForceSky (the deliberate successor to gate 10.3b's
//!   "BLANK region renders as sky only" — that assertion now
//!   names the fixture ForceSky default explicitly).
//! - Outside (Auto, perimeter tile, pitch 20): sky survives
//!   above the horizon; unknown ground below reads black
//!   where ForceSky showed sky gradient.
//! - Outside pitch 45 (horizon rule, Joey fix-first
//!   2026-12-24): every background ray heads down, so the
//!   surround is black — no pale sky frame at the bubble
//!   edge. This deliberately replaces the ef9b8559
//!   side-exit-sky behaviour the first captures showed.
//! - RT parity: same inside/outside verdicts through the
//!   software tracer.
//!
//! GPU tests skip LOUDLY when no wgpu adapter exists.

use std::sync::Mutex;

use engine::capture::{CaptureArgs, RendererKind};
use engine::frame::{self, LightingScene, SkyScene};
use glam::Vec3;
use lighting::{BackgroundMode, WeatherKind};

static GPU_LOCK: Mutex<()> = Mutex::new(());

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
                label: Some("background-gate-device"),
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

fn loud_skip(gate: &str) {
    let banner = format!(
        "================================================================\n\
         {gate}: NOT RUN — no wgpu adapter on this machine\n\
         This run proves NOTHING about black-unseen. The gate only\n\
         counts on a machine with a wgpu adapter (lavapipe counts).\n\
         ================================================================"
    );
    eprintln!("{banner}");
    println!("{banner}");
}

fn base_args(renderer: RendererKind) -> CaptureArgs {
    let mut args = CaptureArgs {
        size: (640, 360),
        camera_target: (6.0, 6.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 28.0,
        cutaway_z: 1,
        renderer,
        ..CaptureArgs::default()
    };
    args.lighting = Some(LightingScene::fake_house_day(12.0, WeatherKind::Clear));
    args.sky = Some(SkyScene::fake_day(12.0, 4));
    args
}

fn render(device: &wgpu::Device, queue: &wgpu::Queue, args: &CaptureArgs) -> image::RgbaImage {
    let outcome = frame::render_frame(device, queue, args).expect("render_frame");
    let (img, _d) =
        frame::readback_rgba(device, queue, &outcome.texture, outcome.size).expect("readback");
    img
}

fn patch_mean(img: &image::RgbaImage, cx: i32, cy: i32, r: i32) -> [f32; 3] {
    let (mut acc, mut n) = ([0f64; 3], 0u32);
    for y in (cy - r)..=(cy + r) {
        for x in (cx - r)..=(cx + r) {
            if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
                continue;
            }
            let p = img.get_pixel(x as u32, y as u32).0;
            for c in 0..3 {
                acc[c] += p[c] as f64;
            }
            n += 1;
        }
    }
    assert!(n > 0);
    [
        (acc[0] / n as f64) as f32,
        (acc[1] / n as f64) as f32,
        (acc[2] / n as f64) as f32,
    ]
}

fn brightness(m: [f32; 3]) -> f32 {
    (m[0] + m[1] + m[2]) / 3.0
}

fn centre_patch(img: &image::RgbaImage) -> [f32; 3] {
    patch_mean(img, img.width() as i32 / 2, img.height() as i32 / 2, 3)
}

fn corner_brightness(img: &image::RgbaImage) -> f32 {
    let (w, h) = (img.width() as i32, img.height() as i32);
    [
        patch_mean(img, 6, 6, 4),
        patch_mean(img, w - 7, 6, 4),
        patch_mean(img, 6, h - 7, 4),
        patch_mean(img, w - 7, h - 7, 4),
    ]
    .iter()
    .map(|m| brightness(*m))
    .fold(0.0f32, f32::max)
}

fn inside_outside(renderer: RendererKind, gate: &str) {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue, adapter)) = gpu() else {
        loud_skip(gate);
        return;
    };
    println!("{gate}: adapter {adapter}");

    // Inside: Auto from the house-centre tile.
    let mut args_auto = base_args(renderer);
    args_auto.background.mode = BackgroundMode::Auto;
    let img_auto = render(&device, &queue, &args_auto);
    let args_sky = base_args(renderer);
    let img_sky = render(&device, &queue, &args_sky);

    let corner_auto = corner_brightness(&img_auto);
    let corner_sky = corner_brightness(&img_sky);
    println!("{gate} inside corners: auto {corner_auto:.1} vs force-sky {corner_sky:.1}");
    assert!(corner_auto < 12.0, "inside background must be black (corner {corner_auto:.1})");
    assert!(
        corner_sky > corner_auto + 40.0,
        "ForceSky fixture default keeps the sky (corner {corner_sky:.1})"
    );

    // Geometry wins + sky lighting unchanged: the interior
    // centre patch is the same frame in both modes.
    let c_auto = centre_patch(&img_auto);
    let c_sky = centre_patch(&img_sky);
    let d = (0..3).map(|c| (c_auto[c] - c_sky[c]).abs()).fold(0.0f32, f32::max);
    println!("{gate} centre: auto {c_auto:?} vs force-sky {c_sky:?} (max diff {d:.1})");
    assert!(d <= 3.0, "interior geometry must not move (diff {d:.1})");

    // Outside: perimeter tile, pitch 20 — sky above horizon,
    // black unknown ground in the lower corners.
    let mut args_out = base_args(renderer);
    args_out.camera_target = (0.5, 6.5);
    args_out.pitch_deg = 20.0;
    args_out.background.mode = BackgroundMode::Auto;
    let img_out = render(&device, &queue, &args_out);
    let mut args_out_sky = args_out.clone();
    args_out_sky.background.mode = BackgroundMode::ForceSky;
    let img_out_sky = render(&device, &queue, &args_out_sky);
    let (w, h) = (img_out.width() as i32, img_out.height() as i32);
    let top = brightness(patch_mean(&img_out, w / 2, 8, 4));
    let bottom_auto = brightness(patch_mean(&img_out, 8, h - 9, 4))
        .max(brightness(patch_mean(&img_out, w - 9, h - 9, 4)));
    let bottom_sky = brightness(patch_mean(&img_out_sky, 8, h - 9, 4))
        .max(brightness(patch_mean(&img_out_sky, w - 9, h - 9, 4)));
    println!(
        "{gate} outside: top {top:.1}, bottom auto {bottom_auto:.1} vs force-sky {bottom_sky:.1}"
    );
    assert!(top > 60.0, "outside sky above horizon survives (top {top:.1})");
    assert!(
        bottom_auto < bottom_sky - 15.0,
        "unknown ground outdoors reads black (auto {bottom_auto:.1} vs sky {bottom_sky:.1})"
    );

    // Outside pitch 45: downward background rays only, so
    // no sky frame at the bubble edge (horizon rule).
    let mut args45 = base_args(renderer);
    args45.camera_target = (0.5, 6.5);
    args45.pitch_deg = 45.0;
    args45.background.mode = BackgroundMode::Auto;
    let img45 = render(&device, &queue, &args45);
    let corner45 = corner_brightness(&img45);
    println!("{gate} outside pitch45 corners: auto {corner45:.1}");
    assert!(
        corner45 < 12.0,
        "pitch-45 outdoor surround must be black, no sky frame (corner {corner45:.1})"
    );
}

#[test]
fn background_raster_inside_outside() {
    inside_outside(RendererKind::Raster, "background-raster");
}

#[test]
fn background_rt_inside_outside() {
    inside_outside(RendererKind::Rt, "background-rt");
}

#[test]
fn background_blank_patch_black_inside() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue, adapter)) = gpu() else {
        loud_skip("background-blank");
        return;
    };
    println!("background-blank: adapter {adapter}");
    let blank: Vec<[i32; 3]> = (5..=7)
        .flat_map(|x| (5..=7).map(move |y| [x, y, 0]))
        .collect();
    let mut args = base_args(RendererKind::Raster);
    args.cutaway_z = 0;
    args.lighting = Some(LightingScene::fake_house_marked(
        12.0,
        WeatherKind::Clear,
        &blank,
        &[],
    ));
    // Project the blanked centre floor tile.
    let mut camera = engine::camera::OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
    camera.yaw_deg = 45.0;
    camera.pitch_deg = 45.0;
    camera.distance = 28.0;
    camera.clamp();
    let vp = camera.view_projection(640.0 / 360.0);
    let p = ui_share::picking::tile_center_world((6, 6, 0));
    let clip = vp * p.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    let (fx, fy) = (
        ((ndc.x * 0.5 + 0.5) * 640.0) as i32,
        ((0.5 - ndc.y * 0.5) * 360.0) as i32,
    );

    let mut args_auto = args.clone();
    args_auto.background.mode = BackgroundMode::Auto;
    let img_auto = render(&device, &queue, &args_auto);
    let img_sky = render(&device, &queue, &args);
    let patch_auto = brightness(patch_mean(&img_auto, fx, fy, 3));
    let patch_sky = brightness(patch_mean(&img_sky, fx, fy, 3));
    println!("background-blank patch: auto {patch_auto:.1} vs force-sky {patch_sky:.1}");
    assert!(patch_auto < 12.0, "BLANK patch inside must be black ({patch_auto:.1})");
    assert!(
        patch_sky > patch_auto + 40.0,
        "BLANK patch under fixture ForceSky stays sky ({patch_sky:.1})"
    );
}
