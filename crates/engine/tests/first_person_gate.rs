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

/// fp-review fix 3, pixel half: the raster renderer takes
/// the same FP scene rules as RT — changing the contents of
/// an unseen (Hidden) tile gives a pixel-identical raster
/// FP frame (black volume, no cutaway top leaking the
/// room). Before the fix the raster path kept orbit
/// `HideAbove(0)` levels + raw wall cutaway and stamped no
/// unseen fill, so the three frames differed.
#[test]
fn fp_raster_unseen_contents_pixel_identical() {
    let _lock = gpu_lock();
    let dir = std::env::temp_dir().join(format!("cdda-voxel-fp-raster-unseen-{}", std::process::id()));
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
        args.renderer = RendererKind::Raster;
        // Player-level cutaway seating: orbit policy would
        // drop the roof level (HideAbove(0) at z 0); FP All
        // keeps it regardless of cutaway_z.
        args.cutaway_z = 0;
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
    let frames = [
        scene(
            "bookcase.png",
            Some(engine::frame::PropScene {
                models: vec![model(0)],
                placements: vec![place(fixture.models[0].0)],
                ground_placements: Vec::new(),
            }),
        ),
        scene(
            "fridge.png",
            Some(engine::frame::PropScene {
                models: vec![model(2)],
                placements: vec![place(fixture.models[2].0)],
                ground_placements: Vec::new(),
            }),
        ),
        scene(
            "empty.png",
            Some(engine::frame::PropScene {
                models: Vec::new(),
                placements: Vec::new(),
                ground_placements: Vec::new(),
            }),
        ),
    ];
    let capture = |args: &CaptureArgs| -> Option<Vec<u8>> {
        match run_capture(args) {
            Ok(_) => Some(std::fs::read(&args.out).expect("capture PNG readable")),
            Err(CaptureError::NoAdapter) => None,
            Err(e) => panic!("capture failed: {e}"),
        }
    };
    let Some(a) = capture(&frames[0]) else {
        eprintln!(
            "first_person_gate: no wgpu adapter — raster unseen pixel half NOT RUN; \
             a skip is not a pass"
        );
        return;
    };
    let b = capture(&frames[1]).expect("adapter present for first capture");
    let c = capture(&frames[2]).expect("adapter present for first capture");
    assert_eq!(a, b, "raster unseen bookcase vs fridge must not leak");
    assert_eq!(a, c, "raster unseen contents vs nothing must not leak");
    // FP levels are All: reseating cutaway_z one level up
    // (which would admit the roof under orbit policy)
    // changes nothing — the roof was already there. Without
    // the raster policy this frame differs (roof appears).
    let mut roof = frames[2].clone();
    roof.out = dir.join("empty-cutaway1.png");
    roof.cutaway_z = 1;
    let d = capture(&roof).expect("adapter present for first capture");
    assert_eq!(c, d, "FP raster ignores cutaway_z (All levels, roof kept)");
    eprintln!("first_person_gate: raster unseen contents pixel-identical (3 frames)");
}

