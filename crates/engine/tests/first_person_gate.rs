//! First-person plan Phase 0 gate: the `--fp` camera takes
//! effect in the capture path (unknown flags are silently
//! ignored by the CLI parser, so the flag's effect is proven
//! on pixels, not assumed), and the RT camera both renderers
//! share frames from the FP eye/target.
//!
//! Adapter rule (the plan's vacuous-skip caveat): with no wgpu
//! adapter the pixel half proves NOTHING — it prints a named
//! NOT-RUN banner and returns; the CPU half (RT camera
//! eye/target) always runs.

use std::path::PathBuf;
use std::sync::Mutex;

use engine::camera::{FirstPersonCamera, FP_EYE_HEIGHT};
use engine::capture::{run_capture, CaptureArgs, CaptureError, RendererKind};
use glam::Vec3;

/// Serialize the GPU captures in this binary (parallel captures
/// on a shared software adapter are historically vacuous).
static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Inside the stub house (12x12, walls on the perimeter,
/// window in the north wall at (3, 0)), standing at tile
/// centre (6.5, 8.5) looking north-west toward the window.
fn fp_args(out: PathBuf, heading_deg: f32) -> CaptureArgs {
    let mut args = CaptureArgs {
        snapshot: "stub-house".to_string(),
        renderer: RendererKind::Rt,
        size: (320, 180),
        out,
        ..CaptureArgs::default()
    };
    args.fp = Some(FirstPersonCamera::new(
        Vec3::new(6.5, 1.0, -8.5),
        heading_deg,
        0.0,
    ));
    args.camera_target = (6.5, 8.5);
    args.cutaway_z = 1;
    args
}

/// CPU half: the RT camera (the one both tracers and, via
/// `frame::capture_camera_mode`, the raster path frame from)
/// carries the FP eye/target when `fp` is seated, and the
/// legacy orbit eye/target when it is not.
#[test]
fn rt_camera_frames_from_fp_eye_target() {
    let args = fp_args(PathBuf::from("unused.png"), 0.0);
    let cam = engine::rt::capture_camera(&args, 16.0 / 9.0);
    // RtCamera stores grid space (x east, y south, z up):
    // world eye (6.5, 1 + 1.35, -8.5) is grid (6.5, 8.5, 2.35),
    // heading 0 (north) targets one tile north.
    assert!(
        (cam.eye - Vec3::new(6.5, 8.5, 1.0 + FP_EYE_HEIGHT)).length() < 1e-5,
        "FP eye in grid space: {:?}",
        cam.eye
    );
    assert!(
        (cam.target - Vec3::new(6.5, 7.5, 1.0 + FP_EYE_HEIGHT)).length() < 1e-5,
        "FP target one unit north at eye height: {:?}",
        cam.target
    );
    assert_eq!(cam.fov_y_deg, 60.0);

    // Orbit seating is the legacy one: target (6, 1, -6) world
    // is grid (6, 6, 1), eye above/behind it at distance 28.
    let orbit = CaptureArgs::default();
    let cam = engine::rt::capture_camera(&orbit, 16.0 / 9.0);
    assert!((cam.target - Vec3::new(6.0, 6.0, 1.0)).length() < 1e-5);
    assert!(
        (cam.eye.distance(cam.target) - 28.0).abs() < 1e-3,
        "orbit eye distance: {}",
        cam.eye.distance(cam.target)
    );
}

/// Pixel half: an FP capture differs from the orbit capture of
/// the same scene, and turning the FP heading changes the
/// image again — the flag/camera is wired end to end.
#[test]
fn fp_capture_changes_the_image() {
    let _lock = gpu_lock();
    let dir = std::env::temp_dir().join(format!("cdda-voxel-fp-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let orbit_out = dir.join("orbit.png");
    let mut orbit = fp_args(orbit_out.clone(), 0.0);
    orbit.fp = None;
    let fp_out = dir.join("fp_north.png");
    let turned_out = dir.join("fp_east.png");

    let capture = |args: &CaptureArgs| -> Option<Vec<u8>> {
        match run_capture(args) {
            Ok(outcome) => {
                assert!(outcome.quads > 0, "capture traced no voxels");
                assert!(
                    outcome.distinct_colors > 4,
                    "capture is near-uniform ({} colors)",
                    outcome.distinct_colors
                );
                Some(std::fs::read(&args.out).expect("capture PNG readable"))
            }
            Err(CaptureError::NoAdapter) => None,
            Err(e) => panic!("capture failed: {e}"),
        }
    };

    let Some(orbit_png) = capture(&orbit) else {
        eprintln!(
            "first_person_gate: no wgpu adapter — pixel half NOT RUN \
             (CPU half above still ran); a skip is not a pass"
        );
        return;
    };
    let fp_png = capture(&fp_args(fp_out, 0.0)).expect("adapter present for orbit capture");
    let turned_png =
        capture(&fp_args(turned_out, 90.0)).expect("adapter present for orbit capture");
    assert_ne!(orbit_png, fp_png, "FP capture must differ from orbit");
    assert_ne!(fp_png, turned_png, "FP heading must change the image");
    eprintln!("first_person_gate: orbit/FP/turned captures all differ");
}

/// Phase 1 exit gate, pixel half: changing the contents of
/// an unseen (Hidden) tile gives a pixel-identical FP frame.
/// The tile ahead of the camera (6, 4, 0) is marked BLANK;
/// three frames seat a bookcase model there, a fridge model
/// there, and nothing there. The black volume replaces all
/// three — no terrain/furniture leak.
#[test]
fn fp_unseen_contents_pixel_identical() {
    let _lock = gpu_lock();
    let dir = std::env::temp_dir().join(format!("cdda-voxel-fp-unseen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let fixture = engine::frame::PropScene::fixture("stub-house").expect("fixture props");
    let model = |i: usize| fixture.models[i].clone();
    let place = |furn_id: u32| engine::snapshot_world::FurniturePlacement {
        x: 6,
        y: 4,
        level: 0,
        furn_id,
        quarter_turns: 0,
    };
    let scene = |name: &str, props: Option<engine::frame::PropScene>| {
        let mut args = fp_args(dir.join(name), 0.0);
        args.fp_player_tile = Some([6, 8, 0]);
        args.lighting = Some(engine::frame::LightingScene::fake_house_marked(
            12.0,
            lighting::WeatherKind::Clear,
            &[[6, 4, 0]],
            &[],
        ));
        args.props = props;
        args
    };
    let bookcase = scene(
        "bookcase.png",
        Some(engine::frame::PropScene {
            models: vec![model(0)],
            placements: vec![place(fixture.models[0].0)],
            ground_placements: Vec::new(),
        }),
    );
    let fridge = scene(
        "fridge.png",
        Some(engine::frame::PropScene {
            models: vec![model(2)],
            placements: vec![place(fixture.models[2].0)],
            ground_placements: Vec::new(),
        }),
    );
    let empty = scene(
        "empty.png",
        Some(engine::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        }),
    );

    let capture = |args: &CaptureArgs| -> Option<Vec<u8>> {
        match run_capture(args) {
            Ok(_) => Some(std::fs::read(&args.out).expect("capture PNG readable")),
            Err(CaptureError::NoAdapter) => None,
            Err(e) => panic!("capture failed: {e}"),
        }
    };
    let Some(a) = capture(&bookcase) else {
        eprintln!(
            "first_person_gate: no wgpu adapter — unseen-contents pixel half NOT RUN; \
             a skip is not a pass"
        );
        return;
    };
    let b = capture(&fridge).expect("adapter present for first capture");
    let c = capture(&empty).expect("adapter present for first capture");
    assert_eq!(a, b, "unseen bookcase vs fridge must not leak");
    assert_eq!(a, c, "unseen contents vs nothing must not leak");
    eprintln!("first_person_gate: unseen contents pixel-identical (3 frames)");
}

/// Phase 1 exit gate: turning the head triggers no scene
/// rebuild (cache hit), while orbit/FP never collide in the
/// cache. Driven through the oracle cached entry (software
/// tracer) exactly as the live loop drives the cached entry.
#[test]
fn fp_turning_no_rebuild_orbit_fp_no_collision() {
    let _lock = gpu_lock();
    let Some((device, queue)) = gpu_device() else {
        eprintln!(
            "first_person_gate: no wgpu adapter — turning/cache half NOT RUN; \
             a skip is not a pass"
        );
        return;
    };
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    let builds = |cache: &Option<engine::rt::RtSceneCache>| {
        cache.as_ref().map(|c| c.build_count()).unwrap_or(0)
    };
    let render = |cache: &mut Option<engine::rt::RtSceneCache>, args: &CaptureArgs| {
        let outcome =
            engine::frame::render_frame_with_rt_cache_oracle(&device, &queue, args, cache, None)
                .expect("cached frame renders");
        let (img, _) =
            engine::frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
                .expect("readback");
        img.as_raw().clone()
    };

    let mut north = fp_args(PathBuf::from("unused.png"), 0.0);
    north.fp_player_tile = Some([6, 8, 0]);
    let north_px = render(&mut cache, &north);
    assert_eq!(builds(&cache), 1, "first FP frame builds");

    // Turn 90 degrees and pitch, reseating the wall-eye
    // quadrant as a capture/live seating would: no rebuild.
    let mut turned = fp_args(PathBuf::from("unused.png"), 90.0);
    turned.fp_player_tile = Some([6, 8, 0]);
    turned.fp = Some(FirstPersonCamera::new(Vec3::new(6.5, 1.0, -8.5), 90.0, 25.0));
    turned.wall_eye_dir = [-1, 1];
    let turned_px = render(&mut cache, &turned);
    assert_eq!(builds(&cache), 1, "turning must not rebuild the scene");
    assert_ne!(north_px, turned_px, "turned frame must differ");

    // Orbit through the same cache: policy differs, rebuild.
    let mut orbit = north.clone();
    orbit.fp = None;
    orbit.fp_player_tile = None;
    render(&mut cache, &orbit);
    assert_eq!(builds(&cache), 2, "orbit must not reuse the FP scene");

    // Back to FP: rebuild again (single-entry cache), then
    // turning is a hit again.
    render(&mut cache, &north);
    assert_eq!(builds(&cache), 3, "FP must not reuse the orbit scene");
    render(&mut cache, &turned);
    assert_eq!(builds(&cache), 3, "turning still a cache hit");
    eprintln!("first_person_gate: turning = cache hit, orbit/FP no collision");
}

fn gpu_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    pollster::block_on(async {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .ok()?;
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("first-person-gate"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()
    })
}
