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