/// fp-review fix 4, pixel half: a wielded overlay on the
/// player entity draws the held-item quad bottom-RIGHT,
/// UI-icon style (Joey 2026-12-30: centred seating
/// rejected pending redrawn FP sprites) in FP on BOTH
/// renderers; empty hands draw nothing (frame identical
/// to no player entity at all). Fixture atlas:
/// `overlay_male_wielded_knife` resolves to the fixture
/// knife canvas via the tile-sprite table, exactly as a
/// pack entry would.
#[test]
fn fp_held_item_draws_bottom_right_both_renderers() {
    let _lock = gpu_lock();
    let dir = std::env::temp_dir().join(format!("cdda-voxel-fp-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let scene_with = |wielded: bool| {
        let mut scene = engine::frame::BillboardScene::fixture_crowd();
        scene.atlas.tile_sprites.insert(
            "overlay_male_wielded_knife".to_string(),
            "overlay_knife".to_string(),
        );
        scene.entities.clear();
        scene.items.clear();
        if wielded {
            let mut player =
                billboard::instance::FakeEntity::creature(1, "player_male", [6, 8, 0]);
            player.overlays = vec!["overlay_male_wielded_knife".to_string()];
            scene.entities.push(player);
        }
        scene
    };
    for (renderer, tag) in [(RendererKind::Raster, "raster"), (RendererKind::Rt, "rt")] {
        let capture = |name: &str, wielded: bool| -> Option<Vec<u8>> {
            let mut args = fp_args(dir.join(name), 0.0);
            args.renderer = renderer;
            args.fp_player_tile = Some([6, 8, 0]);
            args.billboards = Some(scene_with(wielded));
            match run_capture(&args) {
                Ok(_) => {
                    let img = image::open(&args.out).expect("PNG opens").to_rgba8();
                    Some(img.as_raw().clone())
                }
                Err(CaptureError::NoAdapter) => None,
                Err(e) => panic!("capture failed: {e}"),
            }
        };
        let Some(bare) = capture(&format!("{tag}-bare.png"), false) else {
            eprintln!(
                "first_person_gate: no wgpu adapter — held-item pixel half NOT RUN; \
                 a skip is not a pass"
            );
            return;
        };
        let held = capture(&format!("{tag}-held.png"), true)
            .expect("adapter present for first capture");
        assert_ne!(bare, held, "{tag}: wielded item must change the frame");
        // Icon seating [AD]: every changed pixel sits in
        // the lower-right band (right of centre, lower
        // half), the diff bbox centre is right of the
        // frame centre, and its bottom sits at the 2%
        // inset. The rejected centred seat fails the
        // band + bbox-centre assertions.
        let (w, h) = (320usize, 180usize);
        let (mut diff, mut min_x, mut max_x, mut min_y, mut max_y) =
            (0usize, w, 0usize, h, 0usize);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                if bare[i..i + 4] != held[i..i + 4] {
                    assert!(
                        x >= w / 2 && y >= h / 2,
                        "{tag}: held-item pixel outside lower-right at ({x},{y})"
                    );
                    diff += 1;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(diff > 20, "{tag}: held item visible ({diff} px)");
        let cx = (min_x + max_x) as f32 * 0.5;
        assert!(
            cx > w as f32 * 0.65,
            "{tag}: held item right-seated (bbox centre x {cx} of {w})"
        );
        assert!(
            max_x as f32 <= w as f32 * 0.97 && max_y as f32 <= h as f32 * 0.99,
            "{tag}: held item inset from corner (max {max_x},{max_y} of {w}x{h})"
        );
        assert!(
            max_y as f32 >= h as f32 * 0.85,
            "{tag}: held item bottom-seated (max_y {max_y} of {h})"
        );
        eprintln!(
            "first_person_gate: {tag} held item {diff} px bottom-right \
             bbox x {min_x}..{max_x} y {min_y}..{max_y}"
        );
    }
}

/// Held-item plan v1 controls, pixel half (raster; the
/// composition is shared): orbit frames byte-identical
/// with/without a wielded item, look mode hides it, the
/// "Show held item" row off hides it, and a menu (opaque
/// Classic grid) draws OVER it — the draw sits before the
/// UI stage in `composite_post_ui`.
#[test]
fn fp_held_item_controls_orbit_look_row_menu() {
    let _lock = gpu_lock();
    let dir = std::env::temp_dir().join(format!("cdda-voxel-fp-held-ctl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scene_with = |wielded: bool| {
        let mut scene = engine::frame::BillboardScene::fixture_crowd();
        scene.atlas.tile_sprites.insert(
            "overlay_male_wielded_knife_combat".to_string(),
            "overlay_knife".to_string(),
        );
        scene.entities.clear();
        scene.items.clear();
        if wielded {
            let mut player =
                billboard::instance::FakeEntity::creature(1, "player_male", [6, 8, 0]);
            player.overlays = vec!["overlay_male_wielded_knife_combat".to_string()];
            scene.entities.push(player);
        }
        scene
    };
    let capture = |name: &str, wielded: bool, tweak: &dyn Fn(&mut CaptureArgs)| -> Option<Vec<u8>> {
        let mut args = fp_args(dir.join(name), 0.0);
        args.renderer = RendererKind::Raster;
        args.fp_player_tile = Some([6, 8, 0]);
        args.billboards = Some(scene_with(wielded));
        tweak(&mut args);
        match run_capture(&args) {
            Ok(_) => {
                let img = image::open(&args.out).expect("PNG opens").to_rgba8();
                Some(img.as_raw().clone())
            }
            Err(CaptureError::NoAdapter) => None,
            Err(e) => panic!("capture failed: {e}"),
        }
    };
    let Some(bare) = capture("bare.png", false, &|_| {}) else {
        eprintln!("first_person_gate: no wgpu adapter — held-item controls NOT RUN");
        return;
    };
    let held = capture("held.png", true, &|_| {}).expect("adapter present");
    assert_ne!(bare, held, "held item draws in FP");
    // Look mode hides it.
    let look = capture("look.png", true, &|a| a.look_cursor = Some([6, 7, 0]))
        .expect("adapter present");
    // The look cursor itself draws a marker, so compare
    // against bare+look: identical means no held item.
    let bare_look = capture("bare-look.png", false, &|a| a.look_cursor = Some([6, 7, 0]))
        .expect("adapter present");
    assert_eq!(look, bare_look, "look mode hides the held item");
    // Row off hides it.
    let off = capture("off.png", true, &|a| a.show_held_item = false).expect("adapter present");
    assert_eq!(off, bare, "Show held item off hides it");
    // Orbit byte-identical with/without wielded.
    let orbit_held = capture("orbit-held.png", true, &|a| a.fp = None).expect("adapter present");
    let orbit_bare = capture("orbit-bare.png", false, &|a| a.fp = None).expect("adapter present");
    assert_eq!(orbit_held, orbit_bare, "orbit frame byte-identical");
    // Menu draws over: opaque red Classic grid covers the
    // whole frame; held vs bare under it are identical and
    // a lower-right pixel is the menu's red.
    let menu = |a: &mut CaptureArgs| {
        a.ui = Some(engine::frame::UiPrepared {
            tight: [255u8, 0, 0, 255].repeat(320 * 180),
            size: (320, 180),
            mode: proto::UiMode::UiInput,
            terrain_rect: None,
            seq: 1,
            look_cursor: None,
        });
    };
    let menu_held = capture("menu-held.png", true, &menu).expect("adapter present");
    let menu_bare = capture("menu-bare.png", false, &menu).expect("adapter present");
    assert_eq!(menu_held, menu_bare, "menu covers the held item");
    let i = ((170 * 320 + 300) * 4) as usize;
    assert_eq!(&menu_held[i..i + 3], &[255, 0, 0], "lower-right is menu red");
    eprintln!("first_person_gate: held-item controls orbit/look/row/menu pass");
}

/// fp-review fix 5 measurement (ignored: a timing run, not
/// a gate): one FP step in the densest city fixture — the
/// 144x144 city wire scene, textured, fine props seated.
/// RT runs the realistic live posture (snapshot lighting,
/// player at the city spawn, one step east through the
/// live cache: the second frame's rebuild is the per-step
/// cost). Raster runs the worst case (every tile
/// lit/seen, player at the city centre, full 48-tile
/// radius stamped). The RT worst case is NOT run here: at
/// centre all-seen the bounded contree is ~209 MB, over
/// llvmpipe's 128 MB binding limit (measured 2026-12-30,
/// wgpu validation panic — the known contree gap); the
/// raster number is the bounded-build proxy there.
/// Prints `[fp-step]` lines via
/// `CDDA_VOXEL_FP_STEP_TIMING=1` (the same env Joey's PC
/// run uses). Run:
/// `cargo test -p engine --test first_person_gate fp_city_step_timing -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement, run explicitly with --ignored --nocapture"]
fn fp_city_step_timing() {
    let _lock = gpu_lock();
    std::env::set_var("CDDA_VOXEL_FP_STEP_TIMING", "1");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let pack = root.join("assets/ultica_run1");
    if !pack.join("materials.json").exists() {
        eprintln!("fp_city_step_timing: NOT RUN — assets/ultica_run1 absent");
        return;
    }
    let Some((device, queue)) = gpu_device() else {
        eprintln!("fp_city_step_timing: NOT RUN — no wgpu adapter");
        return;
    };
    let reg = sim::DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json"))
        .expect("registry loads");
    let scene = sim::Scene::load_file(&root.join("crates/sim/scenes/city.toml"))
        .expect("city scene loads");
    let mut world = sim::World::from_scene(&reg, &scene).expect("city world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let resolver = engine::wire::palette_resolver(&defs);
    let table = engine::materials::MaterialTable::load_cached(&pack).expect("pack table");
    let wire = engine::wire::WireScene::from_wire(&defs, &snap, &resolver, Some(&table));
    let levels = wire
        .map
        .chunks
        .values()
        .map(|c| c.levels)
        .max()
        .unwrap_or(1);
    // Worst case lighting: everything seen/bright, so the
    // bounded build stamps the full radius (raster arm).
    let grid = lighting::LightGrid::filled(
        [0, 0, wire.min_game_z],
        [144, 144, levels],
        lighting::TileLight::new(proto::LitLevel::BRIGHT, 255).outside(true),
    );
    let lit_all = engine::frame::LightingScene::from_grid(
        grid,
        lighting::Environment::new(12.0, lighting::WeatherKind::Clear),
        wire.min_game_z,
    );
    // Realistic live lighting from the snapshot (RT arm).
    let lit_snap =
        engine::frame::LightingScene::from_snapshot(&snap, wire.min_game_z);
    let args_at = |tile: [i32; 3], renderer: RendererKind| {
        let mut args = CaptureArgs {
            snapshot: "wire".to_string(),
            renderer,
            size: (320, 180),
            out: PathBuf::from("unused.png"),
            ..CaptureArgs::default()
        };
        args.wire = Some(wire.clone());
        args.textures = Some(pack.clone());
        args.lighting = Some(match renderer {
            RendererKind::Rt => lit_snap.clone(),
            RendererKind::Raster => lit_all.clone(),
        });
        args.fp = Some(FirstPersonCamera::new(
            Vec3::new(tile[0] as f32 + 0.5, 1.0, -(tile[1] as f32 + 0.5)),
            0.0,
            0.0,
        ));
        args.fp_player_tile = Some(tile);
        args.camera_target = (tile[0] as f32 + 0.5, tile[1] as f32 + 0.5);
        args.cutaway_z = tile[2];
        args
    };
    // RT: tile A builds, one step east rebuilds (the step
    // cost), turning does not.
    let mut cache: Option<engine::rt::RtSceneCache> = None;
    let mut scratch = engine::frame::FrameScratch::new();
    let render = |cache: &mut Option<engine::rt::RtSceneCache>,
                  scratch: &mut engine::frame::FrameScratch,
                  tile: [i32; 3],
                  renderer: RendererKind| {
        let args = args_at(tile, renderer);
        let t0 = std::time::Instant::now();
        let out = engine::frame::render_frame_with_rt_cache(
            &device,
            &queue,
            &args,
            cache,
            Some(scratch),
        )
        .expect("city FP frame renders");
        eprintln!(
            "[fp-step-measure] renderer={renderer:?} tile={tile:?} frame_ms={:.1} \
             quads/leaves={} rt_nodes={} rt_build_ms={:.1}",
            t0.elapsed().as_secs_f64() * 1000.0,
            out.quads,
            out.rt_nodes,
            out.rt_build_ms,
        );
        out
    };
    render(&mut cache, &mut scratch, [2, 141, 0], RendererKind::Rt);
    assert_eq!(cache.as_ref().map(|c| c.build_count()), Some(1));
    render(&mut cache, &mut scratch, [3, 141, 0], RendererKind::Rt);
    assert_eq!(
        cache.as_ref().map(|c| c.build_count()),
        Some(2),
        "one step = one rebuild"
    );
    // Raster preparation at the stepped tile (chunk cache
    // in scratch is warm from nothing on this renderer —
    // first raster prep is the cold number; a second prep
    // at the next tile is the warm-cache step).
    render(&mut cache, &mut scratch, [72, 72, 0], RendererKind::Raster);
    render(&mut cache, &mut scratch, [73, 72, 0], RendererKind::Raster);
}
