//! Look-cursor render gate (2026-11-30): the engine draws
//! CDDA's on-terrain look cursor as a translucent highlight
//! box + edge outline around the cursor tile (plan decision
//! D1=A), depth-tested (D2=A), on BOTH renderer paths.
//!
//! Proof shape: a headless capture with `look_cursor` set on
//! a known tile must contain the marker colour inside that
//! tile's projected box region, its twin without a cursor
//! must not, and the two frames must agree everywhere outside
//! the region (the marker is an overlay, not a world change).
//!
//! GPU tests serialize on a lock and skip LOUDLY when no
//! adapter exists, mirroring frame_gate.rs. Run standalone
//! with --nocapture.

use std::sync::Mutex;

use engine::camera::OrbitCamera;
use engine::capture::{CaptureArgs, RendererKind};
use engine::frame;
use glam::Vec3;

static GPU_LOCK: Mutex<()> = Mutex::new(());

const SIZE: (u32, u32) = (640, 360);
/// The tile the cursor sits on in both captures.
const TILE: [i32; 3] = [6, 6, 0];

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn loud_skip(gate: &str, reason: &str) {
    let banner = format!(
        "================================================================\n\
         {gate}: NOT RUN — {reason}\n\
         This run proves NOTHING about the look cursor. The gate only\n\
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
            .await.ok()?;
        let name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    default_queue: wgpu::QueueDescriptor { label: None },
                    label: Some("look-cursor-gate-device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: treebuild::render::rt_device_limits(),
                    memory_hints: Default::default(),
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                    trace: wgpu::Trace::Off,
                },
            )
            .await
            .ok()?;
        Some((device, queue, name))
    })
}

fn base_args(renderer: RendererKind) -> CaptureArgs {
    CaptureArgs {
        size: SIZE,
        camera_target: (6.0, 6.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 28.0,
        cutaway_z: 0,
        renderer,
        ..CaptureArgs::default()
    }
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
) -> (image::RgbaImage, frame::FrameOutcome) {
    let outcome = frame::render_frame(device, queue, args).expect("render_frame");
    let (img, _distinct) =
        frame::readback_rgba(device, queue, &outcome.texture, outcome.size).expect("readback");
    (img, outcome)
}

/// Project a world point to frame pixels (frame_gate's helper).
fn project(cam: &OrbitCamera, p: Vec3, size: (u32, u32)) -> (f32, f32) {
    let vp = cam.view_projection(size.0 as f32 / size.1 as f32);
    let clip = vp * p.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    ((ndc.x * 0.5 + 0.5) * size.0 as f32, (0.5 - ndc.y * 0.5) * size.1 as f32)
}

/// The cursor tile's projected box bbox, expanded a few px.
/// World box per picking.rs: x in [tx, tx+1], up in
/// [tz*3, tz*3+3], world-z in [-(ty+1), -ty].
fn tile_bbox(args: &CaptureArgs) -> (i32, i32, i32, i32) {
    let mut cam = OrbitCamera::new(Vec3::new(args.camera_target.0, 1.0, -args.camera_target.1));
    cam.yaw_deg = args.yaw_deg;
    cam.pitch_deg = args.pitch_deg;
    cam.distance = args.distance;
    cam.clamp();
    let (tx, ty, tz) = (TILE[0] as f32, TILE[1] as f32, TILE[2] as f32);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for cx in [tx, tx + 1.0] {
        for up in [tz * 3.0, tz * 3.0 + 3.0] {
            for cz in [-(ty + 1.0), -ty] {
                let (px, py) = project(&cam, Vec3::new(cx, up, cz), SIZE);
                x0 = x0.min(px);
                y0 = y0.min(py);
                x1 = x1.max(px);
                y1 = y1.max(py);
            }
        }
    }
    (
        (x0.floor() as i32 - 6).max(0),
        (y0.floor() as i32 - 6).max(0),
        (x1.ceil() as i32 + 6).min(SIZE.0 as i32 - 1),
        (y1.ceil() as i32 + 6).min(SIZE.1 as i32 - 1),
    )
}

/// Marker-colour predicate: the cursor edge/fill family as
/// it reads back from the sRGB frame target — the edge
/// colour (255, 230, 120) reads back ~(255, 244, 182) after
/// the linear->sRGB encode, and the alpha-blended fill over
/// the stub-house floor reads ~(224, 201, 131). The shared
/// shape is a bright warm yellow: high red/green, a clear
/// red-minus-blue and green-minus-blue gap. The flat
/// stub-house palette produces none of it (the twin's count
/// is 0, measured).
fn markerish(p: [u8; 4]) -> bool {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    r > 205 && g > 180 && r - b > 55 && g - b > 35
}

fn count_markerish(img: &image::RgbaImage, bbox: (i32, i32, i32, i32)) -> usize {
    let (x0, y0, x1, y1) = bbox;
    let mut n = 0;
    for y in y0..=y1 {
        for x in x0..=x1 {
            if markerish(img.get_pixel(x as u32, y as u32).0) {
                n += 1;
            }
        }
    }
    n
}

fn check_renderer(renderer: RendererKind) {
    let _guard = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        loud_skip("look-cursor", "no wgpu adapter available");
        return;
    };
    println!("look-cursor gate on adapter: {name} ({renderer:?})");
    let bbox = tile_bbox(&base_args(renderer));

    let mut with_args = base_args(renderer);
    with_args.look_cursor = Some(TILE);
    let (with_img, with_outcome) = render(&device, &queue, &with_args);
    assert!(with_outcome.stats.look_cursor, "stats must record the marker draw");

    let without_args = base_args(renderer);
    let (without_img, without_outcome) = render(&device, &queue, &without_args);
    assert!(!without_outcome.stats.look_cursor, "no cursor, no marker");

    let in_with = count_markerish(&with_img, bbox);
    let in_without = count_markerish(&without_img, bbox);
    println!(
        "{renderer:?}: markerish px in tile bbox: with={in_with} without={in_without} bbox={bbox:?}"
    );
    assert!(
        in_with >= 40,
        "{renderer:?}: cursor capture must show the marker on the tile ({in_with} markerish px)"
    );
    assert!(
        in_without <= in_with / 4,
        "{renderer:?}: twin without a cursor must not show the marker ({in_without} markerish px)"
    );

    // The marker is an overlay on ONE tile: outside the
    // (expanded) bbox the two frames must agree, up to the
    // frame_gate blend-rounding allowance.
    let (x0, y0, x1, y1) = bbox;
    let mut outside_diffs = 0usize;
    for y in 0..SIZE.1 as i32 {
        for x in 0..SIZE.0 as i32 {
            if (x0..=x1).contains(&x) && (y0..=y1).contains(&y) {
                continue;
            }
            if with_img.get_pixel(x as u32, y as u32).0 != without_img.get_pixel(x as u32, y as u32).0
            {
                outside_diffs += 1;
            }
        }
    }
    assert!(
        outside_diffs <= 16,
        "{renderer:?}: frames differ outside the cursor tile ({outside_diffs} px) — \
         the marker leaked beyond its tile"
    );
}

#[test]
fn look_cursor_marker_raster() {
    check_renderer(RendererKind::Raster);
}

#[test]
fn look_cursor_marker_rt() {
    check_renderer(RendererKind::Rt);
}
