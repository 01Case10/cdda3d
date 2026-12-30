//! voxel-engine binary.
//!
//! Modes:
//! - (no args) windowed winit + wgpu app: the live frame loop
//!   (Phase 2h) — every frame composed by `frame::render_frame`
//!   and presented; `--billboards`, `--light-hour`, `--ui-stub`,
//!   `--effects` seat the stub scene inputs.
//! - `--headless-capture --snapshot stub-house --camera x,y,yaw,pitch
//!   [--distance d] [--cutaway z] --size WxH --out file.png`:
//!   offscreen render to PNG, no window / surface / event loop.
//!   Exits non-zero with a named error when no wgpu adapter exists.
//! - `--scene-report`: build + mesh the full 132x132 bubble scene on
//!   CPU and print counts/timing (the 2.13 data-level proxy). No GPU.
//! - `--connect <unix-socket>` (Phase 11 S7): a headless live
//!   session against a running game server (sim-server or the
//!   fork's IPC frontend) — handshake, wire-fed world ingest,
//!   stdin keys -> Input messages, heartbeat, clean shutdown.
//!   See `engine::client`.
//! - `--connect-window <unix-socket>` (Phase 11 follow-up,
//!   Lane A): the same session, seated in the windowed app —
//!   the session runs on its own thread and publishes its live
//!   wire world (`CaptureArgs::wire`, the wire-source change);
//!   the window renders that world through the one frame loop
//!   and forwards key presses back as Input messages (camera
//!   keys stay local; closing the window ends the session via
//!   the client's input-close rule). The windowed run itself
//!   needs a desktop — on this VM only the headless seating is
//!   proven (the wire-source gate's connect test).

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use engine::camera::OrbitCamera;
use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::cutaway::CutawayState;
use engine::frame::BillboardScene;
use engine::overlay::{resize_action, DebugOverlay, FpsCounter, FramePacer, ResizeAction};
use engine::video::{AaMode, AoMode, PendingConfirm, VideoLaunch, VideoSettings, WindowMode};
use engine::world;
use glam::Vec3;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, ElementState, Modifiers, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, PhysicalKey};
use winit::monitor::{MonitorHandle, VideoModeHandle};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--headless-capture") {
        return headless_main(&args);
    }
    if let Some(socket) = value_after(&args, "--connect") {
        // Live-capture flags (Dec 24 lab-start capture):
        // --capture-first/--capture-end PNG paths, --textures
        // voxelizer dir (also seats models + billboards, as
        // --connect-window does), --size WxH, --distance,
        // --yaw, --pitch. Without capture flags this is the
        // old plain session, byte-for-byte.
        let config = match connect_config(&args) {
            Ok(config) => config,
            Err(e) => {
                eprintln!("voxel-engine --connect: {e}");
                return ExitCode::from(2);
            }
        };
        return match engine::client::run_connect_with(std::path::Path::new(&socket), config) {
            Ok(_) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("voxel-engine --connect: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // Video options (slice 1): --window-mode / --resolution
    // overrides, parsed before the live session spawns so an
    // invalid value fails without side effects. The headless
    // paths above already returned; --scene-report/--help below
    // ignore video flags entirely.
    let video_overrides = match engine::video::parse_cli(&args) {
        Ok(overrides) => overrides,
        Err(e) => {
            if args
                .iter()
                .any(|a| a == "--scene-report" || a == "--help" || a == "-h")
            {
                engine::video::CliOverrides::default()
            } else {
                eprintln!("voxel-engine: {e}");
                return ExitCode::from(2);
            }
        }
    };
    // --connect-window: spawn the live session on its thread
    // (it owns the socket), then run the windowed app with the
    // session's published wire scene + key channel linked in.
    // The app holds the channel sender; when the window closes
    // the app drops, the channel closes, and the session ends
    // cleanly (drain + Shutdown) — joined below, bounded by
    // the client's own drain cap.
    let mut live_session: Option<
        std::thread::JoinHandle<Result<engine::client::ConnectReport, String>>,
    > = None;
    // F0 (plan §2.4): resolve the settings BEFORE the
    // session spawns — the session sends the
    // authoritative UiStyleRequest immediately after
    // HelloAck, so it needs the persisted toggle/style
    // up front. The same launch then moves into the
    // window config below.
    let video_launch = VideoLaunch::resolve(video_overrides);
    let live_link = match value_after(&args, "--connect-window") {
        Some(socket) => {
            let (tx, rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
            let share: engine::client::SharedWireScene =
                std::sync::Arc::new(std::sync::Mutex::new(None));
            let ui_share: engine::client::SharedUiScene =
                std::sync::Arc::new(std::sync::Mutex::new(None));
            // Menu/map mode share (fp-review fix 1): the
            // fork signals mode on change even with grid
            // publish off; key routing reads this slot.
            let ui_mode_share: engine::client::SharedUiMode =
                std::sync::Arc::new(std::sync::Mutex::new(None));
            // MenuView share (slice 1B follow-up): the paired
            // Blitz menu the session publishes per UiFrame.
            // F1 E3 immediate shell [AD]: with UI publish on and
            // Modern style, the first screen is the Modern main
            // menu shell, populated by the peer's real publish on
            // pairing (a UiFrame with no MenuView clears it to
            // the Classic grid). Toggle off / Classic: None,
            // launch byte-identical to before.
            let shell = engine::video::ui_publish_effective(
                video_launch.settings.ui_publish,
            ) && video_launch.settings.menu_style
                == engine::video::UiMenuStyle::Modern;
            let menu_share: engine::client::SharedMenuView =
                std::sync::Arc::new(std::sync::Mutex::new(
                    shell.then(engine::blitz_menu::main_menu_shell_view),
                ));
            // HudView share (slice 8): the paired Modern HUD
            // the session publishes per UiFrame.
            let hud_share: engine::client::SharedHudView =
                std::sync::Arc::new(std::sync::Mutex::new(None));
            // Slice 4: the transient share + the session-clock
            // epoch. The clock is created here (not inside the
            // session) so the app's frame clock and the
            // emitters' start times share an epoch.
            let transient_share: engine::client::SharedTransients =
                std::sync::Arc::new(std::sync::Mutex::new(None));
            // Video options (slice 2): the session forwards
            // Options picks here; the app applies + echoes.
            let (video_tx, video_rx) = std::sync::mpsc::channel::<proto::VideoSettingsRequestT>();
            // F0: Options style/toggle picks from the
            // game, forwarded by the session thread.
            let (ui_style_tx, ui_style_rx) =
                std::sync::mpsc::channel::<proto::UiStyleRequestT>();
            let session_clock = std::time::Instant::now();
            live_session = Some(engine::client::spawn_connect(
                std::path::Path::new(&socket),
                engine::client::ConnectConfig {
                    input: engine::client::ConnectInput::Channel(rx),
                    share: Some(share.clone()),
                    ui_share: Some(ui_share.clone()),
                    ui_mode_share: Some(ui_mode_share.clone()),
                    menu_share: Some(menu_share.clone()),
                    hud_share: Some(hud_share.clone()),
                    transient_share: Some(transient_share.clone()),
                    clock_start: Some(session_clock),
                    captures: None,
                    // Lane G: `--textures <voxelizer-output-dir>`
                    // doubles as the furniture model table
                    // source for the live world (the same dir
                    // the fixture paths load materials from).
                    models_dir: value_after(&args, "--textures").map(std::path::PathBuf::from),
                    // The same voxelizer dir holds the sprite
                    // atlas (`sprites.json`/`sprites.png` +
                    // `tile_sprites.json`): seat it for the
                    // session's captures too, so the windowed
                    // session and a headless capture of the same
                    // world draw the same entity billboards. The
                    // App seats its own copy for the live frame
                    // (see `App::new`).
                    billboards_dir: value_after(&args, "--textures").map(std::path::PathBuf::from),
                    video_requests: Some(video_tx),
                    ui_style: Some(engine::video::ui_style_request(
                        &video_launch.settings,
                    )),
                    ui_style_requests: Some(ui_style_tx),
                },
            ));
            Some(LiveWindowLink {
                share,
                ui_share,
                ui_mode_share,
                menu_share,
                hud_share,
                transient_share,
                clock_start: session_clock,
                input: tx,
                video_requests: video_rx,
                ui_style_requests: ui_style_rx,
            })
        }
        None => None,
    };
    if args.iter().any(|a| a == "--scene-report") {
        let r = world::bubble_report();
        println!(
            "bubble scene (2.13 data proxy): {} chunks, {} tiles stored, {} z-levels, {} non-air blocks",
            r.chunks, r.tiles_stored, r.levels, r.non_air_blocks
        );
        println!(
            "meshed (greedy, all levels visible): {} quads, {} vertices in {:.1} ms total ({:.3} ms/chunk)",
            r.quads,
            r.vertices,
            r.mesh_ms,
            r.mesh_ms / r.chunks as f64
        );
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "usage: voxel-engine [--headless-capture --snapshot stub-house \
             --camera x,y,yaw,pitch [--fp x,y,z,heading,pitch] [--fp-held-item overlay_id] [--fp-held-variant small|medium|large] [--distance d] [--cutaway z] [--renderer raster|rt] [--ao base|gtao|rt] [--aa off|taa] [--aa-frames N] [--background auto|sky|black] \
             [--textures voxelizer-output-dir] [--render-scale N] [--effects effects.json] \
             [--fx-fields-off] [--fx-post-off] [--billboards fixture|sample:<atlas-dir>|<atlas-dir>] \
             [--light-hour H] [--ui-stub] [--fine-props] \
             --size WxH --out file.png] [--scene-report] \
             [--renderer raster|rt] [--textures dir] [--effects effects.json] \
             [--billboards fixture|sample:<atlas-dir>|<atlas-dir>] [--light-hour H] [--ui-stub] \
             [--fine-props] [--window-mode windowed|borderless|fullscreen] \
             [--resolution WxH] [--connect <unix-socket> [--capture-first f.png] [--capture-end f.png] \
             [--textures dir] [--size WxH] [--distance d] [--yaw deg] [--pitch deg] [--fp x,y,z,heading,pitch]] \
             [--connect-window <unix-socket>] \
             (--fp x,y,z,heading,pitch: first-person capture at tile x,y level z, heading/pitch in degrees, heading 0=north clockwise, pitch +up clamped ±80; also accepted with --connect captures)"
        );
        return ExitCode::SUCCESS;
    }
    // Renderer default (Lane H, Joey's call 2026-11-24): a live
    // `--connect-window` session defaults to RT — ray tracing is
    // the default renderer for the live launch, and `--renderer
    // raster` is the opt-out. The fixture app keeps its raster
    // default (its gates and scripts name their renderer
    // explicitly), and an explicit `--renderer` always wins in
    // both. (This supersedes the pre-Lane-H stance that raster
    // stays default until RT frame time is measured on Joey's
    // 9070 XT; the measurement is still outstanding, now
    // post-decision.)
    let kind = match value_after(&args, "--renderer") {
        Some(s) => RendererKind::parse(&s).unwrap_or(RendererKind::Raster),
        None if live_link.is_some() => RendererKind::Rt,
        None => RendererKind::Raster,
    };
    let textures = value_after(&args, "--textures").map(std::path::PathBuf::from);
    let effects = value_after(&args, "--effects").map(std::path::PathBuf::from);
    let billboards = match value_after(&args, "--billboards") {
        Some(s) if s == "fixture" => Some(BillboardScene::fixture_crowd()),
        Some(s) if s.starts_with("sample:") => {
            match BillboardScene::sample_crowd(std::path::Path::new(&s["sample:".len()..])) {
                Ok(scene) => Some(scene),
                Err(e) => {
                    eprintln!("voxel-engine: --billboards atlas load failed: {e}");
                    return ExitCode::from(2);
                }
            }
        }
        Some(dir) => match BillboardScene::ultica_crowd(std::path::Path::new(&dir)) {
            Ok(scene) => Some(scene),
            Err(e) => {
                eprintln!("voxel-engine: --billboards atlas load failed: {e}");
                return ExitCode::from(2);
            }
        },
        _ => None,
    };
    let light_hour = value_after(&args, "--light-hour").and_then(|s| s.parse().ok());
    // HDR phase 3: --hdr auto|off (default off),
    // --paper-white <nits>.
    let hdr_mode = match value_after(&args, "--hdr") {
        Some(h) => match engine::hdr::HdrMode::parse(&h) {
            Some(mode) => mode,
            None => {
                eprintln!("voxel-engine: --hdr must be auto|off (got '{h}')");
                return ExitCode::from(2);
            }
        },
        None => engine::hdr::HdrMode::Off,
    };
    let paper_white_nits = match value_after(&args, "--paper-white") {
        Some(v) => match v.parse::<f32>() {
            Ok(n) if n > 0.0 => Some(n),
            _ => {
                eprintln!("voxel-engine: --paper-white must be nits > 0 (got '{v}')");
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    let code = windowed_main(WindowConfig {
        renderer_kind: kind,
        textures_dir: textures,
        effects,
        billboards,
        ui_stub: args.iter().any(|a| a == "--ui-stub"),
        light_hour,
        vehicle_fixture: args.iter().any(|a| a == "--vehicle-fixture"),
        transient_fixture_ms: value_after(&args, "--transient-fixture")
            .and_then(|s| s.parse().ok()),
        render_scale: value_after(&args, "--render-scale")
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&v| v >= 1)
            .unwrap_or(1),
        fine_props: args.iter().any(|a| a == "--fine-props"),
        hdr_mode,
        paper_white_nits,
        hdr_test_pattern: args.iter().any(|a| a == "--hdr-test-pattern"),
        video_launch,
        live: live_link,
    });
    // The window is closed and the app (with the key channel's
    // sender) is dropped: the session is draining to its clean
    // Shutdown. Join it so its report/exit is not lost.
    if let Some(handle) = live_session {
        match handle.join() {
            Ok(Ok(report)) => println!(
                "voxel-engine --connect-window: session ended — {} snapshots, {} deltas, {} inputs sent; player at {:?}",
                report.snapshots, report.deltas, report.inputs_sent, report.player_pos
            ),
            Ok(Err(e)) => eprintln!("voxel-engine --connect-window: session error: {e}"),
            Err(_) => eprintln!("voxel-engine --connect-window: session thread panicked"),
        }
    }
    code
}

/// The windowed app's half of a `--connect-window` session:
/// the shared slot the session thread publishes its live wire
/// scene into, and the channel key presses are forwarded to.
struct LiveWindowLink {
    share: engine::client::SharedWireScene,
    ui_share: engine::client::SharedUiScene,
    /// The shared slot the session publishes menu/map
    /// mode into (fp-review fix 1).
    ui_mode_share: engine::client::SharedUiMode,
    /// The shared slot the session publishes its paired
    /// `MenuView` into (slice 1B follow-up — the live Blitz
    /// menu source).
    menu_share: engine::client::SharedMenuView,
    /// The shared slot the session publishes its paired
    /// `HudView` into (slice 8 — the live Blitz HUD source).
    hud_share: engine::client::SharedHudView,
    /// The shared slot the session thread publishes its live
    /// transient snapshot into (slice 4).
    transient_share: engine::client::SharedTransients,
    /// The session-clock epoch (slice 4): the app's frame
    /// clock for transients is this Instant's elapsed time,
    /// the same epoch as the emitters' start times.
    clock_start: std::time::Instant,
    input: std::sync::mpsc::Sender<engine::client::LiveInput>,
    /// Video options (slice 2): picks from the game's
    /// Options rows, forwarded by the session thread; the
    /// app drains them in `about_to_wait`, applies through
    /// `apply_video_settings`, and echoes the corrected
    /// `VideoState` back on `input`.
    video_requests: std::sync::mpsc::Receiver<proto::VideoSettingsRequestT>,
    /// Fork Modern-UI publish F0 (plan §2.4): style/
    /// toggle picks from the game's Options rows,
    /// forwarded by the session thread; the app drains
    /// them in `about_to_wait`, persists, and echoes
    /// the authoritative `UiStyleRequest` back on
    /// `input`.
    ui_style_requests: std::sync::mpsc::Receiver<proto::UiStyleRequestT>,
}

/// Shared by the headless and windowed entry points: build the
/// Phase 2h scene inputs from CLI flags (`--billboards`,
/// `--light-hour`, `--ui-stub` at `ui_size`).
fn apply_scene_flags(
    cap: &mut CaptureArgs,
    args: &[String],
    ui_size: (u32, u32),
) -> Result<(), String> {
    if let Some(s) = value_after(args, "--billboards") {
        cap.billboards = Some(if s == "fixture" {
            BillboardScene::fixture_crowd()
        } else if let Some(dir) = s.strip_prefix("sample:") {
            BillboardScene::sample_crowd(std::path::Path::new(dir))?
        } else {
            BillboardScene::ultica_crowd(std::path::Path::new(&s))?
        });
    }
    // FP held-item capture seating (fp-review fix 4):
    // `--fp-held-item overlay_male_wielded_crowbar` seats a
    // player entity carrying that wielded overlay into the
    // billboard scene (the fixture crowds carry no player),
    // so a headless FP capture shows the held-item quad with
    // the tileset's own art. `--fp-held-variant
    // small|medium|large` seats the size variant (default
    // small, Joey's pick 2026-12-30) via the same env the
    // frame reads.
    if let Some(v) = value_after(args, "--fp-held-variant") {
        if !matches!(v.as_str(), "small" | "medium" | "large") {
            return Err(format!(
                "bad --fp-held-variant '{v}' (small|medium|large)"
            ));
        }
        std::env::set_var("CDDA_VOXEL_FP_HELD_VARIANT", v);
    }
    if let Some(id) = value_after(args, "--fp-held-item") {
        let scene = cap
            .billboards
            .as_mut()
            .ok_or("--fp-held-item needs --billboards <atlas dir> seated first")?;
        let tile = cap.fp_player_tile.unwrap_or([6, 8, 0]);
        let mut player =
            billboard::instance::FakeEntity::creature(u64::MAX, "player_male", tile);
        player.overlays = vec![id];
        scene.entities.push(player);
    }
    if let Some(h) = value_after(args, "--light-hour") {
        let hour: f32 = h.parse().map_err(|_| format!("bad --light-hour '{h}'"))?;
        cap.lighting = Some(engine::frame::LightingScene::fake_house(
            hour,
            lighting::WeatherKind::Clear,
        ));
    }
    if let Some(b) = value_after(args, "--light-bake") {
        let mode = match b.as_str() {
            "per-vertex" => engine::frame::BakeMode::PerVertex,
            "per-block" => engine::frame::BakeMode::PerBlock,
            _ => return Err(format!("bad --light-bake '{b}' (per-vertex|per-block)")),
        };
        match &mut cap.lighting {
            Some(lit) => lit.bake_mode = mode,
            None => {
                let mut lit =
                    engine::frame::LightingScene::fake_house(12.0, lighting::WeatherKind::Clear);
                lit.bake_mode = mode;
                cap.lighting = Some(lit);
            }
        }
    }
    // Phase 10 (§6): named sky environments for captures, so the
    // gate capture set is deterministic. The names resolve
    // through `SkyScene::named` — the same resolver the gate
    // matrix uses (slice 10.6), so the CLI and the gates cannot
    // drift. (The live windowed path takes its environment from
    // the client state; these names are the fake-data scripts.)
    // Black-unseen (Joey, 2026-12-24): capture background
    // override. Fixtures default ForceSky (D5); `auto`
    // judges from the wire player tile, or the camera-target
    // tile on a fixture. Live play ignores this (always
    // Auto, D7) — the live seating overwrites the policy.
    if let Some(b) = value_after(args, "--background") {
        cap.background.mode = lighting::BackgroundMode::parse(&b)
            .ok_or_else(|| format!("bad --background '{b}' (auto|sky|black)"))?;
    }
    if let Some(s) = value_after(args, "--sky") {
        cap.sky = Some(engine::frame::SkyScene::named(&s).ok_or_else(|| {
            format!(
                "bad --sky '{s}' (neutral|{{midnight,dawn,noon,dusk}}-{{clear,rain,fog,thunderstorm}})"
            )
        })?);
    }
    // Addendum 11 (emitter prototype): named emitter fixture
    // scenes, resolved through `EmitterScene::named` — the same
    // resolver the gate uses. The scene seats its companions
    // (sky / vehicles / lighting) wherever the args don't
    // already carry one, so the prototype capture is one flag.
    if let Some(s) = value_after(args, "--emitters") {
        let scene = engine::frame::EmitterScene::named(&s)
            .ok_or_else(|| format!("bad --emitters '{s}' (headlight-car)"))?;
        scene.seat_companions(cap);
        cap.emitters = Some(scene);
    }
    // Volumetric fog (slice 1, plan 2026-12-26; D1
    // world grid): --fog off|world, else CDDA_VOXEL_FOG,
    // else Off (plan D3). --fog-sigma / --fog-beam are
    // the AD sweep knobs. CLI/env only; slice 2 seats
    // the Options row.
    if let Ok(v) = std::env::var("CDDA_VOXEL_FOG") {
        cap.fog.mode = engine::fog::FogMode::parse(&v)
            .ok_or_else(|| format!("bad CDDA_VOXEL_FOG '{v}' (off|world)"))?;
    }
    if let Some(v) = value_after(args, "--fog") {
        cap.fog.mode = engine::fog::FogMode::parse(&v)
            .ok_or_else(|| format!("bad --fog '{v}' (off|world)"))?;
    }
    if let Some(v) = value_after(args, "--fog-sigma") {
        cap.fog.sigma_scale = v
            .parse()
            .map_err(|_| format!("bad --fog-sigma '{v}'"))?;
    }
    if let Some(v) = value_after(args, "--fog-beam") {
        cap.fog.beam_strength = v
            .parse()
            .map_err(|_| format!("bad --fog-beam '{v}'"))?;
    }
    if args.iter().any(|a| a == "--ui-stub") {
        let (store, note) = engine::frame::stub_ui_store(ui_size.0, ui_size.1, false)?;
        cap.ui = Some(engine::frame::prepare_ui(&store, &note)?);
    }
    // Phase 8 wiring demo scenes: the fixture car parked inside
    // the fake house, and the transient burst at a fixed clock.
    if args.iter().any(|a| a == "--vehicle-fixture") {
        cap.vehicles = Some(engine::frame::VehicleScene::fixture_car([4, 5, 0], 23.0));
    }
    if let Some(s) = value_after(args, "--transient-fixture") {
        let now_ms: u64 = s
            .parse()
            .map_err(|_| format!("bad --transient-fixture '{s}'"))?;
        cap.transients = Some(engine::frame::TransientScene::fixture_burst(now_ms));
    }
    // Phase 9 slice 2 rollout (9.10): fine prop stamping,
    // default OFF; parsed here so headless and windowed both
    // get it.
    if args.iter().any(|a| a == "--fine-props") {
        cap.fine_props = true;
    }
    Ok(())
}

/// `--connect` session config from CLI flags: capture paths,
/// the texture pack dir (textures + furniture models +
/// entity billboards all live there), capture size and camera
/// overrides. Pure parsing, unit-tested below.
fn connect_config(args: &[String]) -> Result<engine::client::ConnectConfig, String> {
    let textures = value_after(args, "--textures").map(std::path::PathBuf::from);
    let first = value_after(args, "--capture-first").map(std::path::PathBuf::from);
    let end = value_after(args, "--capture-end").map(std::path::PathBuf::from);
    let captures = if first.is_some() || end.is_some() {
        let size = match value_after(args, "--size") {
            Some(s) => {
                let mut it = s.split(['x', 'X']);
                let parsed = (
                    it.next().and_then(|v| v.parse().ok()),
                    it.next().and_then(|v| v.parse().ok()),
                );
                match parsed {
                    (Some(w), Some(h)) => (w, h),
                    _ => return Err(format!("--size must be WxH (got '{s}')")),
                }
            }
            None => (1280, 720),
        };
        let float_flag = |flag: &str| -> Result<Option<f32>, String> {
            match value_after(args, flag) {
                Some(v) => v
                    .parse()
                    .map(Some)
                    .map_err(|_| format!("bad {flag} '{v}'")),
                None => Ok(None),
            }
        };
        let background = match value_after(args, "--background") {
            Some(b) => Some(
                lighting::BackgroundMode::parse(&b)
                    .ok_or_else(|| format!("bad --background '{b}' (auto|sky|black)"))?,
            ),
            None => None,
        };
        Some(engine::client::ConnectCaptures {
            first,
            end,
            size,
            textures: textures.clone(),
            distance: float_flag("--distance")?,
            yaw_deg: float_flag("--yaw")?,
            pitch_deg: float_flag("--pitch")?,
            background,
            live_emitters: match value_after(args, "--live-emitters") {
                Some(v) => Some(
                    engine::video::wall_cutaway_env_override_from(Some(v.as_str()))
                        .ok_or_else(|| format!("--live-emitters must be on|off (got '{v}')"))?,
                ),
                None => None,
            },
            wall_panels: match value_after(args, "--wall-panels") {
                Some(v) => Some(
                    engine::video::wall_cutaway_env_override_from(Some(v.as_str()))
                        .ok_or_else(|| format!("--wall-panels must be on|off (got '{v}')"))?,
                ),
                None => None,
            },
            renderer: match value_after(args, "--renderer") {
                Some(r) => engine::capture::RendererKind::parse(&r)
                    .ok_or_else(|| format!("bad --renderer '{r}' (raster|rt)"))?,
                None => engine::capture::RendererKind::Raster,
            },
            // First-person capture (Phase 0): --fp
            // x,y,z,heading,pitch, degrees — same form as the
            // headless flag; malformed is an error, never a
            // silent orbit capture.
            fp: match value_after(args, "--fp") {
                Some(f) => Some(engine::camera::FpCapture::parse(&f).ok_or_else(|| {
                    format!("--fp must be x,y,z,heading,pitch in degrees (got '{f}')")
                })?),
                None => None,
            },
        })
    } else {
        None
    };
    // F0 (plan §2.4): a headless --connect session is
    // still the engine — seat the persisted toggle/style
    // (settings file + env override) so a fork smoke
    // session publishes exactly as the windowed one
    // would. Picks have no app to apply to and are
    // logged/dropped by the session.
    let settings = VideoLaunch::resolve(engine::video::CliOverrides::default()).settings;
    Ok(engine::client::ConnectConfig {
        captures,
        models_dir: textures.clone(),
        billboards_dir: textures,
        ui_style: Some(engine::video::ui_style_request(&settings)),
        ..Default::default()
    })
}

fn value_after(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn headless_main(args: &[String]) -> ExitCode {
    let mut cap = CaptureArgs::default();
    if let Some(s) = value_after(args, "--snapshot") {
        cap.snapshot = s;
    }
    if let Some(c) = value_after(args, "--camera") {
        let parts: Vec<f32> = c.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        if parts.len() == 4 {
            cap.camera_target = (parts[0], parts[1]);
            cap.yaw_deg = parts[2];
            cap.pitch_deg = parts[3];
        } else {
            eprintln!("headless-capture: --camera must be x,y,yaw,pitch (got '{c}')");
            return ExitCode::from(2);
        }
    }
    if let Some(d) = value_after(args, "--distance") {
        match d.parse() {
            Ok(v) => cap.distance = v,
            Err(_) => {
                eprintln!("headless-capture: bad --distance '{d}'");
                return ExitCode::from(2);
            }
        }
    }
    if let Some(z) = value_after(args, "--cutaway") {
        match z.parse() {
            Ok(v) => cap.cutaway_z = v,
            Err(_) => {
                eprintln!("headless-capture: bad --cutaway '{z}'");
                return ExitCode::from(2);
            }
        }
    }
    // First-person capture (plan Phase 0): --fp
    // x,y,z,heading,pitch — tile coords (centres are n.5,
    // as --camera), game z-level, heading/pitch in DEGREES
    // (the existing flags' convention). Heading 0 = north,
    // clockwise; pitch positive up, clamped ±80. The anchor
    // takes the fixture billboard base lift (the 1-unit floor
    // slab); camera_target follows the FP tile for the
    // target-derived companions, and without an explicit
    // --cutaway the cutaway top is z + 1 (the live loop's
    // HideAbove(1) seating). Unknown flags are silently
    // ignored by this parser, so a malformed --fp is a hard
    // error here, never a silent orbit capture.
    if let Some(f) = value_after(args, "--fp") {
        match engine::camera::FpCapture::parse(&f) {
            Some(fp) => {
                cap.fp = Some(fp.camera(1.0));
                cap.fp_player_tile = Some(fp.player_tile());
                cap.camera_target = (fp.x, fp.y);
                if value_after(args, "--cutaway").is_none() {
                    cap.cutaway_z = fp.z + 1;
                }
            }
            None => {
                eprintln!(
                    "headless-capture: --fp must be x,y,z,heading,pitch in degrees (got '{f}')"
                );
                return ExitCode::from(2);
            }
        }
    }
    if let Some(s) = value_after(args, "--size") {
        let mut it = s.split(['x', 'X']);
        let (w, h) = (
            it.next().and_then(|v| v.parse().ok()),
            it.next().and_then(|v| v.parse().ok()),
        );
        match (w, h) {
            (Some(w), Some(h)) => cap.size = (w, h),
            _ => {
                eprintln!("headless-capture: --size must be WxH (got '{s}')");
                return ExitCode::from(2);
            }
        }
    }
    if let Some(r) = value_after(args, "--renderer") {
        match RendererKind::parse(&r) {
            Some(k) => cap.renderer = k,
            None => {
                eprintln!("headless-capture: --renderer must be raster|rt (got '{r}')");
                return ExitCode::from(2);
            }
        }
    }
    if let Some(t) = value_after(args, "--textures") {
        cap.textures = Some(t.into());
    }
    // AO-modes lane: headless AO from --ao, else the env
    // override (CDDA_VOXEL_AO / legacy CDDA_VOXEL_RTAO),
    // else the Ray-traced default. The settings file is
    // the windowed app's; headless never reads it (the
    // video slices' existing split).
    cap.ao_env_override = engine::video::ao_env_override().is_some();
    cap.ao_mode = engine::video::ao_env_override().unwrap_or_default();
    if let Some(a) = value_after(args, "--ao") {
        match AoMode::parse(&a) {
            Some(mode) => {
                cap.ao_mode = mode;
                // --ao is an explicit override like the env:
                // it wins over the FP GTAO->RTAO rule.
                cap.ao_env_override = true;
            }
            None => {
                eprintln!("headless-capture: --ao must be base|gtao|rt (got '{a}')");
                return ExitCode::from(2);
            }
        }
    }
    // TAA lane: headless AA from --aa (default Off,
    // the row's default; the settings file is the
    // windowed app's, as with --ao). --aa-frames N
    // renders N consecutive frames through one TAA
    // history and captures the last (deterministic
    // accumulation for gates/captures).
    if let Some(a) = value_after(args, "--aa") {
        match AaMode::parse(&a) {
            Some(mode) => cap.aa_mode = mode,
            None => {
                eprintln!("headless-capture: --aa must be off|taa (got '{a}')");
                return ExitCode::from(2);
            }
        }
    }
    if let Some(n) = value_after(args, "--aa-frames") {
        match n.parse::<u32>() {
            Ok(v) if v >= 1 => cap.aa_frames = v,
            _ => {
                eprintln!("headless-capture: --aa-frames must be an integer >= 1 (got '{n}')");
                return ExitCode::from(2);
            }
        }
    }
    // Wall cutaway A/B: --wall-cutaway on|off, else env,
    // else default on (D7=A).
    cap.wall_cutaway =
        engine::video::wall_cutaway_env_override().unwrap_or(true);
    if let Some(v) = value_after(args, "--wall-cutaway") {
        match engine::video::wall_cutaway_env_override_from(Some(v.as_str())) {
            Some(on) => cap.wall_cutaway = on,
            None => {
                eprintln!("headless-capture: --wall-cutaway must be on|off (got '{v}')");
                return ExitCode::from(2);
            }
        }
    }
    // Live emitters A/B: --live-emitters on|off, else env,
    // else DEFAULT ON (Joey's explicit exception
    // 2026-12-26; PC frame-time his acceptance).
    cap.live_emitters_enabled =
        engine::video::live_emitters_env_override().unwrap_or(true);
    if let Some(v) = value_after(args, "--live-emitters") {
        match engine::video::wall_cutaway_env_override_from(Some(v.as_str())) {
            Some(on) => cap.live_emitters_enabled = on,
            None => {
                eprintln!("headless-capture: --live-emitters must be on|off (got '{v}')");
                return ExitCode::from(2);
            }
        }
    }
    // Wall panels A/B: --wall-panels on|off, else env
    // CDDA_VOXEL_WALL_LINE, else default OFF (D8; the
    // settings file is the windowed app's, as --ao).
    cap.wall_panels = engine::video::wall_panels_env_override().unwrap_or(false);
    if let Some(v) = value_after(args, "--wall-panels") {
        match engine::video::wall_cutaway_env_override_from(Some(v.as_str())) {
            Some(on) => cap.wall_panels = on,
            None => {
                eprintln!("headless-capture: --wall-panels must be on|off (got '{v}')");
                return ExitCode::from(2);
            }
        }
    }
    // Wall-line LOD: env radius/AD default inside wall
    // panels, one-shot pure radius (empty hysteresis).
    match engine::scene_prep::wall_lod_seat(cap.wall_panels, Default::default()) {
        Ok(lod) => cap.wall_lod = lod,
        Err(e) => {
            eprintln!("headless-capture: {e}");
            return ExitCode::from(2);
        }
    }
    if let Some(s) = value_after(args, "--render-scale") {
        match s.parse::<u32>() {
            Ok(v) if v >= 1 => cap.render_scale = v,
            _ => {
                eprintln!("headless-capture: --render-scale must be an integer >= 1 (got '{s}')");
                return ExitCode::from(2);
            }
        }
    }
    if let Some(e) = value_after(args, "--effects") {
        cap.effects = Some(e.into());
    }
    if args.iter().any(|a| a == "--hdr-test-pattern") {
        cap.hdr_test_pattern = true;
    }
    // Assistant default: seat an output headroom headless
    // (pattern/roll-off verification); live seats the
    // display's. Default 0 = raw highlights.
    if let Some(h) = value_after(args, "--hdr-headroom") {
        match h.parse::<f32>() {
            Ok(v) if v >= 1.0 => cap.hdr_headroom = v,
            _ => {
                eprintln!("headless-capture: --hdr-headroom must be >= 1 (got '{h}')");
                return ExitCode::from(2);
            }
        }
    }
    // HDR plan: --hdr auto|off, default off. Headless
    // `auto` renders the offscreen HDR frame (no surface
    // to query; float readback, PNG is the clamped
    // encode). The windowed loop chooses from the
    // surface's format_capabilities (phase 3).
    if let Some(h) = value_after(args, "--hdr") {
        match engine::hdr::HdrMode::parse(&h) {
            Some(engine::hdr::HdrMode::Auto) => {
                cap.scene_format = engine::hdr::HDR_FORMAT;
            }
            Some(engine::hdr::HdrMode::Off) => {}
            None => {
                eprintln!("headless-capture: --hdr must be auto|off (got '{h}')");
                return ExitCode::from(2);
            }
        }
    }
    if args.iter().any(|a| a == "--macro-debug-height") {
        cap.macro_debug_height = true;
    }
    if args.iter().any(|a| a == "--fx-fields-off") {
        cap.fx_fields = false;
    }
    if args.iter().any(|a| a == "--fx-post-off") {
        cap.fx_post = false;
    }
    if let Some(o) = value_after(args, "--out") {
        cap.out = o.into();
    }
    if let Some(m) = value_after(args, "--blitz-menu") {
        // Slice 1B retry + slices 2-3: render a Blitz menu
        // over the frame ("options", "inventory",
        // "inventory-collapsed", "crafting").
        if m != "options"
            && m != "options-video"
            && m != "options-video-confirm"
            && m != "inventory"
            && m != "inventory-repair"
            && m != "crafting-batch"
            && m != "inventory-collapsed"
            && m != "crafting"
            && m != "crafting-req-materials"
            && m != "crafting-req-skill"
            && m != "character"
            && m != "hud"
            && m != "hud-moved"
            && m != "pickup"
            && m != "transfer"
            && m != "transfer-amount"
            && m != "selector"
            && m != "item-action"
            && m != "palette"
            && m != "look"
            && m != "extended-desc"
            && m != "targeting"
            && m != "wait"
            && m != "log"
            && m != "main-menu"
            && m != "main-menu-shell"
            && m != "main-menu-fork"
            && m != "worldgen-fork"
            && m != "pick-world"
            && m != "prompt"
            && m != "text-input"
            && m != "chargen-fork-scenario"
            && m != "chargen-fork-profession"
            && m != "chargen-fork-stats"
            && m != "chargen-fork-traits"
            && m != "chargen-fork-skills"
            && m != "chargen-fork-review"
            && m != "chargen-picker"
            && m != "context"
            && m != "help"
            && m != "list-items"
            && m != "bionics"
            && m != "mutations"
            && m != "medical"
            && m != "construction"
            && m != "zones"
            && m != "overmap"
            && m != "missions"
            && m != "missions-populated"
            && m != "factions"
            && m != "dialogue"
            && m != "trade"
            && m != "managers"
            && m != "managers-safemode"
            && m != "diary"
            && m != "chargen-stats"
            && m != "chargen-traits"
            && m != "worldgen"
            && m != "two-source-adjacent"
            && m != "two-source-vehicle"
            && m != "equipment"
            && m != "equipment-empty"
            && m != "debug"
            && m != "editmap"
            && m != "sokoban"
            && m != "minesweeper"
            && m != "lights-on"
            && m != "vehicle"
            && m != "vehicle-install"
        {
            eprintln!(
                "headless-capture: --blitz-menu must be options, options-video, options-video-confirm, inventory, inventory-repair, inventory-collapsed, crafting, crafting-batch, crafting-req-materials, crafting-req-skill, character, hud, hud-moved, pickup, transfer, transfer-amount, selector, item-action, palette, look, extended-desc, targeting, wait, log, main-menu, main-menu-shell, main-menu-fork, worldgen-fork, pick-world, prompt, text-input, chargen-fork-scenario, chargen-fork-profession, chargen-fork-stats, chargen-fork-traits, chargen-fork-skills, chargen-fork-review, chargen-picker, context, help, list-items, bionics, mutations, medical, construction, zones, overmap, missions, missions-populated, factions, dialogue, trade, managers, managers-safemode, diary, chargen-stats, chargen-traits, worldgen, two-source-adjacent, two-source-vehicle, equipment, equipment-empty, debug, editmap, sokoban, minesweeper, lights-on, vehicle or vehicle-install (got '{m}')"
            );
            return ExitCode::from(2);
        }
        cap.blitz_menu = Some(m);
    }
    let ui_size = cap.size;
    if let Err(e) = apply_scene_flags(&mut cap, args, ui_size) {
        eprintln!("headless-capture: {e}");
        return ExitCode::from(2);
    }
    // Wall-cutaway eye quadrant: from the orbit yaw, or —
    // first-person Phase 0 — opposite the FP heading (the
    // quadrant an orbit camera looking the same way sits in;
    // disabling the cutaway in FP is Phase 1).
    cap.wall_eye_dir = match cap.fp {
        Some(fp) => engine::cutaway::eye_dir_for_yaw(fp.heading_deg + 180.0),
        None => engine::cutaway::eye_dir_for_yaw(cap.yaw_deg),
    };
    match run_capture(&cap) {
        Ok(outcome) => {
            // Slice 2: the RT capture prints the tree build's
            // measured quantities — leaves / nodes / build_ms /
            // culled chunks — so a capture proves the prune
            // happened without opening the tree. Raster keeps
            // the old one-line form.
            if cap.renderer == RendererKind::Rt {
                println!(
                    "headless-capture: wrote {} ({}x{}, renderer rt, {} voxels, {} nodes, {:.1} ms build, {} culled chunks, {} distinct colors)",
                    outcome.out.display(),
                    outcome.size.0,
                    outcome.size.1,
                    outcome.quads,
                    outcome.rt_nodes,
                    outcome.rt_build_ms,
                    outcome.rt_culled_chunks,
                    outcome.distinct_colors
                );
            } else {
                println!(
                    "headless-capture: wrote {} ({}x{}, renderer raster, {} quads, {} distinct colors)",
                    outcome.out.display(),
                    outcome.size.0,
                    outcome.size.1,
                    outcome.quads,
                    outcome.distinct_colors
                );
            }
            if let (Some(max_rgb), Some(over)) =
                (outcome.hdr_max_rgb, outcome.hdr_pixels_over_white)
            {
                println!(
                    "headless-capture: hdr float readback max_rgb={max_rgb:.3} pixels_over_white={over}"
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

// ---------------------------------------------------------------------
// Windowed app (Phase 2h: a thin shell over the live frame loop —
// every frame is composed by `frame::render_frame`, the same
// function the headless capture reads back, and presented with a
// plain blit. There is no second, windowed-only composition.)
// ---------------------------------------------------------------------

/// Everything the windowed app was launched with.
struct WindowConfig {
    renderer_kind: RendererKind,
    textures_dir: Option<std::path::PathBuf>,
    effects: Option<std::path::PathBuf>,
    billboards: Option<engine::frame::BillboardScene>,
    ui_stub: bool,
    light_hour: Option<f32>,
    vehicle_fixture: bool,
    transient_fixture_ms: Option<u64>,
    render_scale: u32,
    fine_props: bool,
    hdr_mode: engine::hdr::HdrMode,
    paper_white_nits: Option<f32>,
    hdr_test_pattern: bool,
    /// Video options (slice 1): resolved settings (settings
    /// file + CLI overrides) the window opens with, plus where
    /// later changes persist.
    video_launch: VideoLaunch,
    /// `--connect-window`: seat the live session's wire world
    /// (see `LiveWindowLink`). `None` = the fixture app.
    live: Option<LiveWindowLink>,
}

struct GpuState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    /// Slice 1B retry: the Instance/Adapter are retained (not
    /// dropped after `request_device` as before) so a
    /// `wgpu_context::DeviceHandle` — which needs all four of
    /// instance/adapter/device/queue — can be built for the Blitz
    /// menu renderer on the engine's own device. The live loop
    /// reads them in `sync_blitz_menu` (MenuView follow-up).
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// HW RT context on the shared device (Step 2), seated
    /// into `frame_args.hw_context` at device creation.
    /// `None` on the plain fallback device. Owned here for
    /// the session (plan: `GpuState` owns it); the frame
    /// path reads the seated clone.
    #[allow(dead_code)]
    hw_context: Option<std::sync::Arc<hwrt::HwContext>>,
    config: wgpu::SurfaceConfiguration,
    blit: engine::frame::PresentBlit,
    size: (u32, u32),
    hdr_choice: engine::hdr::SurfaceChoice,
}

/// The live Blitz menu (slice 1B follow-up): the document
/// and renderer built from the published `MenuView` alone.
/// Rebuilt when the view or the window size changes;
/// hover moves re-render in place. Its texture seats
/// `CaptureArgs::blitz_ui`, composited after the grid UI
/// through the same `UiPass::draw_view` the capture path
/// uses — over the grid, so a Modern menu wins and the
/// world shows around the panel.
struct LiveBlitzMenu {
    view: proto::MenuViewT,
    doc: blitz_html::HtmlDocument,
    renderer: engine::blitz_menu::BlitzMenuRenderer,
    size: (u32, u32),
    /// The hovered payload element id (slice 8: any
    /// tab/row/button, not just Options rows) — re-render
    /// only when it changes.
    hover_id: Option<String>,
}

/// The live Blitz HUD (slice 8): the document and
/// renderer built from the published `HudView` alone.
/// Rebuilt when the view or the window size changes; its
/// texture seats `frame_args.blitz_hud`, composited under
/// any Blitz menu — and seating it suppresses the sim
/// grid UI, so a Modern frame has no sim-drawn layer.
struct LiveBlitzHud {
    view: proto::HudViewT,
    renderer: engine::blitz_menu::BlitzMenuRenderer,
    size: (u32, u32),
    /// Layout the seated document was built at (HUD
    /// redesign: movable/resizable windows — a layout
    /// change rebuilds exactly like a view change).
    layout: engine::blitz_menu::HudLayout,
}

struct App {
    gpu: Option<GpuState>,
    hdr_mode: engine::hdr::HdrMode,
    paper_white_nits: Option<f32>,
    hdr_requery_pending: std::cell::Cell<bool>,
    /// The frame template `render_frame` runs each redraw; camera,
    /// cutaway, size and animation time are synced into it in
    /// place (no per-frame clone — the billboard atlas is an
    /// image).
    frame_args: CaptureArgs,
    camera: OrbitCamera,
    cutaway: CutawayState,
    overlay: DebugOverlay,
    fps_counter: FpsCounter,
    pacer: FramePacer,
    /// RT scene cache for the live loop: the built RT scene
    /// (trees + textures + pipelines) is reused across frames
    /// until the scene-determining inputs change — without it
    /// every presented frame repaid the full build and the RT
    /// demo ran at 0 fps.
    rt_cache: Option<engine::rt::RtSceneCache>,
    /// Wall-line LOD hysteresis state: the fine set the
    /// last rendered frame seated, fed back as the next
    /// frame's previous set (`CaptureArgs::wall_lod`)
    /// so boundary tiles flip at most once per crossing
    /// direction. Empty until wall panels first seat.
    wall_lod_prev: std::collections::BTreeSet<(i32, i32, i32)>,
    /// Per-dispatch workgroup cap for the RT renderer, decided
    /// from the window's adapter in `resumed` (see
    /// `treebuild::render::dispatch_cap_for_adapter`): software
    /// adapters keep the llvmpipe-safe cap, hardware GPUs render
    /// in a single dispatch. Defaults to the software cap until
    /// `resumed` runs.
    rt_dispatch_cap: u32,
    /// Stub UI store + router (Phase 2h.4 windowed half): clicks
    /// route through the Phase 4 input router and land in
    /// `input_sink` — the engine has no IPC socket client yet, so
    /// the sink is an in-process log standing in for the fork's
    /// input channel (live seating is 0.1/0.2 territory).
    ui_store: Option<ui_share::UiShmStore>,
    router: Option<ui_share::input::InputRouter>,
    input_sink: Vec<proto::InputT>,
    /// `--connect-window` seating: the session thread's
    /// published live wire scene (polled per frame into
    /// `frame_args.wire`) and the channel key presses are
    /// forwarded to as session Inputs.
    live_share: Option<engine::client::SharedWireScene>,
    /// The session thread's published UI frames, polled per
    /// frame into `frame_args.ui` (the live menu source —
    /// without it the window composites only the `--ui-stub`
    /// fixture and no sim menu can appear).
    live_ui_share: Option<engine::client::SharedUiScene>,
    /// The session's published menu/map mode
    /// (fp-review fix 1): authoritative for `live_mode`
    /// once the peer has signalled one — it lands even
    /// with grid publish off, where no prepared frame
    /// ever seats. `None` outside a live session.
    live_ui_mode_share: Option<engine::client::SharedUiMode>,
    /// The session's paired `MenuView` share (slice 1B
    /// follow-up), polled per frame into the Blitz menu
    /// below. `None` outside a live session.
    live_menu_share: Option<engine::client::SharedMenuView>,
    /// The live Blitz menu: document + renderer built from
    /// the published `MenuView` alone (no sim in the live
    /// loop). `Some` exactly while a Modern menu is open;
    /// its texture seats `frame_args.blitz_ui`.
    live_blitz: Option<LiveBlitzMenu>,
    /// The last `MenuView` whose Blitz build/render failed:
    /// not retried until the published view changes (the
    /// grid menu shows meanwhile — the fallback).
    live_blitz_failed: Option<proto::MenuViewT>,
    /// The session's paired `HudView` share (slice 8),
    /// polled per frame into the Blitz HUD below. `None`
    /// outside a live session.
    live_hud_share: Option<engine::client::SharedHudView>,
    /// The live Blitz HUD: document + renderer built from
    /// the published `HudView` alone. `Some` exactly while
    /// the global style is Modern; its texture seats
    /// `frame_args.blitz_hud`.
    live_hud: Option<LiveBlitzHud>,
    /// The last `HudView` whose Blitz build/render failed:
    /// not retried until the published view changes.
    live_hud_failed: Option<(proto::HudViewT, engine::blitz_menu::HudLayout)>,
    /// Session HUD layout (mockup 03 default until the
    /// user moves/resizes a window; session-only, D5).
    hud_layout: engine::blitz_menu::HudLayout,
    /// True once the user customises the layout: before
    /// that, the layout re-derives from the window size
    /// so the default anchors hold at any resolution.
    hud_layout_customized: bool,
    /// In-flight HUD window drag: the press, the grab
    /// point, and the layout at grab time (deltas apply
    /// from that base, never accumulate). While set,
    /// cursor moves drag the window — no camera orbit,
    /// no pan, no game input.
    hud_drag: Option<(
        engine::blitz_menu::HudPress,
        (f64, f64),
        engine::blitz_menu::HudLayout,
    )>,
    /// True while a right-button press was consumed by a
    /// Modern UI surface (HUD window / inventory row): its
    /// release is swallowed wherever it lands, so a
    /// consumed press never pairs with a forwarded
    /// release (Joey 2026-12-14: right clicks must not
    /// reach the ground behind the menu).
    right_press_consumed: bool,
    /// The session thread's published transient snapshot,
    /// polled per frame into `frame_args.transients` (slice 4
    /// — the live scratch/tracer source). Re-stamped to the
    /// frame clock on the shared session epoch below.
    live_transient_share: Option<engine::client::SharedTransients>,
    /// The session-clock epoch for live transients (slice 4):
    /// `Some` exactly when a live session is linked.
    live_clock_start: Option<std::time::Instant>,
    /// Session-scoped per-frame scratch (E1, slice 4): the
    /// billboard pack + uploaded packed-atlas texture + the
    /// field/quad instance buffers, reused across frames
    /// instead of rebuilt per frame. Lives in `App` so it
    /// survives redraws, exactly like `rt_cache`.
    frame_scratch: engine::frame::FrameScratch,
    /// Seq of the last published UI frame seated into
    /// `frame_args.ui` (re-seat only on a newer frame).
    live_ui_seq: u64,
    /// The sim's current UI mode, as last published on the
    /// UI share (MapInput = map focus; UiInput = a menu is
    /// open). Key routing is gated on it: while a menu is
    /// open, every key belongs to the sim — Q yaw and
    /// PgUp/PgDn cutaway are MapInput-only. Updated by
    /// `poll_live` straight from the share, not only when a
    /// frame seats, so the first key pressed after a menu
    /// opens already routes by the new mode.
    live_mode: proto::UiMode,
    /// Current keyboard modifiers: forwarded keys carry
    /// the modifier bitmask the wire Input defines
    /// (1=shift, 2=ctrl, 4=alt, 8=meta). No menu binding
    /// reads it since Ctrl+K was removed 2026-12-09
    /// (palette is F4); kept for wire completeness.
    live_modifiers: Modifiers,
    live_input: Option<std::sync::mpsc::Sender<engine::client::LiveInput>>,
    /// Request-id counter for live LookAround terrain picks
    /// (menu-mouse): each terrain click in LookAround runs a
    /// pick against the live wire scene and the PickResult
    /// carries the next id.
    pick_request_id: u64,
    cursor: (f64, f64),
    drag_from: Option<(f64, f64)>,
    /// Middle-drag pan anchor (mouse-camera lane): set on a
    /// middle press in MapInput, cleared on release. Separate
    /// from `drag_from` (left-drag orbit) — the two gestures
    /// must never mix.
    pan_from: Option<(f64, f64)>,
    /// Player tile the camera last followed (mouse-camera
    /// lane): `sync_frame_args` recentres only when this
    /// changes, so a middle-drag pan survives publishes
    /// with the player standing still — and the pan offset
    /// below is re-applied, so it survives player moves
    /// too (Joey 2026-12-07).
    last_follow_tile: Option<[i32; 3]>,
    /// Middle-drag pan offset, world space (mouse-camera
    /// lane, Joey 2026-12-07): the camera target is the
    /// player position PLUS this offset. Every middle-drag
    /// pan step adds its world delta here as well as to
    /// the target, so the follow step can keep the pan
    /// when the player moves instead of snapping back
    /// onto them. Starts at zero: with no pan, follow
    /// lands exactly on the player.
    pan_offset: Vec3,
    /// Video options (slice 1): current settings (in
    /// `video.settings` — mode, resolution, remembered
    /// windowed size), the settings-file path, and whether a
    /// CLI override suppresses writes this run.
    video: VideoLaunch,
    /// Video options (slice 2): Options picks forwarded by
    /// the session thread, drained in `about_to_wait`.
    /// `None` outside a live session (the fixture app's
    /// Options rows stay disabled — no echo ever sent).
    live_video_requests: Option<std::sync::mpsc::Receiver<proto::VideoSettingsRequestT>>,
    /// Fork Modern-UI publish F0 (plan §2.4):
    /// style/toggle picks forwarded by the session
    /// thread, drained in `about_to_wait`. `None`
    /// outside a live session.
    live_ui_style_requests: Option<std::sync::mpsc::Receiver<proto::UiStyleRequestT>>,
    /// When the remembered windowed size last changed by
    /// dragging: the `VideoState` echo for a drag is
    /// coalesced until the size settles (a drag fires a
    /// resize per pixel; the sim republishes per echo).
    video_drag_echo_since: Option<Instant>,
    /// Keep/revert confirm (slice 4, D7=A): an exclusive
    /// change applied but unconfirmed. While this is set,
    /// `video.settings` is the pending mode and the
    /// settings file still holds `pending.previous` —
    /// persistence happens on Keep, auto-revert on the
    /// deadline (ticked in `about_to_wait`, regardless of
    /// which screen the sim is showing).
    video_pending: Option<PendingConfirm>,
    /// Whole seconds left at the last confirm echo, so
    /// the countdown re-echoes once per second tick
    /// rather than every frame.
    video_confirm_echo_second: Option<u32>,
    /// First-person live state (plan Phase 3): heading/
    /// pitch, the sim-confirmed player tile, and the
    /// gliding anchor. Seated into `frame_args.fp` per
    /// frame while the First person setting (or its env
    /// override) is on and a live wire world is present;
    /// kept across toggle off/on so heading survives.
    fp_live: engine::fp_live::FpLive,
    /// Window focus as last reported (Phase 3): pointer
    /// lock releases on focus loss. Starts true; the
    /// first Focused event corrects it.
    fp_focused: bool,
    /// Whether the pointer is currently grabbed+hidden
    /// for FP mouse-look (Phase 3). The desired state is
    /// `fp_live::pointer_lock_desired`; this is what was
    /// actually applied to the window.
    pointer_locked: bool,
    /// WASD chord state machine (plan Phase 3b): held
    /// WASD keys, the chord window, and the reply-gated
    /// repeat. Fed press/release events by the keyboard
    /// handler, ticked in `about_to_wait`, answered by
    /// `wasd_poll_reply` when the move takes effect
    /// (player tile / turn change), cleared on
    /// focus loss / menu open / scheme switch. Inert in
    /// the Classic scheme (routing never feeds it).
    wasd: engine::wasd::ChordMachine,
    /// Which publish answers the last sent WASD move
    /// (fp-review fix 2): armed with the player-tile /
    /// turn stamp at send time, released only when a
    /// publish changes one of those facts. UI frames
    /// and light-only deltas republish the same stamp
    /// and answer nothing — the pre-fix any-publish
    /// edge tracking queued extra steps from them.
    wasd_reply_gate: engine::wasd::MoveReplyGate,
    started: Instant,
}

impl App {
    fn new(cfg: WindowConfig) -> Self {
        // Follow target: house center tile (6,6) -> world (6, top, -6).
        let camera = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
        let mut frame_args = CaptureArgs {
            hdr_test_pattern: cfg.hdr_test_pattern,
            renderer: cfg.renderer_kind,
            render_scale: cfg.render_scale,
            // TAA lane: the persisted AA row seats the
            // first frame; picks re-seat it live.
            aa_mode: cfg.video_launch.settings.aa,
            wall_cutaway: engine::video::wall_cutaway_env_override()
                .unwrap_or(cfg.video_launch.settings.wall_cutaway),
            wall_panels: engine::video::wall_panels_effective(
                cfg.video_launch.settings.wall_panels,
            ),
            fine_props: cfg.fine_props,
            textures: cfg.textures_dir,
            effects: cfg.effects,
            billboards: cfg.billboards,
            // Phase 10 (10.6): the windowed app runs under a
            // seated sky — `--light-hour`'s fake day (the same
            // hour the bake below uses), else the §6 neutral
            // environment. Before 10.6 the sky stayed None (raw
            // neutral uniforms) while `--light-hour` moved only
            // the bake, so the window showed a noon sky over a
            // midnight bake.
            sky: Some(match cfg.light_hour {
                Some(h) => engine::frame::SkyScene::fake_day(h, 4),
                None => engine::frame::SkyScene::neutral_env(),
            }),
            lighting: cfg
                .light_hour
                .map(|h| engine::frame::LightingScene::fake_house(h, lighting::WeatherKind::Clear)),
            vehicles: cfg
                .vehicle_fixture
                .then(|| engine::frame::VehicleScene::fixture_car([4, 5, 0], 23.0)),
            transients: cfg
                .transient_fixture_ms
                .map(engine::frame::TransientScene::fixture_burst),
            ..CaptureArgs::default()
        };
        // Wall-line LOD initial seating (env radius/AD
        // default inside wall panels; hysteresis set
        // starts empty = pure radius first frame).
        frame_args.wall_lod = engine::scene_prep::wall_lod_seat(
            frame_args.wall_panels,
            Default::default(),
        )
        .expect("CDDA_VOXEL_WALL_LINE_LOD");
        // Live session seating (`--connect-window`): the frame
        // renders the session's wire world, so the fixture
        // companions come off — a fake-house light grid or sky
        // over a wire world would mask/shade tiles the game
        // never reported. The wire world's OWN companions take
        // their place per publish in `sync_frame_args` (Lane
        // H: the published scene carries the snapshot-derived
        // lighting scene + environment sample). Transients
        // arrive from the transient share per frame in
        // `sync_frame_args` (slice 4); vehicles arrive inside
        // the published wire scene itself (Lane V:
        // `WireScene::vehicles`, derived from the snapshot —
        // the fixture `vehicles` slot stays None live).
        // Until the first Snapshot publishes, `wire` stays
        // None and the frame is the default fixture.
        let (
            live_share,
            live_ui_share,
            live_ui_mode_share,
            live_menu_share,
            live_hud_share,
            live_transient_share,
            live_clock_start,
            live_input,
            live_video_requests,
            live_ui_style_requests,
        ) = match cfg.live {
            Some(link) => {
                frame_args.sky = None;
                frame_args.lighting = None;
                frame_args.vehicles = None;
                frame_args.transients = None;
                // Entity billboards (the player included): seat
                // an empty scene over the sprite atlas from the
                // textures dir — the same dir the session loads
                // its model table from; it holds `sprites.json`
                // + `tile_sprites.json`. `sync_frame_args` fills
                // its entities + lift from every published wire
                // scene. Without a seated scene that sync is a
                // no-op and NO wire entity — above all the
                // player — ever renders in the window (the
                // 2026-11-25 Launch-Sim screenshot). An explicit
                // `--billboards` scene wins; a failed atlas load
                // is logged and the session continues without
                // billboards (the client's posture for its own
                // atlas load).
                if frame_args.billboards.is_none() {
                    if let Some(dir) = frame_args.textures.clone() {
                        match billboard::atlas::SpriteAtlas::load(&dir) {
                            Ok(atlas) => {
                                frame_args.billboards =
                                    Some(BillboardScene::empty_with_atlas(atlas));
                            }
                            Err(e) => {
                                eprintln!(
                                    "voxel-engine: live billboard atlas at {} failed to load ({e}); entity billboards off",
                                    dir.display()
                                );
                            }
                        }
                    }
                }
                (
                    Some(link.share),
                    Some(link.ui_share),
                    Some(link.ui_mode_share),
                    Some(link.menu_share),
                    Some(link.hud_share),
                    Some(link.transient_share),
                    Some(link.clock_start),
                    Some(link.input),
                    Some(link.video_requests),
                    Some(link.ui_style_requests),
                )
            }
            None => (None, None, None, None, None, None, None, None, None, None),
        };
        // Stub UI: a fixed 640x360 synthetic frame in an in-memory
        // store (the compositor stretches it to the window).
        let (ui_store, router) = if cfg.ui_stub {
            match engine::frame::stub_ui_store(640, 360, false) {
                Ok((store, note)) => match engine::frame::prepare_ui(&store, &note) {
                    Ok(prepared) => {
                        let router =
                            ui_share::input::InputRouter::new(prepared.mode, prepared.terrain_rect);
                        frame_args.ui = Some(prepared);
                        (Some(store), Some(router))
                    }
                    Err(e) => {
                        eprintln!("voxel-engine: stub UI prepare failed: {e}");
                        (None, None)
                    }
                },
                Err(e) => {
                    eprintln!("voxel-engine: stub UI store failed: {e}");
                    (None, None)
                }
            }
        } else {
            (None, None)
        };
        // Live session: keep producing frames between RPC updates
        // (Joey, 2026-11-30) — the frame template runs on wall-clock
        // time (fx, billboard animation, sky cross-fade), so a
        // publish-gated pacer freezes all of it between turns. The
        // loop in `about_to_wait` + the surface's Fifo present
        // mode pace the continuous rate at the display's refresh
        // rate (no fixed cap). Non-live fixtures keep
        // render-on-change.
        let mut pacer = FramePacer::new();
        if live_share.is_some() {
            pacer.set_continuous(true);
        }
        // WASD chord window from the persisted settings
        // (Phase 3b), read before `cfg.video_launch`
        // moves into the App below.
        let wasd_chord_window_ms = cfg.video_launch.settings.wasd_chord_window_ms;
        // F1 E3 shell seated? (menu share seeded in main()).
        let shell_seated = live_menu_share
            .as_ref()
            .is_some_and(|share| share.lock().expect("menu share lock").is_some());
        Self {
            gpu: None,
            hdr_mode: cfg.hdr_mode,
            paper_white_nits: cfg.paper_white_nits,
            hdr_requery_pending: std::cell::Cell::new(false),
            frame_args,
            camera,
            cutaway: CutawayState::default(),
            overlay: DebugOverlay::new(),
            fps_counter: FpsCounter::new(),
            pacer,
            rt_cache: None,
            wall_lod_prev: Default::default(),
            rt_dispatch_cap: treebuild::render::SOFTWARE_DISPATCH_CAP,
            ui_store,
            router,
            input_sink: Vec::new(),
            live_share,
            live_ui_share,
            live_ui_mode_share,
            live_menu_share,
            live_blitz: None,
            live_blitz_failed: None,
            live_hud_share,
            live_hud: None,
            live_hud_failed: None,
            hud_layout: engine::blitz_menu::HudLayout::default_for((1280, 720)),
            hud_layout_customized: false,
            hud_drag: None,
            right_press_consumed: false,
            live_transient_share,
            live_clock_start,
            frame_scratch: engine::frame::FrameScratch::new(),
            live_ui_seq: 0,
            // F1 E3: a seated shell owns input from launch
            // (clicks inert, keys forward to the peer menu once
            // it publishes); the first UiFrame mode takes over.
            live_mode: if shell_seated {
                proto::UiMode::UiInput
            } else {
                proto::UiMode::MapInput
            },
            live_modifiers: Modifiers::default(),
            live_input,
            pick_request_id: 0,
            cursor: (0.0, 0.0),
            drag_from: None,
            pan_from: None,
            last_follow_tile: None,
            pan_offset: Vec3::ZERO,
            video: cfg.video_launch,
            live_video_requests,
            live_ui_style_requests,
            video_drag_echo_since: None,
            video_pending: None,
            video_confirm_echo_second: None,
            fp_live: engine::fp_live::FpLive::new(),
            fp_focused: true,
            pointer_locked: false,
            wasd: engine::wasd::ChordMachine::new(wasd_chord_window_ms),
            wasd_reply_gate: engine::wasd::MoveReplyGate::new(),
            started: Instant::now(),
        }
    }

    /// Scene inputs (cutaway, textures, lighting) are read by
    /// `render_frame` from `frame_args` + `cutaway` at draw time,
    /// so a "remesh" is just a dirty mark now.
    fn remesh(&mut self) {
        self.pacer.mark_world_dirty();
    }

    /// Is first person seated right now (plan Phase 3)?
    /// The env override wins over the persisted First
    /// person row setting, both ways (the wall-panels
    /// shape); the row still shows the setting.
    fn fp_on(&self) -> bool {
        engine::video::first_person_effective(self.video.settings.first_person)
    }

    /// The control scheme key routing actually uses
    /// (plan Phase 3b): the env override wins over the
    /// persisted Control scheme row setting, both ways
    /// (the first-person shape); the row still shows
    /// the setting.
    fn control_scheme(&self) -> engine::wasd::ControlScheme {
        engine::video::control_scheme_effective(self.video.settings.control_scheme)
    }

    /// The heading WASD movement is relative to right
    /// now (plan Phase 3b): the FP heading in first
    /// person, else the orbit camera's heading
    /// (`wasd::orbit_heading_deg`: orbit yaw + 180, the
    /// sign-checked conversion — yaw 90 eyes east,
    /// looks west, W steps west). Read at send time by
    /// every chord path, so turning mid-hold steers
    /// the next step.
    fn wasd_heading_deg(&self) -> f32 {
        if self.fp_on() {
            self.fp_live.heading_deg
        } else {
            engine::wasd::orbit_heading_deg(self.camera.yaw_deg)
        }
    }

    /// Forward one key code to the sim as a press (the
    /// WASD chord machine's output shape: absolute
    /// numpad direction codes, modifiers zero — the
    /// press that armed the chord was unshifted and
    /// unmodified by routing construction).
    fn send_live_key_code(&self, code: i32) {
        let Some(tx) = &self.live_input else {
            return;
        };
        let mut input = proto::InputT::default();
        input.kind = proto::InputKind::Key;
        input.key_code = code;
        input.pressed = true;
        input.modifiers = 0;
        if tx.send(engine::client::LiveInput::Input(input)).is_err()
            && key_debug_enabled()
        {
            eprintln!("key-debug: forward of {code} failed: channel closed");
        }
    }

    /// Forward every code a chord-machine call emitted,
    /// arming the reply gate against the stamp current
    /// at send time (fp-review fix 2): the repeat this
    /// move may release waits for the player tile or
    /// the turn to change from THIS baseline. Arming
    /// happens before forwarding, so a fast answer
    /// cannot land ahead of its baseline.
    fn send_wasd_codes(&mut self, codes: Vec<i32>) {
        if !codes.is_empty() {
            self.wasd_reply_gate.arm(self.wasd_move_stamp());
        }
        for code in codes {
            if key_debug_enabled() {
                eprintln!("key-debug: wasd chord -> forward {code}");
            }
            self.send_live_key_code(code);
        }
    }

    /// The last published move-answer facts (player
    /// tile + turn from the shared wire scene), or the
    /// empty stamp before the first publish.
    fn wasd_move_stamp(&self) -> engine::wasd::MoveStamp {
        match &self.live_share {
            Some(share) => share
                .lock()
                .expect("wire share lock")
                .as_ref()
                .map(|w| w.move_stamp())
                .unwrap_or_default(),
            None => engine::wasd::MoveStamp::default(),
        }
    }

    /// Drop held WASD state and its reply gate together
    /// (focus loss / menu open / scheme switch): a
    /// publish after the clear must not release a
    /// repeat for a hold episode that is over.
    fn clear_wasd(&mut self) {
        self.wasd.clear();
        self.wasd_reply_gate.clear();
    }

    /// Release a held WASD repeat when the previous
    /// move has taken effect (fp-review fix 2): the
    /// published player tile or turn changed since the
    /// move was sent. UI frames, light-only deltas and
    /// other publishes carrying the same stamp answer
    /// nothing; a blocked move releases only through
    /// the chord machine's reply timeout (`tick_wasd`).
    /// Called from `about_to_wait` and before key
    /// routing, so a reply that landed since the last
    /// frame is consumed before the next key is read.
    fn wasd_poll_reply(&mut self) {
        if !self.wasd_reply_gate.is_armed() {
            return;
        }
        if self.wasd_reply_gate.observe(self.wasd_move_stamp()) {
            let codes = self.wasd.reply(self.video_now_ms(), self.wasd_heading_deg());
            self.send_wasd_codes(codes);
        }
    }

    /// Tick the WASD chord machine (chord-window expiry
    /// sends the pending step; reply-timeout expiry
    /// releases a held repeat). Runs every
    /// `about_to_wait` while a live session polls —
    /// the live loop's Poll control flow makes that
    /// per-frame, well inside the 60 ms window.
    fn tick_wasd(&mut self) {
        if self.wasd.is_active() {
            let codes = self.wasd.tick(self.video_now_ms(), self.wasd_heading_deg());
            self.send_wasd_codes(codes);
        }
    }

    /// Apply the pointer-lock desired state to the
    /// window (plan Phase 3 item 2): locked+hidden only
    /// while FP is on, the sim is in MapInput, the window
    /// is focused, and no HUD drag is in flight; released
    /// for menus (UiInput — LookAround/Targeting
    /// included), HUD editing, focus loss and toggle-off.
    /// No live session = no lock (the fixture app has no
    /// player to stand behind). The fork signals mode on
    /// change even with grid publish off (fp-review
    /// fix 1, mode-only UiFrames), so a real-game menu
    /// releases the pointer like a sim menu does.
    fn sync_pointer_lock(&mut self) {
        let desired = engine::fp_live::pointer_lock_desired(
            self.fp_on(),
            self.live_input.is_some() && self.live_mode == proto::UiMode::MapInput,
            self.fp_focused,
            self.hud_drag.is_some(),
        );
        if desired == self.pointer_locked {
            return;
        }
        let Some(gpu) = &self.gpu else {
            // No window yet: nothing applied; `resumed` /
            // the next sync retries once one exists.
            return;
        };
        if desired {
            // Locked is the raw-motion grab mouse-look
            // wants; Confined is the fallback where the
            // platform refuses Locked. If both refuse, stay
            // unlocked (mouse-look simply does not engage)
            // rather than hiding a free cursor.
            let grabbed = gpu
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| gpu.window.set_cursor_grab(CursorGrabMode::Confined));
            match grabbed {
                Ok(()) => {
                    gpu.window.set_cursor_visible(false);
                    self.pointer_locked = true;
                }
                Err(e) => {
                    eprintln!("voxel-engine: pointer lock refused: {e}");
                }
            }
        } else {
            let _ = gpu.window.set_cursor_grab(CursorGrabMode::None);
            gpu.window.set_cursor_visible(true);
            self.pointer_locked = false;
            // A released pointer must not leave a stale
            // orbit/pan drag armed behind it.
            self.drag_from = None;
            self.pan_from = None;
        }
    }

    /// Flip the First person setting (F6, plan Phase 3):
    /// the same setting the Options row edits — persists
    /// at once, echoes so the row follows, and seats /
    /// unseats the FP camera + pointer lock on the next
    /// frame sync. During a keep/revert confirm the
    /// pending state's `previous` flips too, so the file
    /// write cannot leak the unconfirmed exclusive mode
    /// (the AO-pick-during-pending shape).
    fn toggle_first_person(&mut self) {
        self.video.settings.first_person = !self.video.settings.first_person;
        if let Some(pending) = &mut self.video_pending {
            pending.previous.first_person = self.video.settings.first_person;
        }
        self.persist_video_settings();
        self.send_video_state();
        self.pacer.mark_world_dirty();
        self.sync_pointer_lock();
    }

    /// Persist the confirmed video settings (unless a CLI
    /// override suppresses writes this run). While a
    /// keep/revert confirm is pending (slice 4) the
    /// confirmed settings are the pending state's
    /// `previous` — the applied exclusive mode must never
    /// reach the file before Keep, including via the
    /// persist-on-close path.
    fn persist_video_settings(&self) {
        let settings = match &self.video_pending {
            Some(pending) => pending.previous,
            None => self.video.settings,
        };
        self.video.persist(&settings);
    }

    /// Milliseconds on the app's monotonic clock — the
    /// confirm deadline's timebase. Request handling and
    /// the countdown tick take `now_ms` explicitly so
    /// tests drive them with a fake clock.
    fn video_now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Apply new video settings to the live window (slice
    /// 1) and return what actually happened. Before
    /// `resumed` there is no window yet — the settings are
    /// stored and `resumed` opens with them. Fallbacks (no
    /// monitor, exclusive mode unavailable) correct the
    /// stored mode to what actually happened, so the
    /// settings never claim a mode the window is not in.
    /// Neither persists nor echoes: the caller decides
    /// (slice 4: an exclusive change persists only on
    /// Keep; a revert restores the previous settings
    /// exactly, remembered drag size included — the
    /// pick-path drag clear lives in
    /// `handle_video_request`, not here).
    /// The AO mode rendering actually uses: the env
    /// override above the persisted setting (AO-modes
    /// lane; the row still shows the setting).
    fn effective_ao(&self) -> AoMode {
        engine::video::ao_env_override().unwrap_or(self.video.settings.ao)
    }

    fn apply_video_settings(&mut self, mut settings: VideoSettings) -> VideoSettings {
        if let Some(gpu) = &self.gpu {
            let window = &gpu.window;
            match settings.mode {
                WindowMode::Windowed => {
                    // Leaving fullscreen, in this order (plan
                    // §2.2): drop fullscreen, restore
                    // decorations, then size — sizing first
                    // would fight the fullscreen mode.
                    window.set_fullscreen(None);
                    window.set_decorations(true);
                    let size = settings.effective_windowed_size();
                    let _ = window.request_inner_size(PhysicalSize::new(size.0, size.1));
                }
                WindowMode::Borderless => {
                    match window
                        .current_monitor()
                        .or_else(|| window.primary_monitor())
                    {
                        Some(monitor) => {
                            window.set_decorations(false);
                            window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
                        }
                        None => {
                            eprintln!(
                                "voxel-engine: borderless requested but no monitor found; staying windowed"
                            );
                            settings.mode = WindowMode::Windowed;
                            window.set_fullscreen(None);
                            window.set_decorations(true);
                        }
                    }
                }
                WindowMode::Fullscreen => {
                    let monitor = window
                        .current_monitor()
                        .or_else(|| window.primary_monitor());
                    match exclusive_video_mode(monitor.as_ref(), settings.resolution) {
                        Some(mode) => {
                            window.set_decorations(false);
                            window.set_fullscreen(Some(Fullscreen::Exclusive(mode)));
                        }
                        None => match monitor {
                            Some(monitor) => {
                                eprintln!(
                                    "voxel-engine: no exclusive video mode for {}x{}; falling back to borderless",
                                    settings.resolution.0, settings.resolution.1
                                );
                                settings.mode = WindowMode::Borderless;
                                window.set_decorations(false);
                                window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
                            }
                            None => {
                                eprintln!(
                                    "voxel-engine: fullscreen requested but no monitor found; staying windowed"
                                );
                                settings.mode = WindowMode::Windowed;
                                window.set_fullscreen(None);
                                window.set_decorations(true);
                            }
                        },
                    }
                }
            }
            window.request_redraw();
        }
        self.video.settings = settings;
        // AO applies live: seat it for the next frame
        // (env override above the setting).
        self.frame_args.ao_mode = self.effective_ao();
        self.frame_args.ao_env_override =
            engine::video::ao_env_override().is_some();
        // AA applies live likewise (TAA lane; history
        // resets itself on the toggle in render_frame).
        self.frame_args.aa_mode = self.video.settings.aa;
        self.frame_args.wall_cutaway = engine::video::wall_cutaway_env_override()
            .unwrap_or(self.video.settings.wall_cutaway);
        self.frame_args.live_emitters_enabled =
            engine::video::live_emitters_effective(self.video.settings.live_emitters);
        // Wall panels applies live: seat it for the next
        // scene rebuild (env above the setting). The
        // raster path remeshes per publish and the RT
        // cache key carries the toggle, so no restart or
        // scene reload is needed.
        self.frame_args.wall_panels =
            engine::video::wall_panels_effective(self.video.settings.wall_panels);
        // Show held item applies live: seat it for the
        // next frame (env above the setting).
        self.frame_args.show_held_item =
            engine::video::show_held_item_effective(self.video.settings.show_held_item);
        self.seat_wall_lod();
        self.pacer.mark_world_dirty();
        // First person applies live: an Options pick
        // on/off seats/unseats the camera on the next
        // frame sync and locks/releases the pointer now
        // (released while Options itself is open — the
        // sim is in UiInput there).
        self.sync_pointer_lock();
        // Control scheme applies live (Phase 3b): the
        // chord window follows the settings, and
        // switching away from WASD drops any held chord
        // state so no key can stick under Classic.
        self.wasd
            .set_window_ms(self.video.settings.wasd_chord_window_ms);
        if self.control_scheme() != engine::wasd::ControlScheme::Wasd {
            self.clear_wasd();
        }
        settings
    }

    /// The current monitor's modes + native size, as the
    /// pure video helpers see them. No window yet (or no
    /// monitor): no modes, no native — the echo then
    /// carries just the current size.
    fn monitor_modes(&self) -> (Vec<engine::video::ModeSpec>, Option<(u32, u32)>) {
        let Some(gpu) = &self.gpu else {
            return (Vec::new(), None);
        };
        let Some(monitor) = gpu
            .window
            .current_monitor()
            .or_else(|| gpu.window.primary_monitor())
        else {
            return (Vec::new(), None);
        };
        let modes = monitor
            .video_modes()
            .map(|m| {
                let size = m.size();
                (size.width, size.height, m.refresh_rate_millihertz())
            })
            .collect();
        let native = monitor.size();
        (modes, Some((native.width, native.height)))
    }

    /// Echo the authoritative video state to the game
    /// (slice 2, plan §2.1): on window open, after every
    /// applied pick, (coalesced) after a drag settles, and
    /// (slice 4) as the keep/revert countdown ticks.
    /// Rides the live input channel, so an echo queued
    /// before the handshake lands right after it. No live
    /// session = no echo (the fixture app's rows stay
    /// disabled, as the plan's §2.5 requires).
    fn send_video_state(&mut self) {
        self.send_video_state_at(self.video_now_ms());
    }

    fn send_video_state_at(&mut self, now_ms: u64) {
        let Some(tx) = &self.live_input else {
            return;
        };
        let (modes, native) = self.monitor_modes();
        let remaining = self
            .video_pending
            .as_ref()
            .map(|pending| pending.remaining_ms(now_ms).min(u32::MAX as u64) as u32);
        self.video_confirm_echo_second =
            remaining.map(engine::video::confirm_remaining_seconds);
        let state =
            engine::video::video_state(&self.video.settings, &modes, native, remaining);
        let _ = tx.send(engine::client::LiveInput::VideoState(Box::new(state)));
        self.video_drag_echo_since = None;
    }

    /// Echo the authoritative menu-style state to the
    /// game (F0, plan §2.4): after every applied
    /// Options-row pick. The initial state rides
    /// `ConnectConfig::ui_style` (sent by the session
    /// immediately after HelloAck); this is the
    /// on-change send. Rides the live input channel
    /// like the VideoState echo. No live session = no
    /// echo.
    fn send_ui_style_request(&mut self) {
        let Some(tx) = &self.live_input else {
            return;
        };
        let req = engine::video::ui_style_request(&self.video.settings);
        let _ = tx.send(engine::client::LiveInput::UiStyleRequest(Box::new(req)));
    }

    /// Handle one game -> engine `UiStyleRequest` pick
    /// (F0, plan §2.4): apply to the persisted settings
    /// (a pending keep/revert confirm's `previous`
    /// takes the pick too, the AO/wall-panels shape —
    /// a later Revert must not undo a style change),
    /// persist at once (no keep/revert: a style change
    /// cannot black-screen), and echo the authoritative
    /// state back. Turning ui-publish ON here cannot
    /// add the HelloAck capability mid-session (see
    /// `client::hello_ack`) — it takes effect on the
    /// next session; turning it OFF applies at once.
    fn handle_ui_style_request(&mut self, pick: proto::UiStyleRequestT) {
        self.video.settings =
            engine::video::apply_ui_style_pick(self.video.settings, &pick);
        if let Some(pending) = &mut self.video_pending {
            pending.previous =
                engine::video::apply_ui_style_pick(pending.previous, &pick);
        }
        self.persist_video_settings();
        self.send_ui_style_request();
    }

    /// Drain style/toggle picks forwarded by the
    /// session thread (F0). Called from
    /// `about_to_wait` beside `drain_video_requests`.
    fn drain_ui_style_requests(&mut self) {
        let mut picks = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.live_ui_style_requests {
            loop {
                match rx.try_recv() {
                    Ok(pick) => picks.push(pick),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for pick in picks {
            self.handle_ui_style_request(pick);
        }
        if disconnected {
            self.live_ui_style_requests = None;
        }
    }

    /// Restore the confirmed settings over a pending
    /// exclusive change (slice 4): Revert, timeout, a new
    /// pick superseding the pending one, or the session
    /// going away. The settings file already holds
    /// `previous` (the pending mode was never persisted);
    /// persisting again keeps that true even if a drag or
    /// close path wrote meanwhile. No-op without a
    /// pending confirm.
    fn revert_video_pending(&mut self, now_ms: u64, echo: bool) {
        let Some(pending) = self.video_pending.take() else {
            return;
        };
        self.apply_video_settings(pending.previous);
        self.persist_video_settings();
        if echo {
            self.send_video_state_at(now_ms);
        }
    }

    /// Handle one game→engine video request (slices 2+4)
    /// at `now_ms` on the app clock (fake-clock testable):
    ///
    /// - `Keep`: persist the pending exclusive mode and
    ///   clear the confirm. Without a pending confirm it
    ///   just re-echoes (stale sender).
    /// - `Revert`: restore the previous settings + file
    ///   immediately.
    /// - `Pick`: validate against the real monitor and
    ///   apply (AO included: applies live, persists at
    ///   once, never confirms). A pick while a confirm is pending first
    ///   implicitly reverts the pending mode (the user
    ///   interacting with the rows can see the screen;
    ///   their new pick is the intent) — except a pick of
    ///   the very mode already pending, which only
    ///   re-echoes and does NOT restart the countdown.
    ///   An applied exclusive change (`needs_confirm`)
    ///   starts the 15 s confirm and is NOT persisted;
    ///   anything else persists at once (windowed/
    ///   borderless cannot black-screen, D7).
    /// - An unknown future kind is ignored (re-echo only):
    ///   FlatBuffers enums are open.
    fn handle_video_request(&mut self, pick: proto::VideoSettingsRequestT, now_ms: u64) {
        match pick.kind {
            proto::VideoRequestKind::Keep => {
                if self.video_pending.take().is_some() {
                    self.persist_video_settings();
                }
                self.send_video_state_at(now_ms);
            }
            proto::VideoRequestKind::Revert => {
                if self.video_pending.is_some() {
                    self.revert_video_pending(now_ms, true);
                } else {
                    self.send_video_state_at(now_ms);
                }
            }
            proto::VideoRequestKind::Pick => {
                let (modes, _native) = self.monitor_modes();
                let resolution = pick
                    .resolution
                    .as_ref()
                    .map(|r| (r.width, r.height))
                    .unwrap_or((0, 0));
                let ao = engine::video::ao_from_wire(pick.ao);
                let aa = engine::video::aa_from_wire(pick.aa);
                let live_emitters =
                    engine::video::live_emitters_from_wire(pick.live_emitters);
                let wall_panels =
                    engine::video::wall_panels_from_wire(pick.wall_panels);
                let first_person =
                    engine::video::first_person_from_wire(pick.first_person);
                let show_held_item =
                    engine::video::held_item_from_wire(pick.show_held_item);
                let control_scheme =
                    engine::video::control_scheme_from_wire(pick.control_scheme);
                if self.video_pending.is_some() {
                    // Re-picking the pending mode itself:
                    // no flicker, no countdown restart. An
                    // AO-only change against the pending
                    // mode applies live and persists at
                    // once (AO never confirms — that is
                    // exclusive-fullscreen only): the
                    // pending state's `previous` takes the
                    // new AO too, so a later Revert keeps
                    // it and the file write below (which
                    // persists `previous`) cannot leak the
                    // unconfirmed exclusive mode.
                    let wanted = engine::video::validate_request(
                        self.video.settings,
                        pick.mode.into(),
                        resolution,
                        ao,
                        aa,
                        live_emitters,
                        wall_panels,
                        first_person,
                        show_held_item,
                        control_scheme,
                        &modes,
                    );
                    if wanted.mode == self.video.settings.mode
                        && wanted.resolution == self.video.settings.resolution
                    {
                        // AO, AA and live emitters all
                        // apply live during the pending
                        // confirm (none confirms); the
                        // pending state's `previous` takes
                        // them too, so a later Revert keeps
                        // the picks.
                        if wanted.ao != self.video.settings.ao
                            || wanted.aa != self.video.settings.aa
                            || wanted.live_emitters != self.video.settings.live_emitters
                            || wanted.wall_panels != self.video.settings.wall_panels
                            || wanted.first_person != self.video.settings.first_person
                            || wanted.show_held_item != self.video.settings.show_held_item
                            || wanted.control_scheme != self.video.settings.control_scheme
                        {
                            self.video.settings.ao = wanted.ao;
                            self.video.settings.aa = wanted.aa;
                            self.video.settings.live_emitters = wanted.live_emitters;
                            self.video.settings.wall_panels = wanted.wall_panels;
                            self.video.settings.first_person = wanted.first_person;
                            self.video.settings.show_held_item = wanted.show_held_item;
                            self.video.settings.control_scheme = wanted.control_scheme;
                            if let Some(pending) = &mut self.video_pending {
                                pending.previous.ao = wanted.ao;
                                pending.previous.aa = wanted.aa;
                                pending.previous.live_emitters = wanted.live_emitters;
                                pending.previous.wall_panels = wanted.wall_panels;
                                pending.previous.first_person = wanted.first_person;
                                pending.previous.show_held_item = wanted.show_held_item;
                                pending.previous.control_scheme = wanted.control_scheme;
                            }
                            self.frame_args.ao_mode = self.effective_ao();
                            self.frame_args.ao_env_override =
                                engine::video::ao_env_override().is_some();
                            self.frame_args.aa_mode = self.video.settings.aa;
                            self.frame_args.live_emitters_enabled =
                                engine::video::live_emitters_effective(
                                    self.video.settings.live_emitters,
                                );
                            self.frame_args.wall_cutaway =
                                engine::video::wall_cutaway_env_override()
                                    .unwrap_or(self.video.settings.wall_cutaway);
                            self.frame_args.wall_panels =
                                engine::video::wall_panels_effective(
                                    self.video.settings.wall_panels,
                                );
                            self.frame_args.show_held_item =
                                engine::video::show_held_item_effective(
                                    self.video.settings.show_held_item,
                                );
                            self.seat_wall_lod();
                            self.pacer.mark_world_dirty();
                            self.persist_video_settings();
                        }
                        self.send_video_state_at(now_ms);
                        return;
                    }
                    // Implicit revert, then process the
                    // pick from the confirmed settings.
                    self.revert_video_pending(now_ms, false);
                }
                let previous = self.video.settings;
                let mut settings = engine::video::validate_request(
                    previous,
                    pick.mode.into(),
                    resolution,
                    ao,
                    aa,
                    live_emitters,
                    wall_panels,
                    first_person,
                    show_held_item,
                    control_scheme,
                    &modes,
                );
                // An explicit resolution pick clears the
                // remembered drag size, so it is not
                // overridden by an old drag (slice 1
                // semantics; a revert never does this).
                if settings.resolution != previous.resolution {
                    settings.windowed_size = None;
                }
                let applied = self.apply_video_settings(settings);
                if engine::video::needs_confirm(&previous, &applied) {
                    self.video_pending = Some(PendingConfirm::new(previous, now_ms));
                    // NOT persisted until Keep (D7): the
                    // file still holds `previous`, so a
                    // crash/kill now reopens in the old
                    // mode.
                } else {
                    self.persist_video_settings();
                }
                self.send_video_state_at(now_ms);
            }
            _ => {
                self.send_video_state_at(now_ms);
            }
        }
    }

    /// Tick the keep/revert countdown (slice 4) at
    /// `now_ms`: auto-revert on expiry, else re-echo when
    /// the whole-second count changes so the confirm row
    /// counts down. Runs from `about_to_wait` regardless
    /// of which screen the sim is showing — navigating
    /// away from Options neither pauses nor answers it.
    fn tick_video_confirm(&mut self, now_ms: u64) {
        let Some(pending) = &self.video_pending else {
            return;
        };
        if pending.expired(now_ms) {
            self.revert_video_pending(now_ms, true);
            return;
        }
        let seconds =
            engine::video::confirm_remaining_seconds(pending.remaining_ms(now_ms) as u32);
        if self.video_confirm_echo_second != Some(seconds) {
            self.send_video_state_at(now_ms);
        }
    }

    /// Drain Options requests forwarded by the session
    /// thread (slices 2+4). Called from `about_to_wait` —
    /// the live loop polls there, so a pick applies
    /// within a frame of arriving. A disconnected channel
    /// means the session/sim is gone: a pending exclusive
    /// mode reverts (and was never persisted) rather than
    /// stranding the window in an unconfirmed mode.
    fn drain_video_requests(&mut self) {
        let now_ms = self.video_now_ms();
        let mut picks = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.live_video_requests {
            loop {
                match rx.try_recv() {
                    Ok(pick) => picks.push(pick),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for pick in picks {
            self.handle_video_request(pick, now_ms);
        }
        if disconnected {
            self.live_video_requests = None;
            if self.video_pending.is_some() {
                self.revert_video_pending(now_ms, false);
            }
        }
    }

    /// Seat a newly signalled menu/map mode; true when it
    /// changed. Menu open (Phase 3b) clears held WASD
    /// state — menus get raw keys, and a chord armed on
    /// the map must not fire under a menu or stick past
    /// it. Pointer lock follows on the next
    /// `sync_pointer_lock` (about_to_wait runs it after
    /// every poll).
    fn apply_live_mode(&mut self, mode: proto::UiMode) -> bool {
        if mode == self.live_mode {
            return false;
        }
        if key_debug_enabled() {
            eprintln!("key-debug: sim mode {:?} -> {:?}", self.live_mode, mode);
        }
        self.live_mode = mode;
        if mode == proto::UiMode::UiInput {
            self.clear_wasd();
        }
        true
    }

    /// Poll the session's shared slots WITHOUT seating or
    /// rendering: returns true when a fresher wire scene or
    /// UI frame is waiting, and refreshes `live_mode` from
    /// the latest published UI frame either way.
    ///
    /// This poll is the live window's only wake-up path, and
    /// its absence was the root cause of the second
    /// Launch-Sim input round (2026-11-25, merged build):
    /// the session thread publishes into these slots but has
    /// no channel to the winit event loop, the loop sleeps
    /// under `ControlFlow::Wait`, and the frame pacer only
    /// renders when something marks it dirty — forwarded
    /// keys never did. So the sim advanced (the player
    /// moved, menus opened, Esc closed them sim-side) while
    /// the screen sat on the pre-key frame until some
    /// unrelated OS event forced a redraw: movement looked
    /// dead, menus "barely worked" with large, random
    /// latency, and Esc-in-menu looked broken. The
    /// app-wiring tests could not see it — they call
    /// `sync_frame_args` directly, bypassing the pacer and
    /// the event loop entirely.
    fn poll_live(&mut self) -> bool {
        let mut changed = false;
        // Mode slot first (fp-review fix 1): authoritative
        // once the peer has signalled one — it is fed from
        // every UiFrame ingest, mode-only fork frames
        // included, so it is never staler than a prepared
        // grid and exists when no grid ever seats.
        let signalled_mode = self
            .live_ui_mode_share
            .as_ref()
            .and_then(|share| *share.lock().expect("ui mode share lock"));
        if let Some(mode) = signalled_mode {
            if self.apply_live_mode(mode) {
                changed = true;
            }
        }
        if let Some(share) = &self.live_ui_share {
            let published = {
                let guard = share.lock().expect("ui share lock");
                guard.as_ref().map(|p| (p.seq, p.mode))
            };
            if let Some((seq, mode)) = published {
                // Prepared-grid mode is the fallback only
                // while no mode has been signalled (a peer
                // predating the slot); a stale grid must
                // not overwrite a fresher mode signal.
                if signalled_mode.is_none() && self.apply_live_mode(mode) {
                    changed = true;
                }
                if seq != self.live_ui_seq {
                    changed = true;
                }
            }
        }
        if let Some(share) = &self.live_menu_share {
            let published = share.lock().expect("menu share lock").clone();
            let seated = self.live_blitz.as_ref().map(|b| &b.view);
            if published.as_ref() != seated && published.as_ref() != self.live_blitz_failed.as_ref()
            {
                changed = true;
            }
        }
        if let Some(share) = &self.live_hud_share {
            let published = share.lock().expect("hud share lock").clone();
            let seated = self.live_hud.as_ref().map(|b| &b.view);
            let layout_stale = self
                .live_hud
                .as_ref()
                .is_some_and(|b| b.layout != self.hud_layout);
            if (published.as_ref() != seated || layout_stale)
                && self
                    .live_hud_failed
                    .as_ref()
                    .is_none_or(|(v, l)| Some(v) != published.as_ref() || *l != self.hud_layout)
            {
                changed = true;
            }
        }
        if let Some(share) = &self.live_share {
            let guard = share.lock().expect("wire share lock");
            let fresh = match (&*guard, &self.frame_args.wire) {
                (Some(w), Some(old)) => !Arc::ptr_eq(&old.map, &w.map),
                (Some(_), None) => true,
                _ => false,
            };
            if fresh {
                changed = true;
            }
        }
        changed
    }

    /// Sync the live Blitz menu from the paired `MenuView`
    /// share (slice 1B follow-up): build/rebuild the
    /// document when the published view or the window size
    /// changes, render it on the engine's own device, and
    /// seat its texture in `frame_args.blitz_ui`. A cleared
    /// share (Classic, menu closed, fork peer) drops the
    /// menu and the grid shows again. A build/render failure
    /// is logged once per view and the grid menu remains
    /// the fallback — never a panic, never a retry storm.
    fn sync_blitz_menu(&mut self) {
        let Some(share) = &self.live_menu_share else {
            return;
        };
        let published = share.lock().expect("menu share lock").clone();
        let Some(view) = published else {
            if self.live_blitz.is_some() {
                self.live_blitz = None;
                self.frame_args.blitz_ui = None;
            }
            self.live_blitz_failed = None;
            return;
        };
        if self.live_blitz_failed.as_ref() == Some(&view) {
            return;
        }
        let Some(gpu) = &self.gpu else { return };
        let size = gpu.size;
        let current = self
            .live_blitz
            .as_ref()
            .is_some_and(|b| b.view == view && b.size == size);
        if current {
            return;
        }
        let (instance, adapter, device, queue) = (
            gpu.instance.clone(),
            gpu.adapter.clone(),
            gpu.device.clone(),
            gpu.queue.clone(),
        );
        // Reuse the renderer across view changes at the same
        // size (it owns the texture + vello resources).
        let reusable = self
            .live_blitz
            .take()
            .filter(|b| b.size == size)
            .map(|b| b.renderer);
        let renderer = match reusable {
            Some(r) => Ok(r),
            None => engine::blitz_menu::BlitzMenuRenderer::new(
                &instance, &adapter, &device, &queue, size.0, size.1,
            ),
        };
        let built = renderer.and_then(|mut renderer| {
            // M2b: the seated billboard atlas composites
            // the Equipment doll; absent = slot boxes only.
            let atlas = self
                .frame_args
                .billboards
                .as_ref()
                .map(|b| &b.atlas);
            let mut doc = engine::blitz_menu::build_menu_document_with_atlas(
                &view,
                size.0,
                size.1,
                atlas,
            );
            let hover_id = engine::blitz_menu::element_at_point_in(
                &mut doc,
                &view,
                self.cursor.0 as f32,
                self.cursor.1 as f32,
            );
            renderer.render(&mut doc)?;
            Ok(LiveBlitzMenu {
                view: view.clone(),
                doc,
                renderer,
                size,
                hover_id,
            })
        });
        match built {
            Ok(blitz) => {
                self.frame_args.blitz_ui = Some(engine::frame::BlitzUiFrame {
                    texture: blitz.renderer.texture().clone(),
                    view: blitz.renderer.srgb_view().clone(),
                    size,
                });
                self.live_blitz = Some(blitz);
                self.live_blitz_failed = None;
            }
            Err(e) => {
                eprintln!("voxel-engine: Blitz menu build failed ({e}); grid menu shows");
                self.live_blitz = None;
                self.frame_args.blitz_ui = None;
                self.live_blitz_failed = Some(view);
            }
        }
    }

    /// Sync the live Blitz HUD from the paired `HudView`
    /// share (slice 8), mirroring `sync_blitz_menu`:
    /// build/rebuild when the published view or the window
    /// size changes, render on the engine's own device,
    /// seat its texture in `frame_args.blitz_hud`. A
    /// cleared share (Classic, fork peer) drops the HUD and
    /// the grid sidebar shows again. A build/render failure
    /// is logged once per view and not retried until the
    /// view changes.
    fn sync_blitz_hud(&mut self) {
        let Some(share) = &self.live_hud_share else {
            return;
        };
        let published = share.lock().expect("hud share lock").clone();
        let Some(view) = published else {
            if self.live_hud.is_some() {
                self.live_hud = None;
                self.frame_args.blitz_hud = None;
            }
            self.live_hud_failed = None;
            return;
        };
        let Some(gpu) = &self.gpu else { return };
        let size = gpu.size;
        if !self.hud_layout_customized {
            self.hud_layout = engine::blitz_menu::HudLayout::default_for(size);
        } else {
            self.hud_layout.clamp(size);
        }
        if self
            .live_hud_failed
            .as_ref()
            .is_some_and(|(v, l)| *v == view && *l == self.hud_layout)
        {
            return;
        }
        let layout = self.hud_layout.clone();
        let current = self
            .live_hud
            .as_ref()
            .is_some_and(|b| b.view == view && b.size == size && b.layout == layout);
        if current {
            return;
        }
        let (instance, adapter, device, queue) = (
            gpu.instance.clone(),
            gpu.adapter.clone(),
            gpu.device.clone(),
            gpu.queue.clone(),
        );
        let reusable = self
            .live_hud
            .take()
            .filter(|b| b.size == size)
            .map(|b| b.renderer);
        let renderer = match reusable {
            Some(r) => Ok(r),
            None => engine::blitz_menu::BlitzMenuRenderer::new(
                &instance, &adapter, &device, &queue, size.0, size.1,
            ),
        };
        let built = renderer.and_then(|mut renderer| {
            let mut doc =
                engine::blitz_menu::build_hud_document_with_layout(&view, &layout, size.0, size.1);
            renderer.render(&mut doc)?;
            Ok(LiveBlitzHud {
                view: view.clone(),
                renderer,
                size,
                layout: layout.clone(),
            })
        });
        match built {
            Ok(hud) => {
                self.frame_args.blitz_hud = Some(engine::frame::BlitzUiFrame {
                    texture: hud.renderer.texture().clone(),
                    view: hud.renderer.srgb_view().clone(),
                    size,
                });
                self.live_hud = Some(hud);
                self.live_hud_failed = None;
            }
            Err(e) => {
                eprintln!("voxel-engine: Blitz HUD build failed ({e}); grid sidebar shows");
                self.live_hud = None;
                self.frame_args.blitz_hud = None;
                self.live_hud_failed = Some((view, layout));
            }
        }
    }

    /// Hover for the live Blitz menu: a cursor move updates
    /// `:hover` in the document and re-renders only when
    /// the hovered element (any payload tab/row/button,
    /// slice 8) actually changes.
    fn blitz_hover(&mut self) {
        let Some(blitz) = &mut self.live_blitz else {
            return;
        };
        let id = engine::blitz_menu::element_at_point_in(
            &mut blitz.doc,
            &blitz.view,
            self.cursor.0 as f32,
            self.cursor.1 as f32,
        );
        if id == blitz.hover_id {
            return;
        }
        blitz.hover_id = id;
        if let Err(e) = blitz.renderer.render(&mut blitz.doc) {
            eprintln!("voxel-engine: Blitz menu hover render failed ({e})");
            return;
        }
        self.frame_args.blitz_ui = Some(engine::frame::BlitzUiFrame {
            texture: blitz.renderer.texture().clone(),
            view: blitz.renderer.srgb_view().clone(),
            size: blitz.size,
        });
        self.pacer.mark_world_dirty();
    }

    /// Sync the live camera/cutaway/size/time into the frame
    /// template before a redraw.
    fn sync_frame_args(&mut self) {
        self.sync_blitz_menu();
        self.sync_blitz_hud();
        // Fallback coherence: if the Blitz menu build failed
        // for the current view, the grid menu is the fallback
        // — unseat the HUD texture so the grid (menu +
        // sidebar) actually shows instead of being suppressed
        // under a HUD with no menu. Reseats when the menu
        // builds or closes.
        if self.live_blitz_failed.is_some() {
            self.frame_args.blitz_hud = None;
        } else if self.frame_args.blitz_hud.is_none() {
            if let Some(hud) = &self.live_hud {
                self.frame_args.blitz_hud = Some(engine::frame::BlitzUiFrame {
                    texture: hud.renderer.texture().clone(),
                    view: hud.renderer.srgb_view().clone(),
                    size: hud.size,
                });
            }
        }
        // F1 E3: live session with no wire world yet renders
        // menu/grid over void, never the stub-house fixture.
        self.frame_args.pre_world_void =
            self.live_share.is_some() && self.frame_args.wire.is_none();
        // Live UI: seat the session's latest published UI
        // frame (menus included) whenever a newer one lands.
        // UI frames arrive on their own cadence (per sim
        // action), independent of wire-scene publishes.
        if let Some(share) = &self.live_ui_share {
            let published = share.lock().expect("ui share lock").clone();
            if let Some(prepared) = published {
                if prepared.seq != self.live_ui_seq {
                    self.live_ui_seq = prepared.seq;
                    // Mode: the signalled-mode slot is
                    // authoritative (fp-review fix 1); the
                    // prepared grid's mode seats only while
                    // no mode has been signalled, so a stale
                    // grid cannot resurrect UiInput after a
                    // mode-only MapInput (or vice versa).
                    let signalled = self
                        .live_ui_mode_share
                        .as_ref()
                        .and_then(|share| *share.lock().expect("ui mode share lock"));
                    match signalled {
                        Some(mode) => {
                            self.apply_live_mode(mode);
                        }
                        None => {
                            self.apply_live_mode(prepared.mode);
                        }
                    }
                    // Look cursor (2026-11-30): seat the
                    // marker tile from the same prepared
                    // frame — Some while the sim is in
                    // LookAround, None on the Esc/Gameplay
                    // frame, which clears the marker.
                    self.frame_args.look_cursor = prepared.look_cursor;
                    self.frame_args.ui = Some(prepared);
                }
            }
        }
        // Live session: seat the session's latest published
        // wire world (replaced by the session thread after
        // every applied flush; an unchanged scene is the same
        // Arc, so this is a pointer swap per frame).
        if let Some(share) = &self.live_share {
            if let Some(w) = share.lock().expect("wire share lock").clone() {
                // Lane H: on a fresh publish, seat the wire
                // world's GI companions with it — the lighting
                // scene wholesale (it is data: the game's
                // current lit/outside grids), and the
                // environment sample into the running sky
                // scene (seat fresh if none; `push` only on a
                // newer sample — the §2.3 cadence joint — so
                // the clock cross-fades instead of restarting
                // on every flush). Transients arrive from
                // their own share below (slice 4); vehicles
                // ride inside the wire scene (Lane V).
                let fresh = match &self.frame_args.wire {
                    Some(old) => !Arc::ptr_eq(&old.map, &w.map),
                    None => true,
                };
                if fresh {
                    self.frame_args.wire = Some(w.clone());
                    // Follow the player + track their level:
                    // the camera recentres on the player
                    // entity and the cutaway's player z follows
                    // them, so movement is visible the moment
                    // it happens (the pre-fix camera sat on the
                    // house centre forever and the cutaway
                    // stayed at its default level, which —
                    // with the player invisible — made even
                    // working movement look dead).
                    // Mouse-camera lane: recentre ONLY when the
                    // player's tile changed — a fresh publish
                    // with the player standing still must not
                    // undo a middle-drag pan.
                    //
                    // Joey 2026-12-07 correction: the target
                    // is the player PLUS the pan offset — the
                    // camera follows the player, but the pan
                    // does not change. A move shifts the
                    // target by exactly the player's world
                    // delta and the offset is untouched. The
                    // first publish takes the same path, so a
                    // pan made before the first Snapshot
                    // survives it too.
                    if let Some(player) = w
                        .entities
                        .iter()
                        .find(|e| e.sprite_id == "player_male" || e.sprite_id == "player_female")
                    {
                        let p = player.pos;
                        // First-person live seating (plan
                        // Phase 3): every fresh publish
                        // confirms the player tile + its
                        // billboard anchor (feet +
                        // base_lift + entity lift — the
                        // Phase 0 eye anchor). A one-tile
                        // confirmed move glides, a larger
                        // jump snaps, a blocked move (same
                        // tile) does not move the camera.
                        // Tracked even in orbit so toggling
                        // FP on mid-session seats at once.
                        let anchor = billboard::instance::tile_feet(p)
                            + Vec3::Y * (w.billboard_base_lift() + player.lift);
                        self.fp_live.confirm_tile(p, anchor, self.video_now_ms());
                        if self.last_follow_tile != Some(p) {
                            self.last_follow_tile = Some(p);
                            let player_world =
                                Vec3::new(p[0] as f32 + 0.5, 1.0, -(p[1] as f32 + 0.5));
                            self.camera.follow(player_world + self.pan_offset);
                            self.cutaway.player_z = p[2];
                        }
                    }
                    // Entity billboards: the seated billboard
                    // scene's ATLAS comes from `--billboards`
                    // (fixture / sample / a tileset dir), but its
                    // ENTITIES are the wire world's — the player
                    // character first, then creatures — never the
                    // flag's hard-coded crowd. The player thus
                    // renders as a sprite on a billboard through
                    // the same pass as every enemy.
                    if let Some(scene) = &mut self.frame_args.billboards {
                        scene.entities = w.entities.clone();
                        // Ground-item piles (Phase 4): the
                        // wire world's visible piles, reseated
                        // with the entities per publish.
                        scene.items = w.items.clone();
                        scene.base_lift = w.billboard_base_lift();
                    }
                    if let Some(lit) = &w.lighting {
                        self.frame_args.lighting = Some(lit.clone());
                    }
                    // Live emitters (Addendum 11): the wire
                    // scene's declared set, reseated wholesale
                    // per publish; toggle applied per frame
                    // below (settings/env can flip live).
                    self.frame_args.live_emitters = w.emitters.clone();
                    // Black-unseen (D7, always on live): seat
                    // the Auto policy from the ACTUAL player
                    // tile + outside verdict on every publish
                    // — never the camera target, which pans.
                    self.frame_args.background = w.background_policy();
                    // Slice-5 perf: invalidate the seated
                    // classification grid; it re-derives once
                    // below after cutaway seating, not per
                    // frame.
                    self.frame_args.background_grid = None;
                    if let Some(env) = &w.environment {
                        match &mut self.frame_args.sky {
                            Some(sky) => {
                                if sky.game_env.turn != env.turn
                                    || sky.game_env.time_of_day_sec != env.time_of_day_sec
                                {
                                    sky.push(env.clone());
                                }
                            }
                            None => {
                                self.frame_args.sky =
                                    Some(engine::frame::SkyScene::new(env.clone()));
                            }
                        }
                    }
                }
            }
        }
        // Live transients (slice 4): seat the session's latest
        // published transient snapshot every frame, re-stamped
        // to the frame clock on the shared session epoch — the
        // snapshot is per-flush, but a scratch plays out across
        // frames, so the frame loop (not the session) advances
        // it. An all-expired snapshot seats None (no pass runs).
        if let (Some(share), Some(clock)) = (&self.live_transient_share, self.live_clock_start) {
            if let Some(snap) = share.lock().expect("transient share lock").clone() {
                let now = clock.elapsed().as_millis() as u64;
                let seated = snap.at(now);
                self.frame_args.transients = if seated.emitters.is_empty() {
                    None
                } else {
                    Some(seated)
                };
            }
        }
        self.frame_args.ao_mode = self.effective_ao();
        self.frame_args.ao_env_override =
            engine::video::ao_env_override().is_some();
        self.frame_args.aa_mode = self.video.settings.aa;
        self.frame_args.wall_cutaway = engine::video::wall_cutaway_env_override()
            .unwrap_or(self.video.settings.wall_cutaway);
        self.frame_args.live_emitters_enabled =
            engine::video::live_emitters_effective(self.video.settings.live_emitters);
        self.frame_args.wall_panels =
            engine::video::wall_panels_effective(self.video.settings.wall_panels);
        self.frame_args.show_held_item =
            engine::video::show_held_item_effective(self.video.settings.show_held_item);
        self.seat_wall_lod();
        // First-person live seating (plan Phase 3): while
        // the setting (or env) is on and a live wire world
        // + confirmed player tile exist, the frame renders
        // from the FP camera at the (possibly gliding)
        // anchor, with the actual player tile as the scene
        // policy tile (Phase 1's live seating). Otherwise
        // orbit exactly as before — `fp: None` is the
        // pre-Phase-3 frame.
        if self.fp_on() && self.frame_args.wire.is_some() {
            self.frame_args.fp = self.fp_live.camera_at(self.video_now_ms());
            self.frame_args.fp_player_tile = self.fp_live.tile;
        } else {
            self.frame_args.fp = None;
            self.frame_args.fp_player_tile = None;
        }
        let a = &mut self.frame_args;
        a.camera_target = (self.camera.target.x, -self.camera.target.z);
        a.yaw_deg = self.camera.yaw_deg;
        if a.fp.is_some() {
            // Target-derived companions follow the FP tile
            // (the capture seating's shape), and the wall
            // eye quadrant follows heading, not orbit yaw.
            if let Some(tile) = a.fp_player_tile {
                a.camera_target = (tile[0] as f32 + 0.5, tile[1] as f32 + 0.5);
            }
            a.wall_eye_dir =
                engine::cutaway::eye_dir_for_yaw(self.fp_live.heading_deg + 180.0);
        }
        // Wall cutaway eye quadrant with hysteresis: flips
        // (and the scene rebuild + TAA reset they key) happen
        // once per cardinal crossing, not per orbit frame.
        // FP seated its heading quadrant above (the FP
        // cache key normalises wall fields away, Phase 1).
        if a.fp.is_none() {
            a.wall_eye_dir =
                engine::cutaway::eye_dir_hysteresis(self.camera.yaw_deg, a.wall_eye_dir);
        }
        a.pitch_deg = self.camera.pitch_deg;
        a.distance = self.camera.distance;
        a.cutaway_z = self
            .cutaway
            .visible_levels()
            .last()
            .copied()
            .unwrap_or(a.cutaway_z);
        if let Some(gpu) = &self.gpu {
            a.size = gpu.size;
        }
        // Phase 10 (10.6, §4): reseat the sky's cave factor
        // from the camera target tile — x/y from the camera,
        // z from the cutaway's player level, exposure from the
        // lighting scene's wire-derived set. Black-unseen
        // (2026-12-24) supersedes the cave gradient on the
        // live path: a sheltered player gets a black
        // background, an outside player the real sky — the
        // camera-target cave mix would darken sky the player
        // can legitimately see when panned indoors. Live
        // wire present => cave factor 0; fixtures keep it.
        if a.wire.is_some() {
            if let Some(sky) = &mut a.sky {
                sky.cave_factor = 0.0;
            }
        } else if let (Some(sky), Some(lit)) = (&mut a.sky, &a.lighting) {
            if let Some(exposure) = &lit.sky_exposure {
                let target = [
                    a.camera_target.0.floor() as i32,
                    a.camera_target.1.floor() as i32,
                    self.cutaway.player_z,
                ];
                sky.cave_factor = engine::frame::SkyScene::cave_factor_for(exposure, target);
            }
        }
        if a.wire.is_some() && a.background_grid.is_none() {
            engine::frame::seat_background_grid(a);
        }
        let t = self.started.elapsed().as_secs_f32();
        a.fx_time = t;
        if let Some(scene) = &mut a.billboards {
            scene.time_s = t;
        }
    }

    /// Render one world frame through the app's RT scene cache
    /// — the exact call `render` presents. Extracted so the
    /// rt_cache_gate's app-wiring test can drive the windowed
    /// path headlessly: if this ever falls back to the uncached
    /// `render_frame`, the live demo is back to rebuilding the
    /// scene every frame (the 2026-11-24 0 fps bug) while the
    /// frame-level gates stay green.
    /// Seat `frame_args.wall_lod` from the current
    /// wall-panels value + held hysteresis set. Called
    /// wherever wall_panels reseats (settings sync,
    /// video pick, per-frame sync) so radius/env and
    /// previous set are always the frame's inputs.
    fn seat_wall_lod(&mut self) {
        self.frame_args.wall_lod = engine::scene_prep::wall_lod_seat(
            self.frame_args.wall_panels,
            self.wall_lod_prev.clone(),
        )
        .expect("CDDA_VOXEL_WALL_LINE_LOD");
    }

    fn render_world_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<engine::frame::FrameOutcome, engine::capture::CaptureError> {
        // Keep the cached renderer's dispatch cap at the
        // adapter's verdict (the cache preserves it across
        // rebuilds; the first frame may still build capped,
        // which is safe on every adapter).
        if let Some(cache) = &mut self.rt_cache {
            cache.set_dispatch_cap(self.rt_dispatch_cap);
        }
        let outcome = engine::frame::render_frame_with_rt_cache(
            device,
            queue,
            &self.frame_args,
            &mut self.rt_cache,
            Some(&mut self.frame_scratch),
        )?;
        // LOD hysteresis feedback: the set this frame
        // seated is the next frame's previous set. Only
        // while wall panels are on -- toggling off/on
        // restarts from pure radius, and a fixture frame
        // (no wire walls) must not clear live state.
        if self.frame_args.wall_panels && self.frame_args.wire.is_some() {
            self.wall_lod_prev = outcome.wall_lod_fine_set.clone();
        }
        if let Some(stats) = &outcome.stats.mesh_stats {
            self.overlay.stats = *stats;
            self.overlay.rt_voxels = None;
        } else {
            // RT reports no mesh stats: without this the
            // title keeps the zero defaults and claims an
            // empty world. Report the traced voxel count and
            // the live map's chunk count instead.
            self.overlay.rt_voxels = Some(outcome.quads);
            if let Some(w) = &self.frame_args.wire {
                self.overlay.stats.chunks = w.map.chunks.len();
            }
        }
        Ok(outcome)
    }

    /// HDR phase 3: re-query caps + display info;
    /// rebuild present blit only on format/space change.
    fn requery_surface(&mut self, why: &str) {
        if self.hdr_mode == engine::hdr::HdrMode::Off {
            return;
        }
        let choice = {
            let Some(gpu) = &self.gpu else { return };
            let caps = gpu.surface.get_capabilities(&gpu.adapter);
            let info = gpu.surface.display_hdr_info(&gpu.adapter);
            engine::hdr::choose_surface(
                self.hdr_mode,
                &caps,
                &info,
                self.paper_white_nits,
                cfg!(windows),
            )
        };
        let Some(gpu) = &mut self.gpu else { return };
        let changed = choice.format != gpu.config.format
            || choice.color_space != gpu.config.color_space;
        if changed {
            gpu.config.format = choice.format;
            gpu.config.color_space = choice.color_space;
            gpu.blit = engine::frame::PresentBlit::new(&gpu.device, choice.format);
        }
        gpu.config.width = gpu.size.0.max(1);
        gpu.config.height = gpu.size.1.max(1);
        gpu.surface.configure(&gpu.device, &gpu.config);
        if changed || choice != gpu.hdr_choice {
            eprintln!("[hdr] surface re-query ({why}): {}", choice.reason);
        }
        gpu.hdr_choice = choice.clone();
        self.frame_args.scene_format = choice.scene_format;
        self.frame_args.hdr_headroom = if choice.hdr { choice.headroom } else { 0.0 };
        self.pacer.mark_world_dirty();
    }

    fn render(&mut self) {
        let Some(size) = self.gpu.as_ref().map(|g| g.size) else {
            return;
        };
        if !engine::overlay::renderable(size) {
            return; // minimized: skip, never present to a zero-size surface
        }
        self.sync_frame_args();
        // Render the world BEFORE acquiring the surface frame:
        // `render_world_frame` borrows `self` mutably for the
        // RT cache, so it cannot run under a `&self.gpu` borrow.
        // The world texture is independent of the surface, so
        // the order is free.
        let (device, queue) = {
            let Some(gpu) = &self.gpu else { return };
            (gpu.device.clone(), gpu.queue.clone())
        };
        let world = self.render_world_frame(&device, &queue);
        let Some(gpu) = &self.gpu else { return };
        // Step 4: an Outdated/Lost surface (resize race,
        // minimize/restore) reconfigures with the current
        // config and skips this frame instead of silently
        // never presenting again; Suboptimal presents, then
        // reconfigures for the next frame.
        let (frame, suboptimal) = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => (f, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (f, true),
            wgpu::CurrentSurfaceTexture::Outdated
            | wgpu::CurrentSurfaceTexture::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                self.hdr_requery_pending.set(true);
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded => return,
            wgpu::CurrentSurfaceTexture::Validation => {
                eprintln!("voxel-engine: surface validation error; skipping frame");
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        match world {
            Ok(outcome) => {
                if gpu.hdr_choice.hdr {
                    gpu.blit.draw_scaled(
                        &gpu.device,
                        &gpu.queue,
                        &outcome.texture,
                        &view,
                        gpu.hdr_choice.white_scale,
                    );
                } else {
                    gpu.blit
                        .draw(&gpu.device, &gpu.queue, &outcome.texture, &view);
                }
            }
            Err(e) => eprintln!("voxel-engine: frame failed: {e}"),
        }
        gpu.queue.present(frame);
        if suboptimal {
            gpu.surface.configure(&gpu.device, &gpu.config);
            self.hdr_requery_pending.set(true);
        }
        self.overlay.fps = self.fps_counter.tick(Instant::now());
        let scene_label = if self.live_share.is_some() {
            "live session"
        } else {
            "fake house"
        };
        gpu.window.set_title(&format!(
            "CDDA Voxel — {scene_label} | {} | cutaway z<={}",
            self.overlay.summary(),
            self.cutaway.visible_levels().last().copied().unwrap_or(0)
        ));
        self.pacer.rendered();
    }

    /// Route one left-click press through the Phase 4 input
    /// router (when the stub UI is up): a world-pick candidate runs
    /// the DDA pick against the fake house and the click lands in
    /// the input sink as a protocol `Input` message; a panel click
    /// lands as the router's own `InputT`; a press outside the UI
    /// quad starts a camera drag when the mode allows it. Without
    /// a router every press starts a camera drag.
    fn handle_click_press(&mut self) {
        let Some(gpu) = &self.gpu else { return };
        let window = ui_share::Size2 {
            w: gpu.size.0,
            h: gpu.size.1,
        };
        let Some(router) = self.router.clone() else {
            self.drag_from = Some(self.cursor);
            return;
        };
        // The stub UI canvas is 640x360, stretched over the window
        // (the same mode the compositor draws it with).
        let ui_size = ui_share::Size2 { w: 640, h: 360 };
        let viewport = ui_share::scaling::compute_viewport(
            window,
            ui_size,
            ui_share::ScalingMode::StretchNearest,
        );
        match router.route_window_click(
            self.cursor.0 as f32,
            self.cursor.1 as f32,
            &viewport,
            ui_size,
            0,
            true,
            ui_share::input::Modifiers::default(),
        ) {
            ui_share::input::ClickRoute::WorldPick { ui_x, ui_y } => {
                let occupied = engine::frame::fake_house_occupied();
                let request_id = self.input_sink.len() as u64 + 1;
                let pick = ui_share::picking::pick_from_ui_click(
                    request_id,
                    &router,
                    &engine::frame::pick_camera(&self.camera),
                    ui_x,
                    ui_y,
                    occupied,
                );
                match pick {
                    Some(r) if r.hit => {
                        let pos = r.pos.unwrap_or_default();
                        eprintln!(
                            "voxel-engine: pick #{} hit tile ({}, {}, {}) [stub sink]",
                            request_id, pos.x, pos.y, pos.z
                        );
                    }
                    Some(_) => eprintln!("voxel-engine: pick #{request_id} missed [stub sink]"),
                    None => eprintln!("voxel-engine: pick #{request_id} not a world pick"),
                }
                let mut click = proto::InputT::default();
                click.kind = proto::InputKind::MouseButton;
                click.mouse_x = ui_x;
                click.mouse_y = ui_y;
                click.button = 0;
                click.pressed = true;
                click.focused = true;
                self.input_sink.push(click);
            }
            ui_share::input::ClickRoute::UiClick(input) => {
                eprintln!(
                    "voxel-engine: UI click ({}, {}) [stub sink]",
                    input.mouse_x, input.mouse_y
                );
                self.input_sink.push(input);
            }
            ui_share::input::ClickRoute::Ignored => {
                if router.camera_drag_allowed() {
                    self.drag_from = Some(self.cursor);
                }
            }
        }
    }

    /// Middle-drag pan is a MapInput gesture: in a live
    /// session the sim's mode decides; in the stub fixture
    /// the router's mode does (the stub frame is MapInput);
    /// with neither, the map is showing, so panning is
    /// allowed.
    /// Is the cursor over a seated HUD window (mockup
    /// 03)? Presses/wheel there belong to the window:
    /// no camera drag/pan/zoom, no game input. A modal
    /// Blitz menu above the HUD takes precedence.
    fn cursor_on_hud(&self) -> bool {
        self.live_blitz.is_none() && self.cursor_on_hud_window()
    }

    /// Is the cursor over a seated HUD window, regardless
    /// of a modal menu above it? Right-click routing uses
    /// this (with the menu-panel hit-test for precedence):
    /// a right press on the HUD behind a menu is the
    /// HUD's, consumed — it neither backs the menu out
    /// nor reaches the ground (Joey 2026-12-14).
    fn cursor_on_hud_window(&self) -> bool {
        self.live_hud.is_some()
            && self.gpu.as_ref().is_some_and(|gpu| {
                engine::blitz_menu::hud_press(
                    &self.hud_layout,
                    (self.cursor.0 as f32, self.cursor.1 as f32),
                    gpu.size,
                ) != engine::blitz_menu::HudPress::Outside
            })
    }

    fn pan_allowed(&self) -> bool {
        if self.live_input.is_some() {
            self.live_mode == proto::UiMode::MapInput
        } else {
            self.router
                .as_ref()
                .map_or(true, |r| r.camera_drag_allowed())
        }
    }

    /// Apply one middle-drag pan step: move the camera
    /// target AND accumulate the same world delta in
    /// `pan_offset`, so the two never drift apart and the
    /// follow step can preserve the pan when the player
    /// moves. The single path the winit handler and the
    /// tests both use.
    fn apply_pan(&mut self, right: f32, forward: f32) {
        let delta = self.camera.pan_delta(right, forward);
        self.camera.pan(right, forward);
        self.pan_offset += delta;
    }

    /// Route one right-button press/release in the STUB
    /// fixture (the live twin is `live_right_button_action`):
    /// a MouseButton Input (button 2, balanced press /
    /// release) in UI coordinates through the stub viewport,
    /// into the input sink. A letterboxed click converts to
    /// nothing.
    fn handle_right_button(&mut self, pressed: bool) {
        let Some(gpu) = &self.gpu else { return };
        let window = ui_share::Size2 {
            w: gpu.size.0,
            h: gpu.size.1,
        };
        let ui_size = ui_share::Size2 { w: 640, h: 360 };
        let viewport = ui_share::scaling::compute_viewport(
            window,
            ui_size,
            ui_share::ScalingMode::StretchNearest,
        );
        if let Some((ux, uy)) = ui_share::scaling::window_click_to_ui(
            self.cursor.0 as f32,
            self.cursor.1 as f32,
            &viewport,
            ui_size,
        ) {
            self.input_sink.push(ui_share::input::mouse_button_to_input(
                ux,
                uy,
                2,
                pressed,
                ui_share::input::Modifiers::default(),
            ));
        }
    }

    /// The freshest live UI frame available: the session's
    /// latest publish when one is waiting, else the frame
    /// already seated in the frame args. (Mouse routing must
    /// not wait for a render to seat the frame a menu just
    /// published — the same lesson as `poll_live` for keys.)
    fn live_ui_prepared(&self) -> Option<engine::frame::UiPrepared> {
        if let Some(share) = &self.live_ui_share {
            if let Some(p) = share.lock().expect("ui share lock").clone() {
                return Some(p);
            }
        }
        self.frame_args.ui.clone()
    }

    /// Route one left-click press in a LIVE session
    /// (menu-mouse): the pure [`live_click_action`] decides,
    /// gated on the sim's current UI mode like the keys.
    /// - UiInput + panel click: forward the MouseButton Input
    ///   to the sim (it selects the clicked row). Crucially,
    ///   NO camera drag starts — a menu click must not orbit
    ///   the camera behind the menu.
    /// - UiInput + terrain-rect click (LookAround is the one
    ///   UiInput state whose frame carries a terrain rect):
    ///   run the pick against the LIVE wire scene's occupancy
    ///   and send the PickResult — the sim moves its look
    ///   cursor to the picked tile.
    /// - MapInput: today's behaviour exactly, via the stub
    ///   path (`handle_click_press`: drag orbit / stub pick).
    fn handle_live_click_press(&mut self) {
        let Some(tx) = self.live_input.clone() else {
            return;
        };
        // Fresh mode first: a menu may have opened since the
        // last rendered frame (publishes do not wait for
        // renders — `poll_live`).
        self.poll_live();
        // Blitz menu (slice 1B follow-up, slice 8 click
        // routing): a published MenuView means a Modern menu
        // is open — the click hit-tests the document and
        // forwards ALL inputs it resolves to (action_keys,
        // the Options grid click, or menu-action:<id>). A
        // click hitting no element is the menu's (modal):
        // never a camera drag. Two slice-8b exceptions,
        // matching the in-process forwards: the context
        // dropdown closes on a click elsewhere (Esc's
        // path), and look/targeting clicks off the panel
        // (and off the HUD windows) fall through to the
        // terrain pick below, moving the cursor to the
        // clicked tile as Classic does. If the Blitz build
        // failed, fall through to the grid path (the
        // fallback menu is what's on screen).
        self.sync_blitz_menu();
        self.sync_blitz_hud();
        let on_hud_window = self.cursor_on_hud_window();
        if let Some(blitz) = &mut self.live_blitz {
            if let Some(inputs) = engine::blitz_menu::menu_click_inputs(
                &mut blitz.doc,
                &blitz.view,
                self.cursor.0 as f32,
                self.cursor.1 as f32,
                0,
            ) {
                for input in inputs {
                    let _ = tx.send(engine::client::LiveInput::Input(input));
                }
                return;
            }
            match blitz.view.menu_id.as_deref() {
                Some("context") => {
                    let mut input = proto::InputT::default();
                    input.kind = proto::InputKind::Key;
                    input.key_code = 0x1001; // KEY_ESCAPE
                    input.pressed = true;
                    let _ = tx.send(engine::client::LiveInput::Input(input));
                    return;
                }
                Some("look") | Some("targeting") => {
                    let on_panel = engine::blitz_menu::point_on_menu_panel(
                        &mut blitz.doc,
                        self.cursor.0 as f32,
                        self.cursor.1 as f32,
                    );
                    if on_panel || on_hud_window {
                        return;
                    }
                    // Bare world: fall through to the pick.
                }
                _ => return,
            }
        }
        // HUD windows (mockup 03 movable/resizable): in
        // gameplay (MapInput, no modal menu above), a
        // press on a HUD window is the HUD's — drag,
        // resize, tab, expand, reset, or swallowed
        // inside. It never starts a camera drag and
        // never sends a game input. Outside both windows
        // the gameplay path below proceeds as today.
        if self.live_mode == proto::UiMode::MapInput {
            self.sync_blitz_hud();
            if self.live_hud.is_some() {
                if let Some(gpu) = &self.gpu {
                    let size = gpu.size;
                    let press = engine::blitz_menu::hud_press(
                        &self.hud_layout,
                        (self.cursor.0 as f32, self.cursor.1 as f32),
                        size,
                    );
                    use engine::blitz_menu::HudPress;
                    match press {
                        HudPress::Drag(_) => {
                            self.hud_drag = Some((press, self.cursor, self.hud_layout.clone()));
                            return;
                        }
                        HudPress::Tab(tab) => {
                            self.hud_layout.log_tab = tab;
                            self.hud_layout_customized = true;
                            self.pacer.mark_world_dirty();
                            return;
                        }
                        HudPress::Expand => {
                            self.hud_layout.toggle_expand(size);
                            self.hud_layout_customized = true;
                            self.pacer.mark_world_dirty();
                            return;
                        }
                        HudPress::Reset => {
                            self.hud_layout.reset(size);
                            self.hud_layout_customized = false;
                            self.pacer.mark_world_dirty();
                            return;
                        }
                        HudPress::Inside => return,
                        HudPress::Outside => {}
                    }
                }
            }
        }
        let Some(prepared) = self.live_ui_prepared() else {
            // No UI frame yet: mode is the MapInput default.
            self.handle_click_press();
            return;
        };
        let Some(gpu) = &self.gpu else { return };
        let window = ui_share::Size2 {
            w: gpu.size.0,
            h: gpu.size.1,
        };
        let ui_size = ui_share::Size2 {
            w: prepared.size.0,
            h: prepared.size.1,
        };
        match live_click_action(
            self.live_mode,
            prepared.terrain_rect,
            self.cursor,
            window,
            ui_size,
        ) {
            LiveClickAction::Forward(input) => {
                let _ = tx.send(engine::client::LiveInput::Input(input));
            }
            LiveClickAction::Pick { ui_x, ui_y } => {
                if let Some(pick) = self.live_look_pick(prepared.terrain_rect, ui_x, ui_y) {
                    let _ = tx.send(engine::client::LiveInput::Pick(Box::new(pick)));
                }
            }
            LiveClickAction::DragStart => self.handle_click_press(),
            LiveClickAction::Ignore => {}
        }
    }

    /// The LookAround terrain pick: a ray through the clicked
    /// UI pixel (in terrain-rect space) against the live wire
    /// scene's occupancy. This is deliberately NOT
    /// `ui_share::picking::pick_from_ui_click`: that helper's
    /// separation rule (gate 4.11) makes world picks
    /// MapInput-only by design. The LookAround pick is a
    /// distinct, mode-gated path — UiInput AND a frame that
    /// carries a terrain rect, which only LookAround
    /// publishes — built from the same ray/traversal pieces.
    fn live_look_pick(
        &mut self,
        terrain_rect: Option<ui_share::TerrainRect>,
        ui_x: i32,
        ui_y: i32,
    ) -> Option<proto::PickResultT> {
        let rect = terrain_rect?;
        let scene = self
            .live_share
            .as_ref()?
            .lock()
            .expect("wire share lock")
            .clone()?;
        self.pick_request_id += 1;
        let ray = ui_share::picking::ray_from_pixel(
            &engine::frame::pick_camera(&self.camera),
            (ui_x - rect.x) as f32,
            (ui_y - rect.y) as f32,
            rect.w as f32,
            rect.h as f32,
        );
        let occupied = live_wire_occupied(&scene);
        let mut result = proto::PickResultT::default();
        result.request_id = self.pick_request_id;
        match ui_share::picking::traverse_to_tile(&ray, 300.0, occupied) {
            Some((tile, _)) => {
                result.hit = true;
                result.pos = Some(proto::Vec3iT {
                    x: tile.0,
                    y: tile.1,
                    z: tile.2,
                });
            }
            None => {
                result.hit = false;
                result.pos = Some(proto::Vec3iT::default());
            }
        }
        Some(result)
    }

    /// Game keys that are not camera controls also produce
    /// protocol inputs in the stub sink (Phase 4 key mapping).
    fn handle_game_key(&mut self, key: ui_share::input::EngineKey) {
        let input = ui_share::input::key_to_input(key, ui_share::input::Modifiers::default(), true);
        eprintln!(
            "voxel-engine: key input code {} [stub sink]",
            input.key_code
        );
        self.input_sink.push(input);
    }
}

/// The exclusive-fullscreen video mode for `resolution` on
/// `monitor`: exact size at the highest refresh, else the
/// nearest size (`engine::video::pick_exclusive_mode`, D3).
/// `None` when there is no monitor or it reports no modes.
fn exclusive_video_mode(
    monitor: Option<&MonitorHandle>,
    resolution: (u32, u32),
) -> Option<VideoModeHandle> {
    let modes: Vec<VideoModeHandle> = monitor?.video_modes().collect();
    let specs: Vec<engine::video::ModeSpec> = modes
        .iter()
        .map(|m| {
            let size = m.size();
            (size.width, size.height, m.refresh_rate_millihertz())
        })
        .collect();
    let picked = engine::video::pick_exclusive_mode(&specs, resolution)?;
    modes.into_iter().find(|m| {
        let size = m.size();
        (size.width, size.height, m.refresh_rate_millihertz()) == picked
    })
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        // Video options (slice 1): the first frame is already
        // in the chosen mode — attributes carry size,
        // decorations and fullscreen, no windowed flash.
        // Fallbacks correct the stored mode to what actually
        // opened (the file is rewritten on close/apply, not
        // here).
        let settings = self.video.settings;
        let windowed = settings.effective_windowed_size();
        let mut attributes = Window::default_attributes()
            .with_title("CDDA Voxel")
            .with_inner_size(PhysicalSize::new(windowed.0, windowed.1))
            .with_decorations(settings.mode == WindowMode::Windowed);
        match settings.mode {
            WindowMode::Windowed => {}
            WindowMode::Borderless => match event_loop.primary_monitor() {
                Some(monitor) => {
                    attributes =
                        attributes.with_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
                }
                None => {
                    eprintln!(
                        "voxel-engine: borderless requested but no monitor found; opening windowed"
                    );
                    self.video.settings.mode = WindowMode::Windowed;
                    attributes = attributes.with_decorations(true);
                }
            },
            WindowMode::Fullscreen => {
                let monitor = event_loop.primary_monitor();
                match exclusive_video_mode(monitor.as_ref(), settings.resolution) {
                    Some(mode) => {
                        attributes = attributes.with_fullscreen(Some(Fullscreen::Exclusive(mode)));
                    }
                    None => match monitor {
                        Some(monitor) => {
                            eprintln!(
                                "voxel-engine: no exclusive video mode for {}x{}; falling back to borderless",
                                settings.resolution.0, settings.resolution.1
                            );
                            self.video.settings.mode = WindowMode::Borderless;
                            attributes = attributes
                                .with_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
                        }
                        None => {
                            eprintln!(
                                "voxel-engine: fullscreen requested but no monitor found; opening windowed"
                            );
                            self.video.settings.mode = WindowMode::Windowed;
                            attributes = attributes.with_decorations(true);
                        }
                    },
                }
            }
        }
        let window = Arc::new(event_loop.create_window(attributes).expect("create window"));
        let size = window.inner_size();
        let size = (size.width.max(1), size.height.max(1));
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let surface = instance
            .create_surface(window.clone())
            .expect("create surface");
        // Shared device (Step 2): surface-compatible adapter
        // preferring Vulkan + HW RT features, union limits,
        // plain-device retry on failure (HW RT off, menus and
        // software tracer unaffected).
        let gpu = engine::gpu::create_device(&instance, Some(&surface), "windowed-device")
            .expect("no wgpu adapter available for windowed mode");
        let engine::gpu::GpuDevice {
            adapter,
            device,
            queue,
            hw_context,
            rt_device: _,
        } = gpu;
        self.frame_args.hw_context = hw_context.clone();
        // The RT dispatch cap follows the adapter: uncapped on
        // hardware, capped on software rasterisers (llvmpipe's
        // large-dispatch segfault — see treebuild::render).
        self.rt_dispatch_cap = treebuild::render::dispatch_cap_for_adapter(&adapter.get_info());
        // HDR phase 3 surface choice (logged).
        let caps = surface.get_capabilities(&adapter);
        let info = surface.display_hdr_info(&adapter);
        let choice = engine::hdr::choose_surface(
            self.hdr_mode,
            &caps,
            &info,
            self.paper_white_nits,
            cfg!(windows),
        );
        eprintln!("[hdr] surface: {}", choice.reason);
        let format = choice.format;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.0,
            height: size.1,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: choice.color_space,
        };
        surface.configure(&device, &config);
        let blit = engine::frame::PresentBlit::new(&device, format);
        self.frame_args.scene_format = choice.scene_format;
        self.frame_args.hdr_headroom = if choice.hdr { choice.headroom } else { 0.0 };
        self.gpu = Some(GpuState {
            window,
            surface,
            instance,
            adapter,
            device,
            queue,
            hw_context,
            config,
            blit,
            size,
            hdr_choice: choice,
        });
        self.remesh();
        self.gpu.as_ref().unwrap().window.request_redraw();
        // Video options (slice 2): seed the game's Options
        // holder with the authoritative state now that the
        // window (and its monitor) exists. Queued on the
        // input channel, it lands right after the handshake
        // whenever that completes.
        self.send_video_state();
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        // FP mouse-look (plan Phase 3 item 2): raw motion
        // while the pointer is locked turns heading/pitch
        // and sends NOTHING to the game. Unlocked motion
        // is not ours (cursor events handle the rest).
        if let DeviceEvent::MouseMotion { delta } = event {
            if self.pointer_locked {
                let (heading, pitch) = engine::fp_live::mouse_look(
                    self.fp_live.heading_deg,
                    self.fp_live.pitch_deg,
                    delta.0,
                    delta.1,
                );
                self.fp_live.heading_deg = heading;
                self.fp_live.pitch_deg = pitch;
                self.pacer.mark_camera_dirty();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.hdr_requery_pending.get() {
            self.hdr_requery_pending.set(false);
            self.requery_surface("surface outdated/lost");
        }
        // Live session: poll the session's shared slots and
        // dirty the pacer when the sim published anything —
        // `ControlFlow::Wait` alone would sleep until the next
        // OS event and a publish that lands while the loop
        // sleeps would wait for one (see `poll_live`: the
        // presentation-latency root cause).
        //
        // Pacing (Joey, 2026-11-30: no fixed frame-rate cap):
        // while the window can present, the loop POLLS — every
        // wake requests the next continuous frame and the
        // surface's Fifo present mode throttles presentation
        // to the display's refresh rate (120/144 Hz panels get
        // their full rate; nothing here imposes 60 Hz). Only a
        // window that cannot present (minimized / no GPU yet)
        // falls back to a timed wake, purely so publishes are
        // still polled with bounded latency; it presents
        // nothing, so the interval caps nothing.
        // Video options (slice 2): apply any Options picks
        // the session forwarded, and echo a settled drag
        // size (coalesced 250 ms after the last resize, so
        // a drag does not make the sim republish per pixel).
        self.drain_video_requests();
        self.drain_ui_style_requests();
        // Slice 4: the keep/revert countdown ticks here,
        // engine-side — auto-revert fires even if the sim
        // is on another screen (or wedged), and the row
        // countdown re-echoes each whole second.
        self.tick_video_confirm(self.video_now_ms());
        if self
            .video_drag_echo_since
            .is_some_and(|since| since.elapsed() > std::time::Duration::from_millis(250))
        {
            self.send_video_state();
        }
        if self.poll_live() {
            self.pacer.mark_world_dirty();
        }
        // WASD (Phase 3b): a sim publish releases a held
        // chord's repeat; the tick sends a pending chord
        // step at window expiry / a held repeat at the
        // reply timeout. Both no-op when nothing is held
        // (and always in the Classic scheme).
        self.wasd_poll_reply();
        self.tick_wasd();
        // First-person pointer lock (plan Phase 3): the
        // mode may have flipped with that publish (menu
        // opened/closed) — lock/release to match, and
        // keep frames coming while a glide plays out.
        self.sync_pointer_lock();
        if self.fp_on() && self.fp_live.is_gliding(self.video_now_ms()) {
            self.pacer.mark_camera_dirty();
        }
        let presenting = self.live_share.is_some()
            && self.pacer.should_render()
            && self
                .gpu
                .as_ref()
                .is_some_and(|g| engine::overlay::renderable(g.size));
        if self.pacer.should_render() {
            if let Some(gpu) = &self.gpu {
                gpu.window.request_redraw();
            }
        }
        if self.live_share.is_some() {
            match live_wake_delay(presenting) {
                None => event_loop.set_control_flow(ControlFlow::Poll),
                Some(delay) => {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + delay));
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                // Slice 4: closing during a pending confirm
                // reverts first — the unconfirmed exclusive
                // mode is never persisted (persist also
                // guards this; reverting restores the
                // display mode cleanly on the way out).
                if self.video_pending.is_some() {
                    let now_ms = self.video_now_ms();
                    self.revert_video_pending(now_ms, false);
                }
                // D6: the remembered windowed size (and any
                // mode/resolution change) persists on close —
                // not on every resize event.
                self.persist_video_settings();
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                // D6: remember the dragged windowed size in
                // memory (saved on close). Maximized and
                // fullscreen sizes are not windowed sizes.
                if self.video.settings.mode == WindowMode::Windowed
                    && new_size.width > 0
                    && new_size.height > 0
                    && self
                        .gpu
                        .as_ref()
                        .is_some_and(|gpu| !gpu.window.is_maximized())
                {
                    let dragged = (new_size.width, new_size.height);
                    if self.video.settings.windowed_size != Some(dragged) {
                        self.video.settings.windowed_size = Some(dragged);
                        // Slice 2: the authoritative size
                        // changed; echo it once the drag
                        // settles (about_to_wait coalesces).
                        self.video_drag_echo_since = Some(Instant::now());
                    }
                }
                let Some(gpu) = &mut self.gpu else { return };
                match resize_action(gpu.size, (new_size.width, new_size.height)) {
                    ResizeAction::Ignore => {}
                    ResizeAction::Reconfigure { width, height } => {
                        gpu.config.width = width;
                        gpu.config.height = height;
                        gpu.size = (width, height);
                        gpu.surface.configure(&gpu.device, &gpu.config);
                        self.pacer.mark_world_dirty();
                        self.hdr_requery_pending.set(true);
                    }
                }
            }
            WindowEvent::Moved(_) => self.requery_surface("monitor move"),
            WindowEvent::ScaleFactorChanged { .. } => {
                self.requery_surface("scale factor / monitor change")
            }
            WindowEvent::RedrawRequested => self.render(),
            WindowEvent::Focused(focused) => {
                // FP pointer lock releases on focus loss
                // and re-engages on return (plan Phase 3).
                self.fp_focused = focused;
                if !focused {
                    // Focus lost mid-chord (Phase 3b):
                    // nothing sends, no key sticks — the
                    // releases may never arrive.
                    self.clear_wasd();
                }
                self.sync_pointer_lock();
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.pointer_locked {
                    // FP mouse-look rides raw DeviceEvent
                    // motion; cursor position is meaningless
                    // while grabbed (no orbit/pan/hover).
                    return;
                }
                let prev = self.cursor;
                self.cursor = (position.x, position.y);
                // HUD window drag (mockup 03): the window
                // follows the cursor from the grab-time
                // base layout — no orbit, no pan, no hover,
                // no game input while it lasts.
                if let Some((press, grab, base)) = self.hud_drag.clone() {
                    if let Some(gpu) = &self.gpu {
                        let size = gpu.size;
                        let mut layout = base;
                        layout.drag_to(
                            press,
                            (grab.0 as f32, grab.1 as f32),
                            (self.cursor.0 as f32, self.cursor.1 as f32),
                            size,
                        );
                        self.hud_layout = layout;
                        self.hud_layout_customized = true;
                        self.pacer.mark_world_dirty();
                    }
                } else
                // Middle-drag pan (mouse-camera lane): grab
                // the world and move it with the cursor — NOT
                // an orbit, NOT a pick, NOT forwarded to the
                // sim. The anchor is only a presence flag (the
                // deltas are incremental, like the orbit drag
                // below); a menu opening mid-drag stops the pan
                // via `pan_allowed`.
                if self.pan_from.is_some() {
                    let height = self.gpu.as_ref().map(|g| g.size.1 as f32).unwrap_or(0.0);
                    if self.pan_allowed() {
                        if let Some((right, forward)) =
                            middle_pan_step(&self.camera, prev, self.cursor, height)
                        {
                            self.apply_pan(right, forward);
                            self.pacer.mark_camera_dirty();
                        }
                    }
                } else if let Some(from) = self.drag_from {
                    let dx = (self.cursor.0 - prev.0) as f32;
                    let dy = (self.cursor.1 - prev.1) as f32;
                    let _ = from;
                    if dx != 0.0 || dy != 0.0 {
                        self.camera.orbit(dx * 0.3, -dy * 0.3, 0.0);
                        self.pacer.mark_camera_dirty();
                    }
                } else {
                    // Blitz menu hover (slice 1B follow-up):
                    // :hover follows the cursor in the
                    // document; re-render on row change only.
                    self.blitz_hover();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                use winit::event::MouseButton;
                if self.pointer_locked {
                    // FP MapInput: no cursor, so buttons
                    // send nothing to the game and start no
                    // drag/pan/HUD edit (crosshair picking
                    // is Phase 4). Releases still clear any
                    // stale drag state.
                    if state == ElementState::Released {
                        self.drag_from = None;
                        self.pan_from = None;
                        self.hud_drag = None;
                    }
                    return;
                }
                match button {
                    MouseButton::Left => match state {
                        ElementState::Pressed => {
                            if self.live_input.is_some() {
                                self.handle_live_click_press();
                            } else {
                                self.handle_click_press();
                            }
                        }
                        ElementState::Released => {
                            self.drag_from = None;
                            self.hud_drag = None;
                        }
                    },
                    // Middle: pan anchor in MapInput only — a
                    // menu open (UiInput) ignores the press
                    // entirely: no pan, no forward (upstream
                    // has no middle-button binding at all).
                    // The release always clears, so a stale
                    // anchor can never resume a pan.
                    MouseButton::Middle => match state {
                        ElementState::Pressed => {
                            if self.live_input.is_some() {
                                self.poll_live();
                            }
                            // A middle press on a HUD window
                            // is the window's, not a pan.
                            if !self.cursor_on_hud() && self.pan_allowed() {
                                self.pan_from = Some(self.cursor);
                            }
                        }
                        ElementState::Released => self.pan_from = None,
                    },
                    // Right: forward press AND release as a
                    // MouseButton Input (button 2, balanced
                    // state — the fork distinguishes them) in
                    // BOTH modes — except a press that lands
                    // on a Modern UI surface, which that
                    // surface consumes: it must not reach
                    // the ground behind the menu (Joey
                    // 2026-12-14; no tile pick, no context
                    // dropdown on the tile behind, no
                    // gameplay right-click). Live sessions
                    // send forwarded presses to the sim; the
                    // stub fixture sinks them. Slice 8: a
                    // right-click press on a row of the live
                    // Blitz Inventory menu is the row's
                    // action + Enter (mockup 01:
                    // right-click = actions); a press on
                    // menu panel (empty area included) keeps
                    // the grid path (back out, as Escape —
                    // CDDA MOUSE_RIGHT); a press on a HUD
                    // window not covered by the panel is
                    // the HUD's, menu open or not.
                    // Slice 9: a forwarded press in MapInput
                    // also runs the terrain pick and sends
                    // the PickResult after the button press
                    // — in Modern the sim opens the tile's
                    // contextual dropdown at the click
                    // anchor; in Classic the sim records and
                    // ignores it. Consumed presses return
                    // before the pick, so the dropdown never
                    // opens on the tile behind UI.
                    MouseButton::Right => {
                        let pressed = state == ElementState::Pressed;
                        if let Some(tx) = self.live_input.clone() {
                            // Fresh mode + seated surfaces
                            // FIRST: deciding on stale
                            // live_mode / unseated HUD let a
                            // press on a just-published HUD
                            // fall through to the sim.
                            self.poll_live();
                            self.sync_blitz_menu();
                            self.sync_blitz_hud();
                            if pressed {
                                let inputs = self.live_blitz.as_mut().and_then(|blitz| {
                                    engine::blitz_menu::menu_click_inputs(
                                        &mut blitz.doc,
                                        &blitz.view,
                                        self.cursor.0 as f32,
                                        self.cursor.1 as f32,
                                        2,
                                    )
                                });
                                if let Some(inputs) = inputs {
                                    self.right_press_consumed = true;
                                    for input in inputs {
                                        let _ = tx.send(engine::client::LiveInput::Input(input));
                                    }
                                    return;
                                }
                            }
                            let on_menu_panel = self.live_blitz.as_mut().is_some_and(|blitz| {
                                engine::blitz_menu::point_on_menu_panel(
                                    &mut blitz.doc,
                                    self.cursor.0 as f32,
                                    self.cursor.1 as f32,
                                )
                            });
                            let route = right_click_route(
                                pressed,
                                self.right_press_consumed,
                                self.cursor_on_hud_window(),
                                on_menu_panel,
                            );
                            if pressed {
                                self.right_press_consumed = route == RightClickRoute::Consumed;
                            } else {
                                self.right_press_consumed = false;
                            }
                            if route == RightClickRoute::Consumed {
                                return;
                            }
                            if let (Some(prepared), Some(window)) = (
                                self.live_ui_prepared(),
                                self.gpu.as_ref().map(|g| ui_share::Size2 {
                                    w: g.size.0,
                                    h: g.size.1,
                                }),
                            ) {
                                let ui_size = ui_share::Size2 {
                                    w: prepared.size.0,
                                    h: prepared.size.1,
                                };
                                if let Some(input) = live_right_button_action(
                                    self.live_mode,
                                    pressed,
                                    self.cursor,
                                    window,
                                    ui_size,
                                ) {
                                    let (mx, my) = (input.mouse_x, input.mouse_y);
                                    let _ =
                                        tx.send(engine::client::LiveInput::Input(input));
                                    if pressed && self.live_mode == proto::UiMode::MapInput {
                                        let rect = prepared.terrain_rect.unwrap_or(
                                            ui_share::TerrainRect {
                                                x: 0,
                                                y: 0,
                                                w: prepared.size.0 as i32,
                                                h: prepared.size.1 as i32,
                                            },
                                        );
                                        if let Some(pick) =
                                            self.live_look_pick(Some(rect), mx, my)
                                        {
                                            let _ = tx.send(
                                                engine::client::LiveInput::Pick(Box::new(pick)),
                                            );
                                        }
                                    }
                                }
                            }
                        } else {
                            self.handle_right_button(pressed);
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.pointer_locked {
                    // FP has no zoom; the wheel sends
                    // nothing while mouse-look owns the
                    // pointer (menus release it first).
                    return;
                }
                if self.live_input.is_some()
                    && self.live_mode == proto::UiMode::MapInput
                    && self.cursor_on_hud()
                {
                    return;
                }
                // Menu-mouse + mouse-camera lane: in a live
                // session with a menu open, the wheel scrolls
                // the sim's selection; on the map it zooms the
                // camera (the pure `live_wheel_input` decides
                // + does the sign/coordinate conversion). The
                // UI size comes from the freshest frame when
                // one exists; before the first publish the
                // window itself stands in (MapInput default —
                // zoom only needs the viewport scale for pixel
                // deltas). The stub fixture zooms the same way
                // through its 640x360 viewport.
                if let Some(tx) = self.live_input.clone() {
                    self.poll_live();
                    let window = self.gpu.as_ref().map(|g| ui_share::Size2 {
                        w: g.size.0,
                        h: g.size.1,
                    });
                    if let Some(window) = window {
                        let ui_size = self.live_ui_prepared().map_or(window, |p| ui_share::Size2 {
                            w: p.size.0,
                            h: p.size.1,
                        });
                        match live_wheel_input(self.live_mode, delta, self.cursor, window, ui_size)
                        {
                            Some(LiveWheelAction::Forward(input)) => {
                                let _ = tx.send(engine::client::LiveInput::Input(input));
                            }
                            Some(LiveWheelAction::Zoom(d)) => {
                                self.camera.orbit(0.0, 0.0, d);
                                self.pacer.mark_camera_dirty();
                            }
                            None => {}
                        }
                    }
                } else if let Some(window) = self.gpu.as_ref().map(|g| ui_share::Size2 {
                    w: g.size.0,
                    h: g.size.1,
                }) {
                    let ui_size = ui_share::Size2 { w: 640, h: 360 };
                    if let Some(LiveWheelAction::Zoom(d)) = live_wheel_input(
                        proto::UiMode::MapInput,
                        delta,
                        self.cursor,
                        window,
                        ui_size,
                    ) {
                        self.camera.orbit(0.0, 0.0, d);
                        self.pacer.mark_camera_dirty();
                    }
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.live_modifiers = modifiers;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // Live session key routing: ONE decision
                // function (`live_key_action_ctx`) decides,
                // gated on the sim's current UI mode — in
                // MapInput the game's keys go to the sim
                // and only Q (camera yaw) and PgUp/PgDn
                // (cutaway) stay local; in UiInput (a menu
                // is open) EVERY key is the sim's, Q and
                // PgUp/PgDn included, so `q` backs out of
                // the menu instead of yawing the camera
                // behind it. The character comes from the
                // event's LOGICAL key (`key_char`), not
                // `event.text` alone: winit only
                // guarantees text for character-producing
                // keys and it can be absent where the
                // logical key still names the character.
                // The session ends by closing the window
                // (the app drop closes the channel — the
                // client's input-close rule).
                //
                // Releases (plan Phase 3b): routing was
                // press-only; the WASD chord machine needs
                // releases, and ONLY those route — a
                // WASD-scheme MapInput release of an
                // unshifted w/a/s/d feeds the machine
                // (tap step / staggered-release rules).
                // Every other release, and every release
                // in the Classic scheme, sends exactly
                // what it sent before 3b: nothing.
                if let Some(tx) = &self.live_input {
                    let tx = tx.clone();
                    // Fresh mode first: a menu may have opened
                    // since the last rendered frame (publishes
                    // do not wait for renders — `poll_live`).
                    // A reply that landed with it releases a
                    // held WASD repeat before this key is
                    // read (Phase 3b).
                    self.poll_live();
                    self.wasd_poll_reply();
                    let physical = match event.physical_key {
                        PhysicalKey::Code(c) => Some(c),
                        _ => None,
                    };
                    let ch = key_char(&event.logical_key, event.text.as_deref());
                    let modifiers = self.live_modifiers.state();
                    let ctx = LiveKeyContext {
                        fp_heading: if self.fp_on() {
                            Some(self.fp_live.heading_deg)
                        } else {
                            None
                        },
                        scheme: self.control_scheme(),
                        remaps: self.video.settings.wasd_remaps,
                        orbit_heading_deg: engine::wasd::orbit_heading_deg(
                            self.camera.yaw_deg,
                        ),
                        modified: modifiers.control_key()
                            || modifiers.alt_key()
                            || modifiers.super_key(),
                    };
                    if event.state == ElementState::Released {
                        if let Some(key) =
                            live_key_release_action(self.live_mode, physical, ch, &ctx)
                        {
                            let codes = self.wasd.release(
                                key,
                                self.video_now_ms(),
                                self.wasd_heading_deg(),
                            );
                            if key_debug_enabled() {
                                eprintln!(
                                    "key-debug: wasd release {key:?} -> {codes:?}"
                                );
                            }
                            self.send_wasd_codes(codes);
                        }
                        return;
                    }
                    let action = physical.map_or(LiveKeyAction::Ignore, |c| {
                        live_key_action_ctx(self.live_mode, c, ch, &ctx)
                    });
                    if key_debug_enabled() {
                        eprintln!(
                            "key-debug: physical={physical:?} logical={:?} text={:?} \
                             mode={:?} repeat={} -> {action:?}",
                            event.logical_key, event.text, self.live_mode, event.repeat
                        );
                    }
                    match action {
                        LiveKeyAction::Forward(code) => {
                            // Forward the modifier bitmask
                            // with the key (wire completeness;
                            // no binding reads it).
                            let state = self.live_modifiers.state();
                            let mut input = proto::InputT::default();
                            input.kind = proto::InputKind::Key;
                            input.key_code = code;
                            input.pressed = true;
                            input.modifiers = (state.shift_key() as u32)
                                | ((state.control_key() as u32) << 1)
                                | ((state.alt_key() as u32) << 2)
                                | ((state.super_key() as u32) << 3);
                            if tx.send(engine::client::LiveInput::Input(input)).is_err()
                                && key_debug_enabled()
                            {
                                eprintln!("key-debug: forward of {code} failed: channel closed");
                            }
                        }
                        LiveKeyAction::WasdPress(key) => {
                            // The chord machine decides what
                            // (if anything) sends now: a
                            // diagonal at once, or nothing
                            // until the window / tap release
                            // / reply. OS repeat is passed
                            // through for the machine to
                            // ignore.
                            let codes = self.wasd.press(
                                key,
                                event.repeat,
                                self.video_now_ms(),
                                self.wasd_heading_deg(),
                            );
                            self.send_wasd_codes(codes);
                        }
                        LiveKeyAction::CameraYaw(d) => {
                            apply_camera_yaw(&mut self.camera, d);
                            self.pacer.mark_camera_dirty();
                        }
                        LiveKeyAction::CutawayUp => {
                            self.cutaway.step_up();
                            self.remesh();
                        }
                        LiveKeyAction::CutawayDown => {
                            self.cutaway.step_down();
                            self.remesh();
                        }
                        LiveKeyAction::ToggleFirstPerson => {
                            self.toggle_first_person();
                        }
                        LiveKeyAction::Ignore => {}
                    }
                    return;
                }
                // Fixture app: press-only, exactly as
                // before Phase 3b.
                if event.state != ElementState::Pressed {
                    return;
                }
                let mut camera_moved = true;
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::Escape) => {
                        self.persist_video_settings();
                        event_loop.exit();
                        return;
                    }
                    PhysicalKey::Code(KeyCode::ArrowLeft) => self.camera.orbit(-5.0, 0.0, 0.0),
                    PhysicalKey::Code(KeyCode::ArrowRight) => self.camera.orbit(5.0, 0.0, 0.0),
                    PhysicalKey::Code(KeyCode::ArrowUp) => self.camera.orbit(0.0, 3.0, 0.0),
                    PhysicalKey::Code(KeyCode::ArrowDown) => self.camera.orbit(0.0, -3.0, 0.0),
                    PhysicalKey::Code(KeyCode::KeyQ) => self.camera.orbit(0.0, 0.0, -2.0),
                    PhysicalKey::Code(KeyCode::KeyE) => self.camera.orbit(0.0, 0.0, 2.0),
                    PhysicalKey::Code(KeyCode::KeyW) => {
                        let t = self.camera.target + Vec3::new(0.0, 0.0, 1.0);
                        self.camera.follow(t);
                    }
                    PhysicalKey::Code(KeyCode::KeyS) => {
                        let t = self.camera.target + Vec3::new(0.0, 0.0, -1.0);
                        self.camera.follow(t);
                    }
                    PhysicalKey::Code(KeyCode::KeyA) => {
                        let t = self.camera.target + Vec3::new(-1.0, 0.0, 0.0);
                        self.camera.follow(t);
                    }
                    PhysicalKey::Code(KeyCode::KeyD) => {
                        let t = self.camera.target + Vec3::new(1.0, 0.0, 0.0);
                        self.camera.follow(t);
                    }
                    PhysicalKey::Code(KeyCode::PageUp) => {
                        self.cutaway.step_up();
                        camera_moved = false;
                        self.remesh();
                    }
                    PhysicalKey::Code(KeyCode::PageDown) => {
                        self.cutaway.step_down();
                        camera_moved = false;
                        self.remesh();
                    }
                    PhysicalKey::Code(KeyCode::KeyB) => {
                        self.overlay.show_chunk_borders = !self.overlay.show_chunk_borders;
                        camera_moved = false;
                        self.pacer.mark_world_dirty();
                    }
                    PhysicalKey::Code(KeyCode::KeyZ) => {
                        camera_moved = false;
                        self.handle_game_key(ui_share::input::EngineKey::Char('z'));
                    }
                    PhysicalKey::Code(KeyCode::Enter) => {
                        camera_moved = false;
                        self.handle_game_key(ui_share::input::EngineKey::Enter);
                    }
                    PhysicalKey::Code(KeyCode::KeyI) => {
                        camera_moved = false;
                        self.handle_game_key(ui_share::input::EngineKey::Char('i'));
                    }
                    _ => camera_moved = false,
                }
                if camera_moved {
                    self.pacer.mark_camera_dirty();
                }
            }
            _ => {}
        }
    }
}

/// Fallback wake interval for a live window that CANNOT
/// present (minimized / no GPU yet): the bound on publish ->
/// present latency once it can (see `App::poll_live`). It is
/// NOT a frame-rate cap — while the window is presenting,
/// `live_wake_delay` returns `None` and the display's refresh
/// rate (via the surface's Fifo present mode) is the only
/// pacing (Joey, 2026-11-30).
const LIVE_FALLBACK_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(16);

/// The live loop's wake delay after `about_to_wait`: `None`
/// while presenting (poll immediately; vsync paces the frames
/// to the display's refresh rate, however high that is), the
/// fallback interval when the window cannot present.
fn live_wake_delay(presenting: bool) -> Option<std::time::Duration> {
    if presenting {
        None
    } else {
        Some(LIVE_FALLBACK_POLL_INTERVAL)
    }
}

/// Key-input debug logging (Joey's debug-logging rule):
/// `CDDA_VOXEL_KEY_DEBUG=1` logs every live-window key
/// event, the sim mode it was routed under, the routing
/// decision, and mode changes as publishes land. Off by
/// default; no behaviour change when off.
fn key_debug_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CDDA_VOXEL_KEY_DEBUG").is_some_and(|v| v != "0"))
}

/// The character a key event names, from its LOGICAL key
/// first (winit's layout-aware character), falling back to
/// the event text. The pre-fix routing read `event.text`
/// only: winit guarantees text just for
/// character-producing keys, and where text is absent the
/// old code silently forwarded nothing for a key whose
/// logical key still named it.
fn key_char(logical: &Key, text: Option<&str>) -> Option<char> {
    if let Key::Character(s) = logical {
        if let Some(c) = s.chars().next() {
            return Some(c);
        }
    }
    text.and_then(|t| t.chars().next())
}

/// What one live-window key press should do — the REAL
/// window handler's decision, extracted as a pure function
/// so the gates exercise the exact code the window runs
/// (the first fix round tested a parallel routing helper
/// while the handler kept its own match; they diverged in
/// the ways Joey's PC run reported).
#[derive(Debug, Clone, Copy, PartialEq)]
enum LiveKeyAction {
    /// Send this `ui_share::input` key code to the sim.
    Forward(i32),
    /// A WASD movement press (plan Phase 3b, WASD
    /// scheme + MapInput only): feed the chord machine,
    /// which decides what sends and when. Never
    /// produced in the Classic scheme or in UiInput.
    WasdPress(engine::wasd::WasdKey),
    /// Yaw the camera by this many degrees (Q / Shift+Q,
    /// MapInput only).
    CameraYaw(f32),
    /// Step the cutaway up/down (PgUp/PgDn, MapInput only).
    CutawayUp,
    CutawayDown,
    /// Flip the First person setting (F6, MapInput only;
    /// plan Phase 3 — F6 is bound in no CDDA context and
    /// used by neither engine nor sim, `fp_live` docs).
    ToggleFirstPerson,
    /// Neither the sim's nor the window's: drop it.
    Ignore,
}

/// The seated context one live key press routes under:
/// everything about the session that can change what a
/// key means, gathered by the handler so the decision
/// stays pure and gate-testable.
#[derive(Debug, Clone, Copy)]
struct LiveKeyContext {
    /// FP heading while first person is on (Phase 3).
    fp_heading: Option<f32>,
    /// The effective control scheme (Phase 3b).
    scheme: engine::wasd::ControlScheme,
    /// The WASD scheme's rebindable keys (Phase 3b).
    remaps: engine::wasd::WasdRemaps,
    /// The orbit camera's heading (yaw + 180,
    /// `wasd::orbit_heading_deg`): WASD movement and
    /// WASD-scheme arrows/numpad are relative to it in
    /// orbit.
    orbit_heading_deg: f32,
    /// Ctrl/Alt/Super held: WASD translation stands
    /// down and the key forwards raw with its modifier
    /// bitmask, exactly as Classic (Ctrl+W is not a
    /// movement press). Shift is not here: it rides in
    /// the character's case, and shifted keys pass
    /// through raw by the plan's rule.
    modified: bool,
}

impl LiveKeyContext {
    /// Classic scheme, orbit, unmodified — the pre-3b
    /// routing context the older tests pin.
    #[cfg(test)]
    fn classic(fp_heading: Option<f32>) -> LiveKeyContext {
        LiveKeyContext {
            fp_heading,
            scheme: engine::wasd::ControlScheme::Classic,
            remaps: engine::wasd::WasdRemaps::default(),
            orbit_heading_deg: 180.0,
            modified: false,
        }
    }

    fn wasd_active(&self) -> bool {
        self.scheme == engine::wasd::ControlScheme::Wasd && !self.modified
    }
}

/// The live window's key routing, gated on the sim's UI
/// mode (Launch-Sim input rounds 1+2):
/// - **MapInput** (no menu): the game's keys forward —
///   Escape (pending-action cancel), the arrows, Enter /
///   Tab / Backspace, and every printable character, WASD
///   included (`w`/`a` are movement aliases in the sim and
///   `s`/`d` are its smash/drop keys). Only Q (camera yaw;
///   Shift+Q yaws the other way) and PgUp/PgDn (cutaway)
///   stay local. `e`/`E` forward: they are the game's
///   examine/eat keys (E-key fix, 2026-11-30).
/// - **UiInput** (a menu is open): EVERY key is the sim's.
///   `q` backs out of the menu (it must not also yaw the
///   camera), `e` is the menu's own key, PgUp/PgDn are the
///   sim's list-page keys, and Escape closes the menu.
///   Camera and cutaway keys are suspended until the sim
///   returns to MapInput.
#[cfg(test)]
fn live_key_action(mode: proto::UiMode, physical: KeyCode, ch: Option<char>) -> LiveKeyAction {
    live_key_action_ctx(mode, physical, ch, &LiveKeyContext::classic(None))
}

/// [`live_key_action`] with the first-person heading
/// seated (`Some` while FP is on, plan Phase 3):
/// - F6 toggles FP in MapInput (in UiInput it forwards
///   like every menu key; the sim ignores the unbound
///   code).
/// - Arrows + numpad directions in MapInput become
///   camera-relative: heading rounded to the nearest
///   45°, forward/back/strafe/diagonals mapped to the
///   absolute direction's numpad code (the sim reads
///   that set for movement AND direction prompts, which
///   stay in Gameplay/MapInput — "forward" opens the
///   door in front of you). Numpad 5 (wait) is never
///   translated.
/// - UiInput (menus, LookAround, Targeting — the sim
///   reports UiInput for all of them) is untouched:
///   cursor keys stay raw, so look/targeting behave
///   exactly as in orbit.
/// - Q yaw and PgUp/PgDn cutaway are suspended in FP
///   MapInput (mouse-look turns; FP has no cutaway) so
///   orbit state cannot drift unseen behind FP.
#[cfg(test)]
fn live_key_action_fp(
    mode: proto::UiMode,
    physical: KeyCode,
    ch: Option<char>,
    fp_heading: Option<f32>,
) -> LiveKeyAction {
    live_key_action_ctx(mode, physical, ch, &LiveKeyContext::classic(fp_heading))
}

/// [`live_key_action_fp`] with the full seated context
/// (plan Phase 3b). The WASD scheme adds, in MapInput
/// only — menus and text entry (UiInput) always get raw
/// keys, so menu `w`/`a`/`s`/`d`/`h`/`j`/`k`/`l` are
/// the menu's own:
/// - Unshifted `w`/`a`/`s`/`d` are movement presses for
///   the chord machine (camera-relative: FP heading in
///   first person, orbit heading in orbit), forwarded
///   by the machine as absolute numpad direction codes
///   like the Phase 3 arrows — so direction prompts,
///   which stay in MapInput, answer chords too.
/// - The rebindable keys (default `h`/`j`/`k`/`l`) send
///   wield/apply/smash/drop (`w`/`a`/`s`/`d`).
/// - Shifted keys pass through raw (`W` is still the
///   game's `W`), as do Ctrl/Alt/Super combinations.
/// - Arrows + numpad are camera-relative in orbit too
///   under WASD (relative to the orbit heading), the
///   same movement language as the letters; in Classic
///   orbit they stay raw, byte-identical to pre-3b.
/// Every other key routes exactly as the Classic/FP
/// rules above.
fn live_key_action_ctx(
    mode: proto::UiMode,
    physical: KeyCode,
    ch: Option<char>,
    ctx: &LiveKeyContext,
) -> LiveKeyAction {
    use ui_share::input::{
        KEY_BACKSPACE, KEY_DELETE, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESCAPE, KEY_F1, KEY_HOME,
        KEY_INSERT, KEY_KEYPAD_0, KEY_KEYPAD_DIVIDE, KEY_KEYPAD_MINUS, KEY_KEYPAD_MULTIPLY,
        KEY_KEYPAD_PERIOD, KEY_KEYPAD_PLUS, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT,
        KEY_TAB, KEY_UP,
    };
    let in_menu = mode == proto::UiMode::UiInput;
    let fp_heading = ctx.fp_heading;
    // WASD letter translation (Phase 3b): MapInput only,
    // unmodified, exact lowercase character. Before the
    // physical match so a remap onto `e` (a legal
    // rebind) wins over the examine arm; `q` can never
    // be a remap (rejected in `WasdRemaps::validate`),
    // so camera yaw is unreachable here by construction.
    if !in_menu && ctx.wasd_active() {
        if let Some(c) = ch {
            if let Some(key) = engine::wasd::WasdKey::from_char(c) {
                return LiveKeyAction::WasdPress(key);
            }
            if let Some(command) = ctx.remaps.translate(c) {
                return LiveKeyAction::Forward(command as i32);
            }
        }
    }
    // Camera-relative translation: FP MapInput (Phase 3,
    // either scheme), or WASD-scheme orbit MapInput
    // (Phase 3b, relative to the orbit heading). Every
    // other state forwards the raw code.
    let relative_heading = if in_menu {
        None
    } else if fp_heading.is_some() {
        fp_heading
    } else if ctx.scheme == engine::wasd::ControlScheme::Wasd {
        Some(ctx.orbit_heading_deg)
    } else {
        None
    };
    let relative = |forward: i32, right: i32, raw: i32| -> LiveKeyAction {
        match relative_heading {
            Some(heading) => LiveKeyAction::Forward(
                engine::fp_live::direction_key_code(engine::fp_live::camera_relative_delta(
                    heading,
                    engine::fp_live::RelativeDir { forward, right },
                )),
            ),
            None => LiveKeyAction::Forward(raw),
        }
    };
    match physical {
        KeyCode::Escape => return LiveKeyAction::Forward(KEY_ESCAPE),
        KeyCode::ArrowLeft => return relative(0, -1, KEY_LEFT),
        KeyCode::ArrowRight => return relative(0, 1, KEY_RIGHT),
        KeyCode::ArrowUp => return relative(1, 0, KEY_UP),
        KeyCode::ArrowDown => return relative(-1, 0, KEY_DOWN),
        KeyCode::Enter | KeyCode::NumpadEnter => return LiveKeyAction::Forward(KEY_ENTER),
        KeyCode::Tab => return LiveKeyAction::Forward(KEY_TAB),
        KeyCode::Backspace => return LiveKeyAction::Forward(KEY_BACKSPACE),
        KeyCode::PageUp => {
            return if in_menu {
                LiveKeyAction::Forward(KEY_PAGE_UP)
            } else if fp_heading.is_some() {
                LiveKeyAction::Ignore
            } else {
                LiveKeyAction::CutawayUp
            };
        }
        KeyCode::PageDown => {
            return if in_menu {
                LiveKeyAction::Forward(KEY_PAGE_DOWN)
            } else if fp_heading.is_some() {
                LiveKeyAction::Ignore
            } else {
                LiveKeyAction::CutawayDown
            };
        }
        // Mouse-camera lane: the rest of the game's keyboard
        // forwards in both modes — F-keys, the navigation
        // keys, and the numpad as upstream's distinct KEYPAD_*
        // codes (the sim ignores unknown codes today; the
        // fork resolves them when its adapter lands).
        KeyCode::F1 => return LiveKeyAction::Forward(KEY_F1),
        KeyCode::F2 => return LiveKeyAction::Forward(KEY_F1 + 1),
        KeyCode::F3 => return LiveKeyAction::Forward(KEY_F1 + 2),
        KeyCode::F4 => return LiveKeyAction::Forward(KEY_F1 + 3),
        KeyCode::F5 => return LiveKeyAction::Forward(KEY_F1 + 4),
        KeyCode::F6 => {
            return if in_menu {
                LiveKeyAction::Forward(KEY_F1 + 5)
            } else {
                LiveKeyAction::ToggleFirstPerson
            };
        }
        KeyCode::F7 => return LiveKeyAction::Forward(KEY_F1 + 6),
        KeyCode::F8 => return LiveKeyAction::Forward(KEY_F1 + 7),
        KeyCode::F9 => return LiveKeyAction::Forward(KEY_F1 + 8),
        KeyCode::F10 => return LiveKeyAction::Forward(KEY_F1 + 9),
        KeyCode::F11 => return LiveKeyAction::Forward(KEY_F1 + 10),
        KeyCode::F12 => return LiveKeyAction::Forward(KEY_F1 + 11),
        KeyCode::Home => return LiveKeyAction::Forward(KEY_HOME),
        KeyCode::End => return LiveKeyAction::Forward(KEY_END),
        KeyCode::Delete => return LiveKeyAction::Forward(KEY_DELETE),
        KeyCode::Insert => return LiveKeyAction::Forward(KEY_INSERT),
        KeyCode::Numpad0 => return LiveKeyAction::Forward(KEY_KEYPAD_0),
        KeyCode::Numpad1 => return relative(-1, -1, KEY_KEYPAD_0 + 1),
        KeyCode::Numpad2 => return relative(-1, 0, KEY_KEYPAD_0 + 2),
        KeyCode::Numpad3 => return relative(-1, 1, KEY_KEYPAD_0 + 3),
        KeyCode::Numpad4 => return relative(0, -1, KEY_KEYPAD_0 + 4),
        KeyCode::Numpad5 => return LiveKeyAction::Forward(KEY_KEYPAD_0 + 5),
        KeyCode::Numpad6 => return relative(0, 1, KEY_KEYPAD_0 + 6),
        KeyCode::Numpad7 => return relative(1, -1, KEY_KEYPAD_0 + 7),
        KeyCode::Numpad8 => return relative(1, 0, KEY_KEYPAD_0 + 8),
        KeyCode::Numpad9 => return relative(1, 1, KEY_KEYPAD_0 + 9),
        KeyCode::NumpadDivide => return LiveKeyAction::Forward(KEY_KEYPAD_DIVIDE),
        KeyCode::NumpadMultiply => return LiveKeyAction::Forward(KEY_KEYPAD_MULTIPLY),
        KeyCode::NumpadSubtract => return LiveKeyAction::Forward(KEY_KEYPAD_MINUS),
        KeyCode::NumpadAdd => return LiveKeyAction::Forward(KEY_KEYPAD_PLUS),
        KeyCode::NumpadDecimal => return LiveKeyAction::Forward(KEY_KEYPAD_PERIOD),
        KeyCode::KeyE => {
            // `e`/`E` are the game's own keys (examine / eat,
            // 0.I-1 DEFAULTMODE) in EVERY mode — the camera
            // never owned them. (E-key fix, 2026-11-30: before
            // this, MapInput kept E as camera yaw, so examine
            // could not be armed from the live window at all.)
            let c = ch.unwrap_or('e');
            return LiveKeyAction::Forward(c as i32);
        }
        KeyCode::KeyQ => {
            if in_menu {
                let c = ch.unwrap_or('q');
                return LiveKeyAction::Forward(c as i32);
            }
            if fp_heading.is_some() {
                // FP: mouse-look turns; Q must not yaw the
                // orbit camera unseen behind FP.
                return LiveKeyAction::Ignore;
            }
            // Q is the one camera-yaw key left: plain Q yaws
            // left, Shift+Q (char 'Q') yaws right — the right
            // yaw E used to carry. `q` is not a game key in
            // MapInput, so nothing is stolen from the sim.
            return LiveKeyAction::CameraYaw(if ch == Some('Q') { 2.0 } else { -2.0 });
        }
        _ => {}
    }
    match ch {
        // (Physical Q/E never reach here — the match above
        // handles them in both modes.)
        Some(c) if (' '..='~').contains(&c) => LiveKeyAction::Forward(c as i32),
        _ => LiveKeyAction::Ignore,
    }
}

/// What one live-window key RELEASE should do (plan
/// Phase 3b): `Some(key)` feeds the WASD chord machine
/// — WASD scheme, MapInput, unmodified, an unshifted
/// w/a/s/d character. The physical WASD position also
/// matches, so releasing W with Shift now held (the
/// character reads `W`) still releases the held
/// movement key instead of sticking it; a release for
/// a key the machine does not hold is ignored there,
/// so a shifted-W press (raw-forwarded, never held)
/// releasing over the position sends nothing. Every
/// other release — and every release in the Classic
/// scheme or a menu — is `None`: nothing sends,
/// exactly as before 3b (routing was press-only).
fn live_key_release_action(
    mode: proto::UiMode,
    physical: Option<KeyCode>,
    ch: Option<char>,
    ctx: &LiveKeyContext,
) -> Option<engine::wasd::WasdKey> {
    if mode == proto::UiMode::UiInput || !ctx.wasd_active() {
        return None;
    }
    if let Some(key) = ch.and_then(engine::wasd::WasdKey::from_char) {
        return Some(key);
    }
    match physical {
        Some(KeyCode::KeyW) => Some(engine::wasd::WasdKey::Forward),
        Some(KeyCode::KeyA) => Some(engine::wasd::WasdKey::Left),
        Some(KeyCode::KeyS) => Some(engine::wasd::WasdKey::Back),
        Some(KeyCode::KeyD) => Some(engine::wasd::WasdKey::Right),
        _ => None,
    }
}

/// Apply a [`LiveKeyAction::CameraYaw`] delta (Q / Shift+Q)
/// to the orbit camera: yaw, in degrees — never zoom. (First-
/// person plan Phase 0: the handler used to pass the delta as
/// `orbit()`'s third argument, so Q zoomed instead of
/// yawing.) Extracted so the test exercises the applied axis,
/// not just the routing verdict.
fn apply_camera_yaw(camera: &mut OrbitCamera, delta_deg: f32) {
    camera.orbit(delta_deg, 0.0, 0.0);
}

/// What one live-window left-click press should do — the
/// mouse twin of [`LiveKeyAction`], extracted as a pure
/// function for the same reason: the gates exercise the
/// exact code the window handler runs.
#[derive(Debug, Clone, PartialEq)]
enum LiveClickAction {
    /// Send this protocol Input to the sim (a menu click:
    /// it selects the clicked row).
    Forward(proto::InputT),
    /// A LookAround terrain click, in UI/display-buffer
    /// coordinates: the caller runs the pick against the
    /// live wire scene and sends the PickResult.
    Pick { ui_x: i32, ui_y: i32 },
    /// MapInput: keep today's behaviour (the stub path —
    /// camera drag / stub pick). NOT a menu outcome: a
    /// UiInput click must never start a camera drag.
    DragStart,
    /// Nothing: a letterboxed click in a menu.
    Ignore,
}

/// The live window's click routing, gated on the sim's UI
/// mode (menu-mouse):
/// - **MapInput**: `DragStart` — today's behaviour, exactly.
/// - **UiInput**: the click belongs to the sim. Inside the
///   frame's terrain rect — which only a LookAround frame
///   carries among UiInput states — it is a terrain pick;
///   anywhere else it forwards as a MouseButton Input in
///   display-buffer coordinates (converted from window
///   pixels through the REAL prepared UI size and the
///   compositor's stretch viewport, never a hardcoded
///   size). Never `DragStart`.
fn live_click_action(
    mode: proto::UiMode,
    terrain_rect: Option<ui_share::TerrainRect>,
    cursor_window: (f64, f64),
    window: ui_share::Size2,
    ui_size: ui_share::Size2,
) -> LiveClickAction {
    if mode != proto::UiMode::UiInput {
        return LiveClickAction::DragStart;
    }
    let viewport =
        ui_share::scaling::compute_viewport(window, ui_size, ui_share::ScalingMode::StretchNearest);
    let (mx, my) = (cursor_window.0 as f32, cursor_window.1 as f32);
    if let Some(rect) = terrain_rect {
        if let Some((ux, uy)) = ui_share::scaling::window_click_to_ui(mx, my, &viewport, ui_size) {
            if rect.contains(ux, uy) {
                return LiveClickAction::Pick { ui_x: ux, ui_y: uy };
            }
        }
    }
    let router = ui_share::input::InputRouter::new(mode, terrain_rect);
    match router.route_window_click(
        mx,
        my,
        &viewport,
        ui_size,
        0,
        true,
        ui_share::input::Modifiers::default(),
    ) {
        ui_share::input::ClickRoute::UiClick(input) => LiveClickAction::Forward(input),
        // WorldPick cannot occur in UiInput (the router's
        // separation rule), and Ignored is a letterbox click:
        // both are "not the sim's, not a drag".
        _ => LiveClickAction::Ignore,
    }
}

/// The UI cell height in display-buffer pixels the wheel's
/// PixelDelta conversion divides by: the sim's bundled-font
/// cell height (Liberation Mono at FONT_PX 16 —
/// `sim::ui::FontSet::cell_h` = ceil(18.125) = 19). It only
/// sets wheel sensitivity on pixel-reporting devices (one
/// cell of travel = one list line); line-reporting wheels
/// never consult it.
const LIVE_UI_CELL_H_PX: f32 = 19.0;

/// Convert a winit wheel delta to the sim's wheel-delta
/// convention, in list lines. THE SIGN (pinned by
/// `live_wheel_sign_and_conversion`):
/// - winit (MouseScrollDelta docs): POSITIVE y means the
///   content should move down — i.e. the user scrolled UP
///   (wheel away from them; Windows sends a positive
///   WHEEL_DELTA for wheel-away and winit preserves it).
/// - sim (`Ui::apply_wheel` -> `move_cursor(delta)`):
///   POSITIVE delta moves the selection DOWN the list.
/// - Joey's requirement: scrolling DOWN moves the selection
///   DOWN. A scroll-down gesture is NEGATIVE in winit, so
///   the conversion negates: `wheel_delta = -(winit lines)`.
/// One notch = one line. PixelDelta is first converted
/// window px -> UI px (dividing by the viewport's scale_y)
/// and then UI px -> lines (dividing by the UI cell
/// height); a nonzero sub-line remainder still counts as
/// one line, so slow trackpad scrolls register.
fn live_wheel_lines(delta: MouseScrollDelta, scale_y: f32, cell_h_px: f32) -> i32 {
    let lines = match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(pos) => {
            (pos.y as f32 / scale_y.max(1e-6)) / cell_h_px.max(1.0)
        }
    };
    let lines = -lines;
    let rounded = lines.round() as i32;
    if rounded == 0 && lines != 0.0 {
        lines.signum() as i32
    } else {
        rounded
    }
}

/// What one live-window wheel notch should do — the wheel
/// twin of [`LiveKeyAction`], extracted as a pure function
/// for the same reason: the gates exercise the exact code
/// the window handler runs.
#[derive(Debug, Clone, PartialEq)]
enum LiveWheelAction {
    /// Send this Wheel Input to the sim (UiInput: the wheel
    /// scrolls the menu's selection).
    Forward(proto::InputT),
    /// Zoom the camera by this many distance units
    /// (MapInput): negative zooms in, positive zooms out.
    /// One wheel line = 2.0 units, the fixture Q/E zoom step.
    Zoom(f32),
}

/// One wheel line's camera zoom, in distance units: 2.0,
/// the step the fixture's Q/E keys zoom by
/// (`orbit(0, 0, ±2.0)`).
const LIVE_WHEEL_ZOOM_STEP: f32 = 2.0;

/// The live window's wheel routing: in UiInput, build the
/// Wheel Input at the cursor's display-buffer position
/// (converted through the real UI size + stretch viewport,
/// like clicks). In MapInput, scroll UP (winit +y) zooms IN
/// (distance decreases) and scroll down zooms OUT: the
/// `live_wheel_lines` sign is pinned by
/// `live_wheel_sign_and_conversion` (scroll up is -1 line),
/// so one line up is `Zoom(-2.0)` — the distance shortens
/// by the Q/E step.
fn live_wheel_input(
    mode: proto::UiMode,
    delta: MouseScrollDelta,
    cursor_window: (f64, f64),
    window: ui_share::Size2,
    ui_size: ui_share::Size2,
) -> Option<LiveWheelAction> {
    let viewport =
        ui_share::scaling::compute_viewport(window, ui_size, ui_share::ScalingMode::StretchNearest);
    let lines = live_wheel_lines(delta, viewport.scale_y, LIVE_UI_CELL_H_PX);
    if lines == 0 {
        return None;
    }
    if mode != proto::UiMode::UiInput {
        return Some(LiveWheelAction::Zoom(lines as f32 * LIVE_WHEEL_ZOOM_STEP));
    }
    let (ux, uy) = ui_share::scaling::window_click_to_ui(
        cursor_window.0 as f32,
        cursor_window.1 as f32,
        &viewport,
        ui_size,
    )?;
    Some(LiveWheelAction::Forward(ui_share::input::wheel_to_input(
        ux,
        uy,
        lines,
        ui_share::input::Modifiers::default(),
    )))
}

/// Where a live right-button press/release goes (Joey
/// 2026-12-14: right clicks must not reach the ground
/// behind the menu). A press on a HUD window that is not
/// also on a menu panel is Consumed by the HUD — no game
/// input, no tile pick, no backing a menu out from behind
/// it. A press on a menu panel (empty area included) or
/// on bare world Forwards as before (sim backs out of a
/// menu; gameplay right-click is the sim's — slice 9's
/// context dropdown once merged). An inventory-row press
/// is resolved before this and never reaches it. The
/// release pairs with its press, so button state stays
/// balanced in both directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightClickRoute {
    Consumed,
    Forward,
}

fn right_click_route(
    pressed: bool,
    press_consumed: bool,
    on_hud: bool,
    on_menu_panel: bool,
) -> RightClickRoute {
    if !pressed {
        return if press_consumed {
            RightClickRoute::Consumed
        } else {
            RightClickRoute::Forward
        };
    }
    if on_hud && !on_menu_panel {
        RightClickRoute::Consumed
    } else {
        RightClickRoute::Forward
    }
}

/// What a live-window right-button press/release should do:
/// forward a MouseButton Input (button 2, balanced press /
/// release) in display-buffer coordinates, in BOTH modes —
/// the mode decides what the SIM does with it (UiInput
/// backs out of the menu, MapInput ignores it), not whether
/// the engine sends it. The fork resolves SEC_SELECT / FIRE
/// per context when its adapter lands. A letterboxed click
/// converts to nothing.
fn live_right_button_action(
    mode: proto::UiMode,
    pressed: bool,
    cursor_window: (f64, f64),
    window: ui_share::Size2,
    ui_size: ui_share::Size2,
) -> Option<proto::InputT> {
    let _ = mode;
    let viewport =
        ui_share::scaling::compute_viewport(window, ui_size, ui_share::ScalingMode::StretchNearest);
    let (ux, uy) = ui_share::scaling::window_click_to_ui(
        cursor_window.0 as f32,
        cursor_window.1 as f32,
        &viewport,
        ui_size,
    )?;
    Some(ui_share::input::mouse_button_to_input(
        ux,
        uy,
        2,
        pressed,
        ui_share::input::Modifiers::default(),
    ))
}

/// One middle-drag mouse move as (right, forward) world
/// deltas for `OrbitCamera::pan` — grab-style: the world
/// follows the cursor, so dragging right moves the target
/// opposite the mouse laterally (target -= right * dx * k)
/// and dragging down moves it along the ground forward axis
/// (target += forward * dy * k), where k is the
/// world-per-pixel scale at the camera's distance. None
/// when the cursor did not move, or there is no window to
/// scale against.
fn middle_pan_step(
    camera: &OrbitCamera,
    prev: (f64, f64),
    now: (f64, f64),
    window_height_px: f32,
) -> Option<(f32, f32)> {
    let dx = (now.0 - prev.0) as f32;
    let dy = (now.1 - prev.1) as f32;
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    let k = OrbitCamera::pan_world_per_pixel(camera.distance, window_height_px);
    if k == 0.0 {
        return None;
    }
    Some((-dx * k, dy * k))
}

/// Occupancy predicate over the LIVE wire scene, in tile
/// coordinates — the wire twin of `frame::fake_house_occupied`:
/// a tile is occupied when any block of its z-level segment
/// (level = tile z - the scene's min game z) is non-air in
/// the wire map. Used only by the LookAround terrain pick;
/// the stub/demo path keeps using the fake-house predicate.
fn live_wire_occupied(scene: &engine::wire::WireScene) -> impl Fn(i32, i32, i32) -> bool + '_ {
    let per = mesher::scale::WorldScale::default().blocks_per_z_level as i32;
    let min_z = scene.min_game_z;
    move |x: i32, y: i32, z: i32| {
        let level = z - min_z;
        if level < 0 {
            return false;
        }
        let coord = [
            x.div_euclid(mesher::chunk::CHUNK_W as i32),
            y.div_euclid(mesher::chunk::CHUNK_H as i32),
        ];
        let Some(chunk) = scene.map.chunks.get(&coord) else {
            return false;
        };
        let (lx, ly) = (
            x.rem_euclid(mesher::chunk::CHUNK_W as i32),
            y.rem_euclid(mesher::chunk::CHUNK_H as i32),
        );
        (0..per).any(|b| !chunk.grid.get(lx, ly, level * per + b).is_air())
    }
}

/// The first round's routing helper, kept as a thin
/// MapInput-mode shim over [`live_key_action`] (its original
/// callers/tests predate mode-aware routing).
#[cfg(test)]
fn live_forward_code(physical: KeyCode, text: Option<&str>) -> Option<i32> {
    match live_key_action(
        proto::UiMode::MapInput,
        physical,
        text.and_then(|t| t.chars().next()),
    ) {
        LiveKeyAction::Forward(code) => Some(code),
        _ => None,
    }
}

fn windowed_main(cfg: WindowConfig) -> ExitCode {
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(cfg);
    match event_loop.run_app(&mut app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("voxel-engine: event loop error: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod app_wiring_tests {
    //! App-wiring half of the rt_cache_gate (test #3): the
    //! frame-level gates exercise `frame::render_frame*`, but
    //! the live demo runs through THIS binary's render path.
    //! Drive `App::render_world_frame` — the call `render`
    //! presents — twice and require the app's own cache to
    //! show exactly one build. A fallback to the uncached
    //! entry here would restore the 0 fps bug with every
    //! frame-level gate still green.
    use super::*;

    #[test]
    fn connect_config_parses_capture_flags() {
        let args: Vec<String> = [
            "--connect",
            "/tmp/s.sock",
            "--capture-first",
            "first.png",
            "--capture-end",
            "end.png",
            "--textures",
            "pack",
            "--size",
            "1600x900",
            "--distance",
            "18",
            "--yaw",
            "30",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let cfg = connect_config(&args).expect("valid flags");
        let caps = cfg.captures.expect("captures seated");
        assert_eq!(caps.first.as_deref(), Some(std::path::Path::new("first.png")));
        assert_eq!(caps.end.as_deref(), Some(std::path::Path::new("end.png")));
        assert_eq!(caps.size, (1600, 900));
        assert_eq!(caps.textures.as_deref(), Some(std::path::Path::new("pack")));
        assert_eq!(caps.distance, Some(18.0));
        assert_eq!(caps.yaw_deg, Some(30.0));
        assert_eq!(caps.pitch_deg, None);
        assert_eq!(cfg.models_dir.as_deref(), Some(std::path::Path::new("pack")));
        assert_eq!(cfg.billboards_dir.as_deref(), Some(std::path::Path::new("pack")));
        // No capture flags: plain session, no captures.
        let plain: Vec<String> = vec!["--connect".into(), "/tmp/s.sock".into()];
        assert!(connect_config(&plain).expect("plain").captures.is_none());
        // Bad size is a named error, not a silent default.
        let bad: Vec<String> = ["--capture-first", "f.png", "--size", "wide"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(connect_config(&bad).is_err());
        // First-person Phase 0: --fp seats into the captures
        // (degrees), and a malformed --fp is a named error —
        // unknown/malformed flags must never silently degrade
        // to an orbit capture.
        let fp_args: Vec<String> = [
            "--capture-first",
            "f.png",
            "--fp",
            "5.5,6.5,0,-14,0",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let caps = connect_config(&fp_args)
            .expect("valid --fp")
            .captures
            .expect("captures seated");
        let fp = caps.fp.expect("--fp seated");
        assert_eq!((fp.x, fp.y, fp.z, fp.heading_deg, fp.pitch_deg), (5.5, 6.5, 0, -14.0, 0.0));
        let bad_fp: Vec<String> = ["--capture-first", "f.png", "--fp", "5,6,0"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(connect_config(&bad_fp).is_err(), "malformed --fp errors");
    }

    #[test]
    fn windowed_render_path_builds_the_rt_scene_once() {
        let gpu = pollster::block_on(async {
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
                    label: Some("app-wiring-test"),
                    required_features: wgpu::Features::empty(),
                    required_limits: treebuild::render::rt_device_limits(),
                    memory_hints: Default::default(),
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                    trace: wgpu::Trace::Off,
                })
                .await
                .ok()
        });
        let Some((device, queue)) = gpu else {
            eprintln!("SKIP app wiring test: no wgpu adapter available");
            return;
        };
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: None,
        });
        app.frame_args.size = (320, 180);
        app.render_world_frame(&device, &queue).expect("frame 1");
        app.frame_args.yaw_deg += 20.0;
        app.render_world_frame(&device, &queue).expect("frame 2");
        assert_eq!(
            app.rt_cache.as_ref().map(|c| c.build_count()),
            Some(1),
            "the windowed render path must trace frame 2 from the held scene"
        );
    }

    /// Regression (2026-11-25 Launch-Sim screenshot, symptom
    /// 1): a `--connect-window` App launched with a textures
    /// dir must seat a billboard scene, and a published wire
    /// scene must land its entities — the player first — in
    /// it. Before the fix the App seated NO billboard scene
    /// for live sessions (the session config hardcoded
    /// `billboards_dir: None` and nothing else seated one), so
    /// `sync_frame_args`'s entity copy had no scene to copy
    /// into and the player never rendered.
    #[test]
    fn live_app_seats_the_wire_player_billboard() {
        let ultica =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1");
        if !ultica.join("sprites.json").exists() {
            eprintln!("SKIP live billboard seating test: real UltiCa atlas absent");
            return;
        }
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let share: engine::client::SharedWireScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: Some(ultica),
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: share.clone(),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        // A published wire scene whose only entity is the
        // player at (5, 5, 0).
        let mut snap = proto::SnapshotT::default();
        let mut player = proto::EntityT::default();
        player.id = 1;
        player.sprite_id = Some("player_male".to_string());
        player.pos = Some(proto::Vec3iT { x: 5, y: 5, z: 0 });
        snap.entities = Some(vec![player]);
        let wire = engine::wire::WireScene::from_map(
            mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default()),
            &snap,
        );
        let want_lift = wire.billboard_base_lift();
        *share.lock().expect("share lock") = Some(wire);
        app.sync_frame_args();
        let scene = app
            .frame_args
            .billboards
            .as_ref()
            .expect("a live App with a textures dir seats a billboard scene");
        assert!(
            scene.entities.iter().any(|e| e.sprite_id == "player_male"),
            "the published wire player lands in the seated billboard scene"
        );
        assert_eq!(scene.base_lift, want_lift, "the wire lift is applied");
    }

    /// Regression (Launch-Sim symptoms 4/5, window half):
    /// the live key routing forwards the game's keys —
    /// including the WASD the old filter swallowed and the
    /// arrow/Escape codes the old byte channel could not
    /// carry — and keeps only Q (yaw) + PgUp/PgDn local.
    /// Round 2: these assertions run against
    /// `live_key_action`, the decision function the REAL
    /// window handler calls (round 1 tested a parallel
    /// helper while the handler kept its own match — the
    /// divergence Joey's PC run exposed).
    /// First-person Phase 3 key routing: F6 toggles in
    /// MapInput only; arrows/numpad are camera-relative
    /// in FP MapInput; letters, numpad 5, and every
    /// UiInput key (menus / LookAround / Targeting) stay
    /// raw; Q/PgUp/PgDn are suspended in FP so orbit
    /// state cannot drift unseen.
    #[test]
    fn live_key_routing_first_person() {
        use ui_share::input::{KEY_F1, KEY_KEYPAD_0, KEY_LEFT, KEY_PAGE_UP, KEY_UP};
        let map = proto::UiMode::MapInput;
        let ui = proto::UiMode::UiInput;
        // F6: toggle on the map, the sim's in a menu.
        assert_eq!(
            live_key_action_fp(map, KeyCode::F6, None, None),
            LiveKeyAction::ToggleFirstPerson
        );
        assert_eq!(
            live_key_action_fp(map, KeyCode::F6, None, Some(90.0)),
            LiveKeyAction::ToggleFirstPerson
        );
        assert_eq!(
            live_key_action_fp(ui, KeyCode::F6, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_F1 + 5)
        );
        // Facing east (90): Up = east (KEYPAD_6), Left =
        // south (KEYPAD_2; screen-left is map-clockwise in
        // this world mapping), numpad 7 (fwd-left) = SE
        // (KEYPAD_3), numpad 2 (back) = west (KEYPAD_4).
        assert_eq!(
            live_key_action_fp(map, KeyCode::ArrowUp, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 6)
        );
        assert_eq!(
            live_key_action_fp(map, KeyCode::ArrowLeft, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 2)
        );
        assert_eq!(
            live_key_action_fp(map, KeyCode::Numpad7, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 3)
        );
        assert_eq!(
            live_key_action_fp(map, KeyCode::Numpad2, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 4)
        );
        // Orbit (no heading): arrows raw, as before.
        assert_eq!(
            live_key_action_fp(map, KeyCode::ArrowUp, None, None),
            LiveKeyAction::Forward(KEY_UP)
        );
        assert_eq!(
            live_key_action_fp(map, KeyCode::ArrowLeft, None, None),
            LiveKeyAction::Forward(KEY_LEFT)
        );
        // UiInput in FP: cursor keys raw (look/targeting/
        // menus predictable), PgUp is the sim's page key.
        assert_eq!(
            live_key_action_fp(ui, KeyCode::ArrowUp, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_UP)
        );
        assert_eq!(
            live_key_action_fp(ui, KeyCode::Numpad7, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 7)
        );
        assert_eq!(
            live_key_action_fp(ui, KeyCode::PageUp, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_PAGE_UP)
        );
        // Letters unchanged in FP (WASD is Phase 3b);
        // numpad 5 (wait) never translated.
        assert_eq!(
            live_key_action_fp(map, KeyCode::KeyW, Some('w'), Some(90.0)),
            LiveKeyAction::Forward('w' as i32)
        );
        assert_eq!(
            live_key_action_fp(map, KeyCode::Numpad5, None, Some(90.0)),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 5)
        );
        // Q / PgUp suspended in FP MapInput.
        assert_eq!(
            live_key_action_fp(map, KeyCode::KeyQ, Some('q'), Some(90.0)),
            LiveKeyAction::Ignore
        );
        assert_eq!(
            live_key_action_fp(map, KeyCode::PageUp, None, Some(90.0)),
            LiveKeyAction::Ignore
        );
    }

    /// WASD scheme routing (plan Phase 3b): MapInput
    /// letters translate, menus get raw letters, shifted
    /// and modified keys pass through, arrows/numpad are
    /// camera-relative in orbit too, and Classic press +
    /// release behaviour is exactly pre-3b.
    #[test]
    fn live_key_routing_wasd_scheme() {
        use engine::wasd::{ControlScheme, WasdKey, WasdRemaps};
        use ui_share::input::{KEY_KEYPAD_0, KEY_LEFT, KEY_UP};
        let map = proto::UiMode::MapInput;
        let ui = proto::UiMode::UiInput;
        // Orbit yaw 90 (eye east, looking west): orbit
        // heading 270. FP off.
        let wasd = LiveKeyContext {
            fp_heading: None,
            scheme: ControlScheme::Wasd,
            remaps: WasdRemaps::default(),
            orbit_heading_deg: engine::wasd::orbit_heading_deg(90.0),
            modified: false,
        };
        // Movement letters are chord presses.
        for (physical, ch, key) in [
            (KeyCode::KeyW, 'w', WasdKey::Forward),
            (KeyCode::KeyA, 'a', WasdKey::Left),
            (KeyCode::KeyS, 's', WasdKey::Back),
            (KeyCode::KeyD, 'd', WasdKey::Right),
        ] {
            assert_eq!(
                live_key_action_ctx(map, physical, Some(ch), &wasd),
                LiveKeyAction::WasdPress(key),
                "{ch} is a movement press"
            );
            assert_eq!(
                live_key_release_action(map, Some(physical), Some(ch), &wasd),
                Some(key),
                "{ch} release feeds the chord machine"
            );
        }
        // Remap keys send the displaced commands.
        for (physical, ch, command) in [
            (KeyCode::KeyH, 'h', 'w'),
            (KeyCode::KeyJ, 'j', 'a'),
            (KeyCode::KeyK, 'k', 's'),
            (KeyCode::KeyL, 'l', 'd'),
        ] {
            assert_eq!(
                live_key_action_ctx(map, physical, Some(ch), &wasd),
                LiveKeyAction::Forward(command as i32),
                "{ch} sends {command}"
            );
        }
        // Shifted keys pass through raw, movement and
        // remap letters alike.
        for (physical, ch) in [
            (KeyCode::KeyW, 'W'),
            (KeyCode::KeyA, 'A'),
            (KeyCode::KeyS, 'S'),
            (KeyCode::KeyD, 'D'),
            (KeyCode::KeyH, 'H'),
            (KeyCode::KeyJ, 'J'),
            (KeyCode::KeyK, 'K'),
            (KeyCode::KeyL, 'L'),
        ] {
            assert_eq!(
                live_key_action_ctx(map, physical, Some(ch), &wasd),
                LiveKeyAction::Forward(ch as i32),
                "shifted {ch} raw"
            );
        }
        // Menus receive raw letters (UiInput): no
        // translation, no chord presses, no releases.
        for (physical, ch) in [
            (KeyCode::KeyW, 'w'),
            (KeyCode::KeyA, 'a'),
            (KeyCode::KeyS, 's'),
            (KeyCode::KeyD, 'd'),
            (KeyCode::KeyH, 'h'),
            (KeyCode::KeyJ, 'j'),
            (KeyCode::KeyK, 'k'),
            (KeyCode::KeyL, 'l'),
        ] {
            assert_eq!(
                live_key_action_ctx(ui, physical, Some(ch), &wasd),
                LiveKeyAction::Forward(ch as i32),
                "menu {ch} raw"
            );
            assert_eq!(
                live_key_release_action(ui, Some(physical), Some(ch), &wasd),
                None,
                "menu {ch} release sends nothing"
            );
        }
        // Ctrl/Alt/Super combinations stand down: raw
        // forward, no chord press, no release routing.
        let modified = LiveKeyContext {
            modified: true,
            ..wasd
        };
        assert_eq!(
            live_key_action_ctx(map, KeyCode::KeyW, Some('w'), &modified),
            LiveKeyAction::Forward('w' as i32)
        );
        assert_eq!(
            live_key_release_action(map, Some(KeyCode::KeyW), Some('w'), &modified),
            None
        );
        // Arrows/numpad camera-relative in WASD orbit:
        // heading 270 (looking west), Up = west
        // (KEYPAD_4), Left = north (KEYPAD_8), numpad 7
        // (fwd-left) = NW (KEYPAD_7). Numpad 5 raw.
        assert_eq!(
            live_key_action_ctx(map, KeyCode::ArrowUp, None, &wasd),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 4)
        );
        assert_eq!(
            live_key_action_ctx(map, KeyCode::ArrowLeft, None, &wasd),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 8)
        );
        assert_eq!(
            live_key_action_ctx(map, KeyCode::Numpad7, None, &wasd),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 7)
        );
        assert_eq!(
            live_key_action_ctx(map, KeyCode::Numpad5, None, &wasd),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 5)
        );
        // UiInput arrows raw even in WASD.
        assert_eq!(
            live_key_action_ctx(ui, KeyCode::ArrowUp, None, &wasd),
            LiveKeyAction::Forward(KEY_UP)
        );
        // Other letters unchanged in WASD MapInput; Q
        // still yaws the orbit camera.
        assert_eq!(
            live_key_action_ctx(map, KeyCode::KeyE, Some('e'), &wasd),
            LiveKeyAction::Forward('e' as i32)
        );
        assert_eq!(
            live_key_action_ctx(map, KeyCode::KeyI, Some('i'), &wasd),
            LiveKeyAction::Forward('i' as i32)
        );
        assert_eq!(
            live_key_action_ctx(map, KeyCode::KeyQ, Some('q'), &wasd),
            LiveKeyAction::CameraYaw(-2.0)
        );
        // A rebound key wins over its letter's old
        // meaning: wield on `e` sends `w`, and `h` is a
        // plain letter again.
        let rebound = LiveKeyContext {
            remaps: WasdRemaps {
                wield: 'e',
                ..WasdRemaps::default()
            },
            ..wasd
        };
        assert_eq!(
            live_key_action_ctx(map, KeyCode::KeyE, Some('e'), &rebound),
            LiveKeyAction::Forward('w' as i32)
        );
        assert_eq!(
            live_key_action_ctx(map, KeyCode::KeyH, Some('h'), &rebound),
            LiveKeyAction::Forward('h' as i32)
        );
        // Release over the physical position with Shift
        // now held still releases the movement key (no
        // stuck key); other releases send nothing.
        assert_eq!(
            live_key_release_action(map, Some(KeyCode::KeyW), Some('W'), &wasd),
            Some(WasdKey::Forward)
        );
        assert_eq!(
            live_key_release_action(map, Some(KeyCode::KeyH), Some('h'), &wasd),
            None
        );
        assert_eq!(
            live_key_release_action(map, Some(KeyCode::ArrowUp), None, &wasd),
            None
        );

        // Classic unchanged: press sends exactly the
        // pre-3b codes (letters raw, orbit arrows raw),
        // and release sends nothing for any key.
        let classic = LiveKeyContext::classic(None);
        for (physical, ch) in [
            (KeyCode::KeyW, 'w'),
            (KeyCode::KeyA, 'a'),
            (KeyCode::KeyS, 's'),
            (KeyCode::KeyD, 'd'),
            (KeyCode::KeyH, 'h'),
            (KeyCode::KeyJ, 'j'),
            (KeyCode::KeyK, 'k'),
            (KeyCode::KeyL, 'l'),
        ] {
            assert_eq!(
                live_key_action_ctx(map, physical, Some(ch), &classic),
                LiveKeyAction::Forward(ch as i32),
                "classic {ch} raw"
            );
            assert_eq!(
                live_key_release_action(map, Some(physical), Some(ch), &classic),
                None,
                "classic {ch} release sends nothing"
            );
        }
        assert_eq!(
            live_key_action_ctx(map, KeyCode::ArrowUp, None, &classic),
            LiveKeyAction::Forward(KEY_UP),
            "classic orbit arrow raw"
        );
        assert_eq!(
            live_key_action_ctx(map, KeyCode::ArrowLeft, None, &classic),
            LiveKeyAction::Forward(KEY_LEFT)
        );
        assert_eq!(
            live_key_release_action(map, Some(KeyCode::ArrowUp), None, &classic),
            None
        );
        // Classic in FP: letters still raw (Phase 3),
        // releases still nothing.
        let classic_fp = LiveKeyContext::classic(Some(90.0));
        assert_eq!(
            live_key_action_ctx(map, KeyCode::KeyW, Some('w'), &classic_fp),
            LiveKeyAction::Forward('w' as i32)
        );
        assert_eq!(
            live_key_release_action(map, Some(KeyCode::KeyW), Some('w'), &classic_fp),
            None
        );
    }

    #[test]
    fn live_key_routing_forwards_the_game_keys() {
        use ui_share::input::{KEY_DOWN, KEY_ESCAPE, KEY_LEFT};
        let map = proto::UiMode::MapInput;
        let fwd = |c: KeyCode, t: Option<char>| live_key_action(map, c, t);
        // Movement + verbs that the pre-fix filter ate.
        assert_eq!(
            fwd(KeyCode::KeyW, Some('w')),
            LiveKeyAction::Forward('w' as i32)
        );
        assert_eq!(
            fwd(KeyCode::KeyA, Some('a')),
            LiveKeyAction::Forward('a' as i32)
        );
        assert_eq!(
            fwd(KeyCode::KeyS, Some('s')),
            LiveKeyAction::Forward('s' as i32)
        );
        assert_eq!(
            fwd(KeyCode::KeyD, Some('d')),
            LiveKeyAction::Forward('d' as i32)
        );
        assert_eq!(
            fwd(KeyCode::KeyB, Some('b')),
            LiveKeyAction::Forward('b' as i32)
        );
        // Menus.
        assert_eq!(
            fwd(KeyCode::KeyI, Some('i')),
            LiveKeyAction::Forward('i' as i32)
        );
        assert_eq!(
            fwd(KeyCode::Escape, None),
            LiveKeyAction::Forward(KEY_ESCAPE)
        );
        // Arrows: no character, the code carries them.
        assert_eq!(
            fwd(KeyCode::ArrowDown, None),
            LiveKeyAction::Forward(KEY_DOWN)
        );
        assert_eq!(
            fwd(KeyCode::ArrowLeft, None),
            LiveKeyAction::Forward(KEY_LEFT)
        );
        // ';' (look) forwards — round 1 keyed it on
        // `event.text`, which winit does not guarantee.
        assert_eq!(
            fwd(KeyCode::Semicolon, Some(';')),
            LiveKeyAction::Forward(';' as i32)
        );
        // Local-only keys in MapInput: Q yaw (Shift+Q = the
        // other way), PgUp/PgDn cutaway. E is NOT local: it
        // is the game's examine key (E-key fix, 2026-11-30 —
        // these two assertions fail on the pre-fix routing).
        assert_eq!(
            fwd(KeyCode::KeyQ, Some('q')),
            LiveKeyAction::CameraYaw(-2.0)
        );
        assert_eq!(fwd(KeyCode::KeyQ, Some('Q')), LiveKeyAction::CameraYaw(2.0));
        assert_eq!(
            fwd(KeyCode::KeyE, Some('e')),
            LiveKeyAction::Forward('e' as i32)
        );
        assert_eq!(
            fwd(KeyCode::KeyE, Some('E')),
            LiveKeyAction::Forward('E' as i32)
        );
        assert_eq!(fwd(KeyCode::PageUp, None), LiveKeyAction::CutawayUp);
        assert_eq!(fwd(KeyCode::PageDown, None), LiveKeyAction::CutawayDown);
        // The round-1 shim still agrees in MapInput mode.
        assert_eq!(
            live_forward_code(KeyCode::KeyW, Some("w")),
            Some('w' as i32)
        );
        assert_eq!(live_forward_code(KeyCode::KeyQ, Some("q")), None);
        assert_eq!(live_forward_code(KeyCode::PageUp, None), None);
    }

    /// First-person plan Phase 0: Q / Shift+Q must YAW the
    /// orbit camera, not zoom it. The routing test above pins
    /// the `CameraYaw` verdict; this pins the applied axis —
    /// the handler used to pass the delta as `orbit()`'s zoom
    /// argument, so Q changed `distance` and left `yaw_deg`
    /// untouched (this test fails on that application).
    #[test]
    fn q_yaws_the_camera_and_does_not_zoom() {
        let mut cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
        cam.yaw_deg = 45.0;
        cam.pitch_deg = 45.0;
        cam.distance = 28.0;
        // Plain Q (CameraYaw(-2)) then Shift+Q (CameraYaw(+2)).
        apply_camera_yaw(&mut cam, -2.0);
        assert_eq!(cam.yaw_deg, 43.0, "Q yaws left");
        assert_eq!(cam.distance, 28.0, "Q must not zoom");
        assert_eq!(cam.pitch_deg, 45.0, "Q must not pitch");
        apply_camera_yaw(&mut cam, 2.0);
        assert_eq!(cam.yaw_deg, 45.0, "Shift+Q yaws back right");
        assert_eq!(cam.distance, 28.0, "Shift+Q must not zoom");
    }

    /// Regression (input round 2, defect 2): while a menu is
    /// open (UiInput), routing must give EVERY key to the
    /// sim — above all `q`, which round 1 yawed the camera
    /// with even as it (didn't) back out of the menu, and
    /// PgUp/PgDn, which are the sim's list-page keys there.
    #[test]
    fn live_key_routing_in_a_menu_gives_every_key_to_the_sim() {
        use ui_share::input::{KEY_ESCAPE, KEY_PAGE_DOWN, KEY_PAGE_UP};
        let ui = proto::UiMode::UiInput;
        assert_eq!(
            live_key_action(ui, KeyCode::KeyQ, Some('q')),
            LiveKeyAction::Forward('q' as i32),
            "q backs out of the menu; it must not yaw the camera"
        );
        assert_eq!(
            live_key_action(ui, KeyCode::KeyE, Some('e')),
            LiveKeyAction::Forward('e' as i32)
        );
        assert_eq!(
            live_key_action(ui, KeyCode::PageUp, None),
            LiveKeyAction::Forward(KEY_PAGE_UP),
            "PgUp pages the sim's list in a menu, not the cutaway"
        );
        assert_eq!(
            live_key_action(ui, KeyCode::PageDown, None),
            LiveKeyAction::Forward(KEY_PAGE_DOWN)
        );
        assert_eq!(
            live_key_action(ui, KeyCode::Escape, None),
            LiveKeyAction::Forward(KEY_ESCAPE),
            "Esc closes the menu (defect 3)"
        );
        assert_eq!(
            live_key_action(ui, KeyCode::KeyJ, Some('j')),
            LiveKeyAction::Forward('j' as i32),
            "menu cursor keys still forward"
        );
    }

    /// Lane M1 (2026-11-30): the NEW menus' keys route like
    /// every other menu's — while any of them is open
    /// (UiInput), the routing is mode-based, so `P` (message
    /// log), `g`/`d`/`D` (selectors), Enter (selector
    /// confirm) and Space (selector mark) all forward to the
    /// sim, and Q/E never reach the camera. In MapInput the
    /// openers forward too (`P`, `g`, `d`, `D`).
    /// E-key fix (2026-11-30, Joey's call): `e` in MapInput
    /// forwards too — it is the sim's examine key (Lane P5:
    /// auto-select / prompt / message, all sim-side).
    /// Before the fix the window kept E as camera yaw in
    /// MapInput, so examine could not be reached from the
    /// live window at all (in-process and socket paths
    /// worked).
    #[test]
    fn live_key_routing_covers_the_m1_menus() {
        use ui_share::input::KEY_ENTER;
        let ui = proto::UiMode::UiInput;
        for (code, ch) in [
            (KeyCode::KeyP, 'P'),
            (KeyCode::KeyG, 'g'),
            (KeyCode::KeyD, 'd'),
            (KeyCode::KeyD, 'D'),
            (KeyCode::Space, ' '),
        ] {
            assert_eq!(
                live_key_action(ui, code, Some(ch)),
                LiveKeyAction::Forward(ch as i32),
                "in a menu, {ch:?} belongs to the sim"
            );
        }
        assert_eq!(
            live_key_action(ui, KeyCode::Enter, None),
            LiveKeyAction::Forward(KEY_ENTER),
            "Enter confirms a selector in a menu"
        );
        assert_eq!(
            live_key_action(ui, KeyCode::KeyE, Some('e')),
            LiveKeyAction::Forward('e' as i32),
            "in a menu, e is the sim's, never camera yaw"
        );
        let map = proto::UiMode::MapInput;
        assert_eq!(
            live_key_action(map, KeyCode::KeyE, Some('e')),
            LiveKeyAction::Forward('e' as i32),
            "on the map, e is the sim's examine key — it is not camera yaw (E-key fix)"
        );
        for (code, ch) in [
            (KeyCode::KeyP, 'P'),
            (KeyCode::KeyG, 'g'),
            (KeyCode::KeyD, 'd'),
        ] {
            assert_eq!(
                live_key_action(map, code, Some(ch)),
                LiveKeyAction::Forward(ch as i32),
                "on the map, {ch:?} forwards to open its menu"
            );
        }
    }

    /// Mouse-camera lane: the rest of the game's keyboard
    /// reaches the sim — F1..F12, Home/End/Delete/Insert,
    /// and the numpad as upstream's distinct KEYPAD_* codes
    /// (KEYPAD_8 pans/moves where the main-row '8' does
    /// not; KEYPAD_ENTER is Enter, already routed). Before
    /// this fix `live_key_action` dropped them all: F-keys
    /// and the navigation keys have no character, and the
    /// numpad keys fell through to the printable-char arm
    /// with `ch == None`.
    #[test]
    fn live_key_routing_forwards_function_navigation_and_numpad_keys() {
        use ui_share::input::{
            KEY_DELETE, KEY_END, KEY_ENTER, KEY_F1, KEY_HOME, KEY_INSERT, KEY_KEYPAD_0,
            KEY_KEYPAD_DIVIDE, KEY_KEYPAD_MINUS, KEY_KEYPAD_MULTIPLY, KEY_KEYPAD_PERIOD,
            KEY_KEYPAD_PLUS,
        };
        let map = proto::UiMode::MapInput;
        let ui = proto::UiMode::UiInput;
        let fwd = |m: proto::UiMode, c: KeyCode| live_key_action(m, c, None);
        // F-keys (no upstream default binding, but the fork
        // resolves KEY_F* when its adapter lands; the sim
        // ignores unknown codes today).
        assert_eq!(fwd(map, KeyCode::F1), LiveKeyAction::Forward(KEY_F1));
        assert_eq!(fwd(map, KeyCode::F12), LiveKeyAction::Forward(KEY_F1 + 11));
        assert_eq!(fwd(ui, KeyCode::F1), LiveKeyAction::Forward(KEY_F1));
        // Navigation keys.
        assert_eq!(fwd(map, KeyCode::Home), LiveKeyAction::Forward(KEY_HOME));
        assert_eq!(fwd(map, KeyCode::End), LiveKeyAction::Forward(KEY_END));
        assert_eq!(
            fwd(map, KeyCode::Delete),
            LiveKeyAction::Forward(KEY_DELETE)
        );
        assert_eq!(
            fwd(map, KeyCode::Insert),
            LiveKeyAction::Forward(KEY_INSERT)
        );
        assert_eq!(
            fwd(ui, KeyCode::Home),
            LiveKeyAction::Forward(KEY_HOME),
            "in a menu, Home is the sim's list key"
        );
        // Numpad digits as distinct KEYPAD_* codes, never
        // the main-row digit chars.
        assert_eq!(
            fwd(map, KeyCode::Numpad8),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 8),
            "numpad 8 is KEYPAD_8, not '8'"
        );
        assert_eq!(
            fwd(map, KeyCode::Numpad0),
            LiveKeyAction::Forward(KEY_KEYPAD_0)
        );
        assert_eq!(
            fwd(map, KeyCode::Numpad5),
            LiveKeyAction::Forward(KEY_KEYPAD_0 + 5)
        );
        // Numpad operators.
        assert_eq!(
            fwd(map, KeyCode::NumpadDivide),
            LiveKeyAction::Forward(KEY_KEYPAD_DIVIDE)
        );
        assert_eq!(
            fwd(map, KeyCode::NumpadMultiply),
            LiveKeyAction::Forward(KEY_KEYPAD_MULTIPLY)
        );
        assert_eq!(
            fwd(map, KeyCode::NumpadSubtract),
            LiveKeyAction::Forward(KEY_KEYPAD_MINUS)
        );
        assert_eq!(
            fwd(map, KeyCode::NumpadAdd),
            LiveKeyAction::Forward(KEY_KEYPAD_PLUS)
        );
        assert_eq!(
            fwd(map, KeyCode::NumpadDecimal),
            LiveKeyAction::Forward(KEY_KEYPAD_PERIOD)
        );
        // NumpadEnter was already Enter.
        assert_eq!(
            fwd(map, KeyCode::NumpadEnter),
            LiveKeyAction::Forward(KEY_ENTER)
        );
        // NumpadComma / NumpadEqual have no upstream
        // binding: unmappable, still ignored.
        assert_eq!(fwd(map, KeyCode::NumpadComma), LiveKeyAction::Ignore);
        assert_eq!(fwd(map, KeyCode::NumpadEqual), LiveKeyAction::Ignore);
    }

    /// Regression (input round 2, defect 1 half): the
    /// character for a printable key comes from the LOGICAL
    /// key, with text only as a fallback — round 1 read
    /// `event.text` alone, which winit does not guarantee
    /// for every key/platform.
    #[test]
    fn key_char_prefers_the_logical_key_over_text() {
        assert_eq!(
            key_char(&Key::Character("j".into()), None),
            Some('j'),
            "a logical character with NO text still names the key"
        );
        assert_eq!(key_char(&Key::Character(";".into()), Some(";")), Some(';'));
        assert_eq!(
            key_char(&Key::Named(winit::keyboard::NamedKey::ArrowDown), None),
            None,
            "named keys have no character (the code path carries them)"
        );
        assert_eq!(
            key_char(&Key::Named(winit::keyboard::NamedKey::Enter), Some("\r")),
            Some('\r'),
            "text is the fallback when the logical key names none"
        );
    }

    /// Regression (input round 2, defects 1+4): a session
    /// publish must be VISIBLE to the App's wake path
    /// without any render happening first. Round 1's App
    /// only ever learned about publishes inside
    /// `sync_frame_args` (called from `render`), and renders
    /// only happened when the pacer was dirty — forwarded
    /// keys never dirtied it — so publishes sat unpresented
    /// until an unrelated OS event forced a redraw. This
    /// test drives `poll_live` (the `about_to_wait` path)
    /// exactly as the event loop does: publish -> poll ->
    /// changed, and the UI mode tracks the publish so the
    /// NEXT key routes by it.
    #[test]
    fn live_poll_surfaces_publishes_and_tracks_the_sim_mode() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let share: engine::client::SharedWireScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let ui_share: engine::client::SharedUiScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: share.clone(),
                ui_share: ui_share.clone(),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        assert!(!app.poll_live(), "nothing published: no wake");
        assert_eq!(app.live_mode, proto::UiMode::MapInput);

        // A UI frame ALONE (no world publish at all) must
        // surface: this is the menu-latency property — the
        // UI lane is seatable independent of the world path.
        *ui_share.lock().expect("ui share lock") = Some(engine::frame::UiPrepared {
            tight: vec![7, 7, 7, 255],
            size: (1, 1),
            mode: proto::UiMode::UiInput,
            terrain_rect: None,
            seq: 7,
            look_cursor: None,
        });
        assert!(app.poll_live(), "a lone UI publish wakes the window");
        assert_eq!(
            app.live_mode,
            proto::UiMode::UiInput,
            "mode tracks the publish before any render seats the frame"
        );
        // And it seats through the ordinary render sync.
        app.sync_frame_args();
        assert_eq!(app.frame_args.ui.as_ref().map(|u| u.seq), Some(7));
        assert!(!app.poll_live(), "seated: no further wake");

        // A fresh wire publish alone also wakes the window
        // (movement results land as wire publishes).
        let snap = proto::SnapshotT::default();
        let wire = engine::wire::WireScene::from_map(
            mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default()),
            &snap,
        );
        *share.lock().expect("share lock") = Some(wire);
        assert!(app.poll_live(), "a wire publish wakes the window");
        app.sync_frame_args();
        assert!(!app.poll_live(), "seated wire scene: no further wake");
    }

    /// fp-review fix 1: the fork's mode-only signal (no
    /// grid frame ever seats, publish off) flips
    /// `live_mode` on its own, clears held WASD on menu
    /// open, releases the pointer-lock desired state,
    /// and a stale prepared grid cannot overwrite it.
    #[test]
    fn live_mode_slot_alone_routes_menus_and_beats_stale_grid() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let ui_share: engine::client::SharedUiScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let ui_mode_share: engine::client::SharedUiMode =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_share: ui_share.clone(),
                ui_mode_share: ui_mode_share.clone(),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        assert_eq!(app.live_mode, proto::UiMode::MapInput);
        // Arm a held WASD chord on the map.
        app.wasd.press(engine::wasd::WasdKey::Forward, false, 0, 0.0);
        assert!(app.wasd.is_active());
        // Menu opens fork-side: mode-only signal, no grid.
        *ui_mode_share.lock().expect("ui mode share lock") =
            Some(proto::UiMode::UiInput);
        assert!(app.poll_live(), "mode change wakes the window");
        assert_eq!(app.live_mode, proto::UiMode::UiInput);
        assert!(!app.wasd.is_active(), "menu open clears held WASD");
        assert!(
            !engine::fp_live::pointer_lock_desired(
                true,
                app.live_mode == proto::UiMode::MapInput,
                true,
                false,
            ),
            "pointer lock releases in a fork menu"
        );
        // A stale prepared grid claiming MapInput seats
        // its pixels but must not resurrect map routing.
        *ui_share.lock().expect("ui share lock") = Some(engine::frame::UiPrepared {
            tight: vec![7, 7, 7, 255],
            size: (1, 1),
            mode: proto::UiMode::MapInput,
            terrain_rect: None,
            seq: 3,
            look_cursor: None,
        });
        app.poll_live();
        app.sync_frame_args();
        assert_eq!(
            app.live_mode,
            proto::UiMode::UiInput,
            "stale grid overwrote the signalled mode"
        );
        // Menu closes: mode-only MapInput restores routing.
        *ui_mode_share.lock().expect("ui mode share lock") =
            Some(proto::UiMode::MapInput);
        assert!(app.poll_live());
        assert_eq!(app.live_mode, proto::UiMode::MapInput);
        assert!(engine::fp_live::pointer_lock_desired(
            true,
            app.live_mode == proto::UiMode::MapInput,
            true,
            false,
        ));
    }

    /// Continuous frames between RPC updates (Joey, 2026-11-30):
    /// a live session must keep presenting frames even when the
    /// sim publishes nothing — `sync_frame_args` feeds wall-clock
    /// time into `fx_time` and the billboard scene (`time_s`), and
    /// the sky cross-fades on push, so a frame gated only on RPC
    /// publishes freezes every animation between turns. The pacer
    /// for a LIVE app must therefore still want a frame after one
    /// has just been presented, with no publish in between; a
    /// non-live (fixture) app keeps the old render-on-change
    /// pacing.
    #[test]
    fn live_app_renders_continuously_between_publishes() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        assert!(app.pacer.should_render(), "first frame always renders");
        app.pacer.rendered();
        assert!(
            app.pacer.should_render(),
            "live: a frame is due even with no RPC publish since the last one"
        );
        app.pacer.rendered();
        assert!(
            app.pacer.should_render(),
            "live: still due after another presented frame, still no publish"
        );

        let fixture = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: None,
        });
        let mut fixture = fixture;
        fixture.pacer.rendered();
        assert!(
            !fixture.pacer.should_render(),
            "non-live fixture keeps render-on-change pacing"
        );
    }

    /// No artificial frame-rate cap on a live window (Joey,
    /// 2026-11-30): continuous frames must be paced by the
    /// display, not by a fixed wake interval — the first
    /// continuous build reused the 16 ms publish poll as its
    /// cadence, which locked a 120/144 Hz display to ~60 fps.
    /// While the window can present, the wake delay is NONE
    /// (the loop polls and the surface's Fifo present mode
    /// throttles presentation to the refresh rate); a fixed
    /// delay remains only as the publish-poll fallback for a
    /// window that cannot present (minimized / no GPU yet),
    /// where it caps nothing because nothing is presented.
    #[test]
    fn live_wake_has_no_frame_rate_cap_while_presenting() {
        assert_eq!(
            live_wake_delay(true),
            None,
            "presenting: no fixed delay — vsync paces frames to the refresh rate"
        );
        assert_eq!(
            live_wake_delay(false),
            Some(LIVE_FALLBACK_POLL_INTERVAL),
            "not presenting: the fallback poll still bounds publish latency"
        );
    }

    /// Regression (Launch-Sim symptom 5, visibility half +
    /// the title stats): a fresh live publish must recentre
    /// the camera on the player and sync the cutaway to
    /// their level — the pre-fix camera sat on the house
    /// centre forever, so even a moving player left the
    /// frame (or was never in it).
    #[test]
    fn live_app_follows_the_player_and_syncs_cutaway() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let share: engine::client::SharedWireScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: share.clone(),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        let publish = |app: &mut App, x: i32, y: i32| {
            let mut snap = proto::SnapshotT::default();
            let mut player = proto::EntityT::default();
            player.id = 1;
            player.sprite_id = Some("player_male".to_string());
            player.pos = Some(proto::Vec3iT { x, y, z: 0 });
            snap.entities = Some(vec![player]);
            let wire = engine::wire::WireScene::from_map(
                mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default()),
                &snap,
            );
            *share.lock().expect("share lock") = Some(wire);
            app.sync_frame_args();
        };
        publish(&mut app, 5, 5);
        assert_eq!(app.camera.target, Vec3::new(5.5, 1.0, -5.5));
        assert_eq!(app.cutaway.player_z, 0);
        publish(&mut app, 5, 9);
        assert_eq!(
            app.camera.target,
            Vec3::new(5.5, 1.0, -9.5),
            "the camera follows the player out of the house"
        );
    }

    /// Mouse-camera lane: a camera pan survives a wire
    /// publish whose player tile did not move — the pre-fix
    /// follow recentred on the player on EVERY fresh publish,
    /// instantly undoing any pan (and any middle-drag pan
    /// with it). The camera recentres only when the player's
    /// tile changes.
    ///
    /// Joey 2026-12-07 correction: the pan ALSO survives
    /// the player moving — the target is the player PLUS
    /// the pan offset, so a move shifts the target by
    /// exactly the player's world delta and the offset is
    /// unchanged. (The first version of this test asserted
    /// the target snapped back onto the player on a move;
    /// that was the bug Joey corrected.)
    #[test]
    fn live_app_pan_survives_player_moves() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let share: engine::client::SharedWireScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: share.clone(),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        let publish = |app: &mut App, x: i32, y: i32| {
            let mut snap = proto::SnapshotT::default();
            let mut player = proto::EntityT::default();
            player.id = 1;
            player.sprite_id = Some("player_male".to_string());
            player.pos = Some(proto::Vec3iT { x, y, z: 0 });
            snap.entities = Some(vec![player]);
            let wire = engine::wire::WireScene::from_map(
                mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default()),
                &snap,
            );
            *share.lock().expect("share lock") = Some(wire);
            app.sync_frame_args();
        };
        publish(&mut app, 5, 5);
        assert_eq!(app.camera.target, Vec3::new(5.5, 1.0, -5.5));
        // Pan the camera off the player, through the real
        // middle-drag path: at yaw 0, right is +x and
        // forward is -z, so this is offset (10, 0, -10).
        app.apply_pan(10.0, 10.0);
        assert_eq!(app.camera.target, Vec3::new(15.5, 1.0, -15.5));
        assert_eq!(app.pan_offset, Vec3::new(10.0, 0.0, -10.0));
        // A fresh publish with the player still on (5, 5)
        // must NOT recentre.
        publish(&mut app, 5, 5);
        assert_eq!(
            app.camera.target,
            Vec3::new(15.5, 1.0, -15.5),
            "a same-tile publish must not undo the pan"
        );
        // The player moves (5, 5) -> (5, 9): the target
        // shifts by exactly the player's world delta
        // (0, 0, -4) — the pan offset (10, 0, -10) is
        // preserved, NOT snapped back onto the player.
        publish(&mut app, 5, 9);
        assert_eq!(
            app.camera.target,
            Vec3::new(15.5, 1.0, -19.5),
            "a player move follows the player but keeps the pan"
        );
        assert_eq!(app.pan_offset, Vec3::new(10.0, 0.0, -10.0));
    }

    /// Mouse-camera lane, Joey 2026-12-07 correction: the
    /// camera follows the player, but the pan does not
    /// change. Pan by a known offset, move the player by a
    /// known delta, and require the target to move by
    /// exactly that delta — twice, and with zero pan the
    /// target still lands exactly on the player.
    #[test]
    fn live_app_follow_keeps_pan_offset() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let share: engine::client::SharedWireScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: share.clone(),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        let publish = |app: &mut App, x: i32, y: i32| {
            let mut snap = proto::SnapshotT::default();
            let mut player = proto::EntityT::default();
            player.id = 1;
            player.sprite_id = Some("player_male".to_string());
            player.pos = Some(proto::Vec3iT { x, y, z: 0 });
            snap.entities = Some(vec![player]);
            let wire = engine::wire::WireScene::from_map(
                mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default()),
                &snap,
            );
            *share.lock().expect("share lock") = Some(wire);
            app.sync_frame_args();
        };
        publish(&mut app, 5, 5);
        assert_eq!(app.camera.target, Vec3::new(5.5, 1.0, -5.5));
        // Pan (10, 0, -4) at yaw 0: right +10, forward +4.
        app.apply_pan(10.0, 4.0);
        assert_eq!(app.camera.target, Vec3::new(15.5, 1.0, -9.5));
        assert_eq!(app.pan_offset, Vec3::new(10.0, 0.0, -4.0));
        // Move one: (5, 5) -> (5, 9), world delta (0, 0, -4).
        let before = app.camera.target;
        publish(&mut app, 5, 9);
        assert_eq!(
            app.camera.target - before,
            Vec3::new(0.0, 0.0, -4.0),
            "the target moves by exactly the player's world delta"
        );
        assert_eq!(app.camera.target, Vec3::new(15.5, 1.0, -13.5));
        assert_eq!(app.pan_offset, Vec3::new(10.0, 0.0, -4.0));
        // Move two: (5, 9) -> (8, 9), world delta (+3, 0, 0).
        let before = app.camera.target;
        publish(&mut app, 8, 9);
        assert_eq!(
            app.camera.target - before,
            Vec3::new(3.0, 0.0, 0.0),
            "the second move preserves the offset again"
        );
        assert_eq!(app.camera.target, Vec3::new(18.5, 1.0, -13.5));
        assert_eq!(app.pan_offset, Vec3::new(10.0, 0.0, -4.0));
        // Zero pan: a fresh app follows exactly onto the
        // player (no regression in plain follow).
        let (tx2, _rx2) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let share2: engine::client::SharedWireScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut plain = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: share2.clone(),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx2,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        let publish2 = |app: &mut App, x: i32, y: i32| {
            let mut snap = proto::SnapshotT::default();
            let mut player = proto::EntityT::default();
            player.id = 1;
            player.sprite_id = Some("player_male".to_string());
            player.pos = Some(proto::Vec3iT { x, y, z: 0 });
            snap.entities = Some(vec![player]);
            let wire = engine::wire::WireScene::from_map(
                mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default()),
                &snap,
            );
            *share2.lock().expect("share lock") = Some(wire);
            app.sync_frame_args();
        };
        publish2(&mut plain, 5, 5);
        publish2(&mut plain, 6, 7);
        assert_eq!(
            plain.camera.target,
            Vec3::new(6.5, 1.0, -7.5),
            "with zero pan the target lands exactly on the player"
        );
    }

    /// Menu-mouse: the wheel sign, pinned. winit positive y
    /// = the content moves down = the user scrolled UP; the
    /// sim's positive wheel delta = the selection moves
    /// DOWN. Scrolling down must move the selection down, so
    /// the conversion negates (see `live_wheel_lines`).
    #[test]
    fn live_wheel_sign_and_conversion() {
        let cell = LIVE_UI_CELL_H_PX;
        // LineDelta: one notch DOWN (winit y = -1) -> +1.
        assert_eq!(
            live_wheel_lines(MouseScrollDelta::LineDelta(0.0, -1.0), 1.0, cell),
            1,
            "one notch down moves the selection down one"
        );
        // One notch UP (winit y = +1) -> -1.
        assert_eq!(
            live_wheel_lines(MouseScrollDelta::LineDelta(0.0, 1.0), 1.0, cell),
            -1,
            "one notch up moves the selection up one"
        );
        // Three notches down -> +3.
        assert_eq!(
            live_wheel_lines(MouseScrollDelta::LineDelta(0.0, -3.0), 1.0, cell),
            3
        );
        assert_eq!(
            live_wheel_lines(MouseScrollDelta::LineDelta(0.0, 0.0), 1.0, cell),
            0
        );
        // PixelDelta at scale 1: one cell of downward travel
        // (negative y = fingers/wheel moving down-content)
        // -> +1 line; two cells up -> -2.
        let px = |y: f64| MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(0.0, y));
        assert_eq!(live_wheel_lines(px(-19.0), 1.0, cell), 1);
        assert_eq!(live_wheel_lines(px(38.0), 1.0, cell), -2);
        // A sub-cell pixel scroll still registers one line.
        assert_eq!(live_wheel_lines(px(-9.0), 1.0, cell), 1);
        // PixelDelta at a 2x viewport (window 2560x1440, UI
        // 1280x720): -38 window px = -19 UI px = one cell.
        assert_eq!(live_wheel_lines(px(-38.0), 2.0, cell), 1);
    }

    /// Mouse-camera lane: the wheel zooms on the map and
    /// still forwards in a menu. Scroll up (winit +y) zooms
    /// IN (distance decreases by one 2.0 step), scroll down
    /// zooms OUT; applying the step repeatedly clamps at
    /// DIST_MIN/DIST_MAX via the camera's own clamping.
    #[test]
    fn live_wheel_zooms_on_the_map_and_forwards_in_menus() {
        let window = ui_share::Size2 { w: 2560, h: 1440 };
        let ui_size = ui_share::Size2 { w: 1280, h: 720 };
        let down = MouseScrollDelta::LineDelta(0.0, -1.0);
        let up = MouseScrollDelta::LineDelta(0.0, 1.0);
        // MapInput: a Zoom, not an Input — down zooms out
        // (+2.0), up zooms in (-2.0).
        assert_eq!(
            live_wheel_input(
                proto::UiMode::MapInput,
                down,
                (200.0, 100.0),
                window,
                ui_size
            ),
            Some(LiveWheelAction::Zoom(2.0)),
            "scroll down on the map zooms out one step"
        );
        assert_eq!(
            live_wheel_input(proto::UiMode::MapInput, up, (200.0, 100.0), window, ui_size),
            Some(LiveWheelAction::Zoom(-2.0)),
            "scroll up on the map zooms in one step"
        );
        // Applying the zoom step repeatedly clamps at the
        // camera's limits.
        let mut cam = OrbitCamera::default();
        for _ in 0..200 {
            if let Some(LiveWheelAction::Zoom(d)) =
                live_wheel_input(proto::UiMode::MapInput, up, (200.0, 100.0), window, ui_size)
            {
                cam.orbit(0.0, 0.0, d);
            }
        }
        assert_eq!(
            cam.distance,
            engine::camera::DIST_MIN,
            "repeated scroll-up clamps at DIST_MIN"
        );
        let mut cam = OrbitCamera::default();
        for _ in 0..200 {
            if let Some(LiveWheelAction::Zoom(d)) = live_wheel_input(
                proto::UiMode::MapInput,
                down,
                (200.0, 100.0),
                window,
                ui_size,
            ) {
                cam.orbit(0.0, 0.0, d);
            }
        }
        assert_eq!(
            cam.distance,
            engine::camera::DIST_MAX,
            "repeated scroll-down clamps at DIST_MAX"
        );
        // UiInput: a Wheel Input, +1 (selection down), at the
        // cursor converted through the 2x viewport — unchanged.
        match live_wheel_input(
            proto::UiMode::UiInput,
            down,
            (200.0, 100.0),
            window,
            ui_size,
        ) {
            Some(LiveWheelAction::Forward(input)) => {
                assert_eq!(input.kind, proto::InputKind::Wheel);
                assert_eq!(input.wheel_delta, 1, "scroll down = selection down");
                assert_eq!((input.mouse_x, input.mouse_y), (100, 50));
            }
            other => panic!("menu wheel must forward to the sim, got {other:?}"),
        }
    }

    /// Mouse-camera lane: the right button forwards as a
    /// MouseButton Input (button 2, balanced press/release)
    /// in display-buffer coordinates, in BOTH modes — the
    /// mode decides what the sim does with it, not whether
    /// the engine sends it.
    #[test]
    fn live_right_button_forwards_in_both_modes() {
        let window = ui_share::Size2 { w: 2560, h: 1440 };
        let ui_size = ui_share::Size2 { w: 1280, h: 720 };
        for mode in [proto::UiMode::MapInput, proto::UiMode::UiInput] {
            let press = live_right_button_action(mode, true, (200.0, 100.0), window, ui_size)
                .expect("right press forwards");
            assert_eq!(press.kind, proto::InputKind::MouseButton);
            assert_eq!(press.button, 2, "right button is button 2");
            assert!(press.pressed);
            assert_eq!((press.mouse_x, press.mouse_y), (100, 50));
            let release = live_right_button_action(mode, false, (200.0, 100.0), window, ui_size)
                .expect("right release forwards");
            assert_eq!(release.button, 2);
            assert!(
                !release.pressed,
                "release is the balanced pair of the press"
            );
            assert_eq!((release.mouse_x, release.mouse_y), (100, 50));
        }
        // A letterboxed click converts to nothing.
        assert_eq!(
            live_right_button_action(
                proto::UiMode::UiInput,
                true,
                (10000.0, 10000.0),
                window,
                ui_size
            ),
            None
        );
    }

    /// Joey 2026-12-14: right clicks must not reach the
    /// ground behind the menu. Routing table: a press on
    /// a HUD window (status/log, any sub-surface) is
    /// consumed — no game input, no tile pick — even with
    /// a menu open above it; a press on a menu panel
    /// forwards (CDDA MOUSE_RIGHT backs out; an inventory
    /// row is handled before this); a press on bare world
    /// forwards exactly as before. The release pairs with
    /// its press: a consumed press swallows its release
    /// wherever it lands, a forwarded press forwards its
    /// release even over the HUD (balanced button state).
    #[test]
    fn right_click_never_falls_through_ui_to_ground() {
        use RightClickRoute::{Consumed, Forward};
        // Press on HUD, no menu: consumed.
        assert_eq!(right_click_route(true, false, true, false), Consumed);
        // Press on HUD behind an open menu (not on the
        // panel): consumed, does not back the menu out.
        assert_eq!(right_click_route(true, false, true, false), Consumed);
        // Press on menu panel (incl. empty panel area,
        // incl. panel overlapping the HUD): forwards —
        // the sim backs out, no ground pick either way.
        assert_eq!(right_click_route(true, false, false, true), Forward);
        assert_eq!(right_click_route(true, false, true, true), Forward);
        // Press on bare world: forwards as before — and
        // only this forwarded MapInput press runs the
        // slice-9 terrain pick that opens the context
        // dropdown; every Consumed route above returns
        // before the pick (handler order), so the
        // dropdown never opens behind HUD/menu.
        assert_eq!(right_click_route(true, false, false, false), Forward);
        // Release pairs with its press.
        assert_eq!(right_click_route(false, true, false, false), Consumed);
        assert_eq!(right_click_route(false, true, true, false), Consumed);
        assert_eq!(right_click_route(false, false, true, false), Forward);
        assert_eq!(right_click_route(false, false, false, false), Forward);
    }

    /// Mouse-camera lane: a middle-drag step pans in the
    /// grab direction — drag right moves the target opposite
    /// the mouse laterally, drag down moves it along the
    /// ground forward axis — at yaw 0 and yaw 90, and the
    /// step grows with distance.
    #[test]
    fn live_middle_drag_pans_in_the_grab_direction() {
        let height = 720.0;
        let mut cam = OrbitCamera::default();
        cam.distance = 28.0;
        let k = OrbitCamera::pan_world_per_pixel(28.0, height);
        // Yaw 0: drag right 10 px -> target -x by 10k;
        // drag down 10 px -> target -z by 10k.
        let step = middle_pan_step(&cam, (100.0, 100.0), (110.0, 100.0), height)
            .expect("a rightward move is a pan step");
        assert!(
            (step.0 - -10.0 * k).abs() < 1e-6,
            "drag right: target moves -right"
        );
        assert_eq!(step.1, 0.0);
        let step = middle_pan_step(&cam, (100.0, 100.0), (100.0, 110.0), height)
            .expect("a downward move is a pan step");
        assert_eq!(step.0, 0.0);
        assert!(
            (step.1 - 10.0 * k).abs() < 1e-6,
            "drag down: target moves +forward"
        );
        // Yaw 90 (right is -z, forward is -x): drag right
        // moves the target +z, drag down moves it -x.
        cam.yaw_deg = 90.0;
        let step = middle_pan_step(&cam, (100.0, 100.0), (110.0, 100.0), height)
            .expect("a rightward move is a pan step");
        assert!((step.0 - -10.0 * k).abs() < 1e-6);
        let mut panned = cam;
        panned.pan(step.0, step.1);
        assert!(
            (panned.target.z - 10.0 * k).abs() < 1e-6,
            "yaw 90: drag right moves +z"
        );
        let step = middle_pan_step(&cam, (100.0, 100.0), (100.0, 110.0), height)
            .expect("a downward move is a pan step");
        let mut panned = cam;
        panned.pan(step.0, step.1);
        assert!(
            (panned.target.x - -10.0 * k).abs() < 1e-6,
            "yaw 90: drag down moves -x"
        );
        // The step grows with distance (zoomed out, one pixel
        // covers more world).
        let mut far = OrbitCamera::default();
        far.distance = 56.0;
        let far_step = middle_pan_step(&far, (100.0, 100.0), (110.0, 100.0), height)
            .expect("a rightward move is a pan step");
        let near = OrbitCamera::default();
        let near_step = middle_pan_step(&near, (100.0, 100.0), (110.0, 100.0), height)
            .expect("a rightward move is a pan step");
        assert!(
            (far_step.0 - 2.0 * near_step.0).abs() < 1e-6,
            "double the distance doubles the pan step"
        );
        // No movement, or no window to scale against: no step.
        assert_eq!(
            middle_pan_step(&cam, (100.0, 100.0), (100.0, 100.0), height),
            None
        );
        assert_eq!(
            middle_pan_step(&cam, (100.0, 100.0), (110.0, 100.0), 0.0),
            None
        );
    }

    /// Mouse-camera lane: the pan anchor is a MapInput-only
    /// gesture — allowed on the map (live or stub), never
    /// while a menu is open.
    #[test]
    fn live_middle_drag_pan_is_map_only() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        assert!(app.pan_allowed(), "MapInput: pan allowed");
        app.live_mode = proto::UiMode::UiInput;
        assert!(!app.pan_allowed(), "UiInput: middle-drag does nothing");
        // The stub fixture's frame is MapInput: pan allowed.
        let stub = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: true,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: None,
        });
        assert!(stub.pan_allowed(), "stub fixture is MapInput: pan allowed");
    }

    /// Menu-mouse: click routing by mode, at a non-1:1
    /// viewport (window 2560x1440 over a 1280x720 UI — every
    /// coordinate halves).
    #[test]
    fn live_click_routes_by_mode_and_converts_coordinates() {
        let window = ui_share::Size2 { w: 2560, h: 1440 };
        let ui_size = ui_share::Size2 { w: 1280, h: 720 };
        let ui = proto::UiMode::UiInput;
        // UiInput, no terrain rect (inventory &c.): forward a
        // MouseButton press in display-buffer coords — and
        // NEVER a camera drag.
        match live_click_action(ui, None, (200.0, 100.0), window, ui_size) {
            LiveClickAction::Forward(input) => {
                assert_eq!(input.kind, proto::InputKind::MouseButton);
                assert_eq!((input.mouse_x, input.mouse_y), (100, 50));
                assert_eq!(input.button, 0);
                assert!(input.pressed);
            }
            other => panic!("menu click must forward to the sim, got {other:?}"),
        }
        // MapInput: today's behaviour — a drag start, nothing
        // forwarded to the sim.
        assert_eq!(
            live_click_action(
                proto::UiMode::MapInput,
                None,
                (200.0, 100.0),
                window,
                ui_size
            ),
            LiveClickAction::DragStart,
            "a map click must not forward to the sim"
        );
        // UiInput WITH a terrain rect (LookAround): a click
        // inside the rect is a terrain pick in UI coords; a
        // click on the panel forwards as a UI click.
        let rect = ui_share::TerrainRect {
            x: 0,
            y: 0,
            w: 853,
            h: 720,
        };
        assert_eq!(
            live_click_action(ui, Some(rect), (200.0, 100.0), window, ui_size),
            LiveClickAction::Pick {
                ui_x: 100,
                ui_y: 50
            },
            "a LookAround terrain click picks"
        );
        match live_click_action(ui, Some(rect), (2000.0, 100.0), window, ui_size) {
            LiveClickAction::Forward(input) => {
                assert_eq!((input.mouse_x, input.mouse_y), (1000, 50));
            }
            other => panic!("a LookAround panel click must forward, got {other:?}"),
        }
    }

    /// Regression (Launch-Sim symptom 4, display half): a UI
    /// frame the session publishes into the shared UI slot
    /// must land in the App's frame args — that slot is the
    /// ONLY route by which a live sim menu (inventory &c.)
    /// can reach the compositor. Before the fix the slot did
    /// not exist: the session validated each UiFrame and
    /// dropped it, and the App composited only its --ui-stub
    /// fixture.
    #[test]
    fn live_app_seats_the_published_ui_frame() {
        let (tx, _rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let share: engine::client::SharedWireScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let ui_share: engine::client::SharedUiScene =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Rt,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share,
                ui_share: ui_share.clone(),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        assert!(app.frame_args.ui.is_none(), "no UI before any publish");
        *ui_share.lock().expect("ui share lock") = Some(engine::frame::UiPrepared {
            tight: vec![7, 7, 7, 255],
            size: (1, 1),
            mode: proto::UiMode::UiInput,
            terrain_rect: None,
            seq: 42,
            look_cursor: Some([5, 5, 0]),
        });
        app.sync_frame_args();
        let ui = app
            .frame_args
            .ui
            .as_ref()
            .expect("the published UI frame is seated for compositing");
        assert_eq!(ui.seq, 42);
        assert_eq!(
            ui.mode,
            proto::UiMode::UiInput,
            "the inventory-mode frame lands"
        );
        // Look cursor (2026-11-30): the seated frame's cursor
        // tile lands in the frame args alongside the UI.
        assert_eq!(
            app.frame_args.look_cursor,
            Some([5, 5, 0]),
            "the published frame's look cursor is seated for drawing"
        );
    }

    /// Video options slice 2 wiring: an Options pick
    /// forwarded by the session is drained by the app,
    /// validated, applied through slice 1's path (stored
    /// settings move; no window on this VM, so `resumed`
    /// would open with them), and the corrected VideoState
    /// echo goes back on the live input channel. A
    /// Borderless pick keeps the stored resolution (D2).
    #[test]
    fn video_pick_drains_applies_and_echoes() {
        let (tx, rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let (video_tx, video_rx) = std::sync::mpsc::channel::<proto::VideoSettingsRequestT>();
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Raster,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch::default(),
            live: Some(LiveWindowLink {
                share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: video_rx,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        let pick = |mode: proto::WindowMode, w: u32, h: u32| {
            let mut req = proto::VideoSettingsRequestT::default();
            req.mode = mode;
            let mut res = proto::VideoResolutionT::default();
            res.width = w;
            res.height = h;
            req.resolution = Some(Box::new(res));
            req
        };
        let echo = |rx: &std::sync::mpsc::Receiver<engine::client::LiveInput>| match rx.try_recv() {
            Ok(engine::client::LiveInput::VideoState(state)) => state,
            other => panic!("expected VideoState echo, got {:?}", other.map(|_| ())),
        };

        video_tx
            .send(pick(proto::WindowMode::Fullscreen, 1920, 1080))
            .expect("send pick");
        app.drain_video_requests();
        assert_eq!(app.video.settings.mode, WindowMode::Fullscreen);
        assert_eq!(app.video.settings.resolution, (1920, 1080));
        let state = echo(&rx);
        assert_eq!(state.mode, proto::WindowMode::Fullscreen);
        let res = state.resolution.expect("echo resolution");
        assert_eq!((res.width, res.height), (1920, 1080));
        // Slice 4: the exclusive change is pending
        // confirmation, countdown running.
        assert!(state.pending_confirm, "exclusive pick pends confirm");
        assert!(
            state.confirm_remaining_ms > 14_000 && state.confirm_remaining_ms <= 15_000,
            "countdown near 15 s: {}",
            state.confirm_remaining_ms
        );
        // No window/monitor on this VM: the list is just
        // the size in use.
        assert_eq!(state.resolutions.expect("echo list").len(), 1);

        // A Borderless pick while pending implicitly
        // reverts the exclusive mode first, then applies
        // (slice 4): no confirm for borderless, and the
        // stored resolution is the confirmed 1280x720
        // (borderless ignores the requested size, D2).
        video_tx
            .send(pick(proto::WindowMode::Borderless, 800, 600))
            .expect("send pick");
        app.drain_video_requests();
        assert_eq!(app.video.settings.mode, WindowMode::Borderless);
        assert_eq!(app.video.settings.resolution, (1280, 720));
        assert!(app.video_pending.is_none(), "borderless pick resolves pending");
        let state = echo(&rx);
        assert_eq!(state.mode, proto::WindowMode::Borderless);
        assert!(!state.pending_confirm);
    }

    /// Fork Modern-UI publish F0 wiring (plan §2.4): a
    /// style/toggle pick forwarded by the session is
    /// drained by the app, applied to the persisted
    /// settings at once, and the authoritative
    /// UiStyleRequest echo goes back on the live input
    /// channel. Defaults before any pick: publish off,
    /// Classic, no overrides.
    #[test]
    fn ui_style_pick_drains_persists_and_echoes() {
        let dir = std::env::temp_dir().join(format!(
            "cdda-voxel-ui-style-test-{}",
            std::process::id()
        ));
        let path = dir.join("settings.json");
        let (tx, rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let (style_tx, style_rx) =
            std::sync::mpsc::channel::<proto::UiStyleRequestT>();
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Raster,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch {
                settings: VideoSettings::default(),
                settings_path: Some(path.clone()),
                cli_overridden: false,
            },
            live: Some(LiveWindowLink {
                share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: std::sync::mpsc::channel().1,
                ui_style_requests: style_rx,
            }),
        });
        assert!(!app.video.settings.ui_publish, "publish defaults off");
        assert_eq!(
            app.video.settings.menu_style,
            engine::video::UiMenuStyle::Classic
        );

        let mut pick = proto::UiStyleRequestT::default();
        pick.ui_publish = true;
        pick.global_style = proto::MenuStyle::Modern;
        let mut over = proto::UiStyleOverrideT::default();
        over.menu_id = Some("inventory".to_string());
        over.style = proto::MenuStyle::Classic;
        pick.overrides = Some(vec![over]);
        style_tx.send(pick).expect("send pick");
        app.drain_ui_style_requests();

        assert!(app.video.settings.ui_publish);
        assert_eq!(
            app.video.settings.menu_style,
            engine::video::UiMenuStyle::Modern
        );
        assert_eq!(
            app.video.settings.menu_style_overrides[0],
            Some(engine::video::UiMenuStyle::Classic)
        );
        // Persisted at once (no keep/revert for style).
        let on_disk = engine::video::load(Some(&path));
        assert!(on_disk.ui_publish, "toggle persists at once");
        assert_eq!(on_disk.menu_style, engine::video::UiMenuStyle::Modern);
        // Authoritative echo back on the input channel.
        match rx.try_recv() {
            Ok(engine::client::LiveInput::UiStyleRequest(req)) => {
                assert_eq!(
                    req.ui_publish,
                    engine::video::ui_publish_effective(true)
                );
                assert_eq!(req.global_style, proto::MenuStyle::Modern);
                let overs = req.overrides.expect("echo overrides");
                assert_eq!(overs.len(), 1);
                assert_eq!(overs[0].menu_id.as_deref(), Some("inventory"));
            }
            other => panic!("expected UiStyleRequest echo, got {:?}", other.map(|_| ())),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Video options slice 4 scenario (fake clock): an
    /// exclusive pick applies but does NOT persist; the
    /// countdown re-echoes per second and auto-reverts at
    /// 15 s restoring settings AND file; Keep persists;
    /// Revert restores immediately; windowed/borderless
    /// picks never pend; a superseding pick implicitly
    /// reverts first; re-picking the pending mode does
    /// not restart the countdown; losing the session
    /// reverts. No window on this VM — apply stores the
    /// settings `resumed` would open with.
    #[test]
    fn video_confirm_keep_revert_timeout_fake_clock() {
        let dir = std::env::temp_dir().join(format!(
            "cdda-voxel-video-confirm-test-{}",
            std::process::id()
        ));
        let path = dir.join("settings.json");
        let confirmed = VideoSettings {
            mode: WindowMode::Windowed,
            resolution: (1280, 720),
            windowed_size: Some((1600, 900)),
            ao: AoMode::RayTraced,
            aa: AaMode::Off,
            wall_cutaway: true,
            live_emitters: false,
            wall_panels: false,
            first_person: false,
            show_held_item: true,
            control_scheme: engine::wasd::ControlScheme::Classic,
            wasd_remaps: engine::wasd::WasdRemaps::default(),
            wasd_chord_window_ms: engine::wasd::WASD_CHORD_WINDOW_DEFAULT_MS,
            ui_publish: false,
            menu_style: engine::video::UiMenuStyle::Classic,
            menu_style_overrides: [None; 3],
        };
        engine::video::save(&path, &confirmed).expect("seed settings file");
        let (tx, rx) = std::sync::mpsc::channel::<engine::client::LiveInput>();
        let (video_tx, video_rx) =
            std::sync::mpsc::channel::<proto::VideoSettingsRequestT>();
        let mut app = App::new(WindowConfig {
            renderer_kind: RendererKind::Raster,
            textures_dir: None,
            effects: None,
            billboards: None,
            ui_stub: false,
            light_hour: None,
            vehicle_fixture: false,
            transient_fixture_ms: None,
            render_scale: 1,
            fine_props: false,
            hdr_mode: engine::hdr::HdrMode::Off,
            paper_white_nits: None,
            hdr_test_pattern: false,
            video_launch: VideoLaunch {
                settings: confirmed,
                settings_path: Some(path.clone()),
                cli_overridden: false,
            },
            live: Some(LiveWindowLink {
                share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                ui_mode_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                menu_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                hud_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                transient_share: std::sync::Arc::new(std::sync::Mutex::new(None)),
                clock_start: std::time::Instant::now(),
                input: tx,
                video_requests: video_rx,
                ui_style_requests: std::sync::mpsc::channel().1,
            }),
        });
        let req = |kind: proto::VideoRequestKind, mode: proto::WindowMode, w: u32, h: u32| {
            let mut req = proto::VideoSettingsRequestT::default();
            req.mode = mode;
            let mut res = proto::VideoResolutionT::default();
            res.width = w;
            res.height = h;
            req.resolution = Some(Box::new(res));
            req.kind = kind;
            req
        };
        let pick = |mode: proto::WindowMode, w: u32, h: u32| {
            req(proto::VideoRequestKind::Pick, mode, w, h)
        };
        let echo = |rx: &std::sync::mpsc::Receiver<engine::client::LiveInput>| {
            match rx.try_recv() {
                Ok(engine::client::LiveInput::VideoState(state)) => state,
                other => panic!("expected VideoState echo, got {:?}", other.map(|_| ())),
            }
        };
        let on_disk = || engine::video::load(Some(&path));

        // Exclusive pick at t=1s: applied, pending, file
        // still holds the confirmed windowed settings.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 1_000);
        assert_eq!(app.video.settings.mode, WindowMode::Fullscreen);
        assert!(app.video_pending.is_some());
        assert_eq!(on_disk(), confirmed, "pending mode never persisted");
        let state = echo(&rx);
        assert!(state.pending_confirm);
        assert_eq!(state.confirm_remaining_ms, 15_000);

        // Countdown tick re-echoes on the second change;
        // no echo within the same second.
        app.tick_video_confirm(1_500);
        assert!(rx.try_recv().is_err(), "same second: no re-echo");
        app.tick_video_confirm(2_000);
        let state = echo(&rx);
        assert!(state.pending_confirm);
        assert_eq!(state.confirm_remaining_ms, 14_000);

        // Re-picking the pending mode does not restart
        // the countdown.
        let deadline = app.video_pending.expect("pending").deadline_ms;
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 3_000);
        assert_eq!(app.video_pending.expect("pending").deadline_ms, deadline);
        let _ = echo(&rx);

        // Timeout at the deadline: settings AND file
        // restored exactly (drag size included).
        app.tick_video_confirm(15_999);
        assert!(app.video_pending.is_some(), "still pending before deadline");
        let _ = echo(&rx); // last-second countdown echo
        app.tick_video_confirm(16_000);
        assert!(app.video_pending.is_none(), "timeout resolves pending");
        assert_eq!(app.video.settings, confirmed, "timeout restores settings");
        assert_eq!(on_disk(), confirmed, "timeout restores file");
        let state = echo(&rx);
        assert_eq!(state.mode, proto::WindowMode::Windowed);
        assert!(!state.pending_confirm);

        // Keep persists the exclusive mode.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 20_000);
        let _ = echo(&rx);
        assert_eq!(on_disk(), confirmed, "still unpersisted before Keep");
        app.handle_video_request(
            req(
                proto::VideoRequestKind::Keep,
                proto::WindowMode::Fullscreen,
                1920,
                1080,
            ),
            21_000,
        );
        assert!(app.video_pending.is_none());
        assert_eq!(on_disk().mode, WindowMode::Fullscreen, "Keep persists");
        assert_eq!(on_disk().resolution, (1920, 1080));
        assert!(!echo(&rx).pending_confirm);

        // Resolution-only change while exclusive pends;
        // Revert restores the kept exclusive mode at once.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1280, 720), 30_000);
        assert!(app.video_pending.is_some(), "exclusive resize pends");
        assert_eq!(on_disk().resolution, (1920, 1080), "resize unpersisted");
        let _ = echo(&rx);
        app.handle_video_request(
            req(
                proto::VideoRequestKind::Revert,
                proto::WindowMode::Fullscreen,
                1280,
                720,
            ),
            31_000,
        );
        assert!(app.video_pending.is_none());
        assert_eq!(app.video.settings.mode, WindowMode::Fullscreen);
        assert_eq!(app.video.settings.resolution, (1920, 1080));
        assert_eq!(on_disk().resolution, (1920, 1080));
        assert!(!echo(&rx).pending_confirm);

        // Windowed and Borderless picks never pend and
        // persist immediately.
        app.handle_video_request(pick(proto::WindowMode::Windowed, 1920, 1080), 32_000);
        assert!(app.video_pending.is_none());
        assert_eq!(on_disk().mode, WindowMode::Windowed);
        let _ = echo(&rx);
        app.handle_video_request(pick(proto::WindowMode::Borderless, 1920, 1080), 33_000);
        assert!(app.video_pending.is_none());
        assert_eq!(on_disk().mode, WindowMode::Borderless);
        let _ = echo(&rx);

        // A superseding pick implicitly reverts first:
        // pending exclusive, then a windowed pick lands
        // windowed with no confirm and persists.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 40_000);
        assert!(app.video_pending.is_some());
        let _ = echo(&rx);
        app.handle_video_request(pick(proto::WindowMode::Windowed, 1280, 720), 41_000);
        assert!(app.video_pending.is_none(), "superseding pick resolves pending");
        assert_eq!(app.video.settings.mode, WindowMode::Windowed);
        assert_eq!(on_disk().mode, WindowMode::Windowed);
        assert!(!echo(&rx).pending_confirm);

        // Losing the session while pending reverts and
        // never persists the exclusive mode.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 50_000);
        assert!(app.video_pending.is_some());
        let _ = echo(&rx);
        drop(video_tx);
        app.drain_video_requests();
        assert!(app.video_pending.is_none(), "disconnect resolves pending");
        assert_eq!(app.video.settings.mode, WindowMode::Windowed);
        assert_eq!(on_disk().mode, WindowMode::Windowed);

        // AO-modes lane: an AO pick applies live, persists
        // at once, echoes, and never pends a confirm.
        let mut ao_pick = pick(proto::WindowMode::Windowed, 1280, 720);
        ao_pick.ao = proto::AoMode::Gtao;
        app.handle_video_request(ao_pick, 60_000);
        assert!(app.video_pending.is_none(), "AO pick never pends");
        assert_eq!(app.video.settings.ao, AoMode::Gtao);
        assert_eq!(app.frame_args.ao_mode, AoMode::Gtao, "AO seated for next frame");
        assert_eq!(on_disk().ao, AoMode::Gtao, "AO pick persists at once");
        assert_eq!(echo(&rx).ao, proto::AoMode::Gtao, "echo confirms AO");

        // An Unspecified AO (old sender) keeps the current
        // AO across a mode pick.
        app.handle_video_request(pick(proto::WindowMode::Borderless, 1280, 720), 61_000);
        assert_eq!(app.video.settings.ao, AoMode::Gtao, "old sender cannot reset AO");
        let _ = echo(&rx);
        app.handle_video_request(pick(proto::WindowMode::Windowed, 1280, 720), 62_000);
        let _ = echo(&rx);

        // AO pick while an exclusive confirm is pending:
        // applies + persists without touching the countdown
        // or leaking the pending mode into the file; the
        // later Revert keeps the new AO.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 70_000);
        assert!(app.video_pending.is_some());
        let _ = echo(&rx);
        let deadline = app.video_pending.expect("pending").deadline_ms;
        let mut ao_pick = pick(proto::WindowMode::Fullscreen, 1920, 1080);
        ao_pick.ao = proto::AoMode::Base;
        app.handle_video_request(ao_pick, 71_000);
        assert_eq!(app.video.settings.ao, AoMode::Base, "AO applies during pending");
        assert_eq!(
            app.video_pending.expect("still pending").deadline_ms,
            deadline,
            "AO pick does not restart the countdown"
        );
        assert_eq!(on_disk().ao, AoMode::Base, "AO persists during pending");
        assert_eq!(
            on_disk().mode,
            WindowMode::Windowed,
            "pending exclusive mode still not in the file"
        );
        let state = echo(&rx);
        assert_eq!(state.ao, proto::AoMode::Base);
        assert!(state.pending_confirm, "confirm still pending in echo");
        app.handle_video_request(
            req(
                proto::VideoRequestKind::Revert,
                proto::WindowMode::Fullscreen,
                1920,
                1080,
            ),
            72_000,
        );
        assert_eq!(app.video.settings.mode, WindowMode::Windowed);
        assert_eq!(app.video.settings.ao, AoMode::Base, "Revert keeps the AO pick");
        assert_eq!(on_disk().ao, AoMode::Base);
        let _ = echo(&rx);

        // TAA lane: an AA pick applies live, persists at
        // once, echoes, and never pends a confirm.
        let mut aa_pick = pick(proto::WindowMode::Windowed, 1280, 720);
        aa_pick.aa = proto::AaMode::Taa;
        app.handle_video_request(aa_pick, 80_000);
        assert!(app.video_pending.is_none(), "AA pick never pends");
        assert_eq!(app.video.settings.aa, AaMode::Taa);
        assert_eq!(app.frame_args.aa_mode, AaMode::Taa, "AA seated for next frame");
        assert_eq!(on_disk().aa, AaMode::Taa, "AA pick persists at once");
        assert_eq!(echo(&rx).aa, proto::AaMode::Taa, "echo confirms AA");

        // An Unspecified AA (old sender) keeps the
        // current AA across a mode pick.
        app.handle_video_request(pick(proto::WindowMode::Borderless, 1280, 720), 81_000);
        assert_eq!(app.video.settings.aa, AaMode::Taa, "old sender cannot reset AA");
        let _ = echo(&rx);
        app.handle_video_request(pick(proto::WindowMode::Windowed, 1280, 720), 82_000);
        let _ = echo(&rx);

        // AA pick while an exclusive confirm is pending:
        // applies + persists without touching the
        // countdown or leaking the pending mode into the
        // file; the later Revert keeps the new AA.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 90_000);
        assert!(app.video_pending.is_some());
        let _ = echo(&rx);
        let deadline = app.video_pending.expect("pending").deadline_ms;
        let mut aa_pick = pick(proto::WindowMode::Fullscreen, 1920, 1080);
        aa_pick.aa = proto::AaMode::Off;
        app.handle_video_request(aa_pick, 91_000);
        assert_eq!(app.video.settings.aa, AaMode::Off, "AA applies during pending");
        assert_eq!(
            app.video_pending.expect("still pending").deadline_ms,
            deadline,
            "AA pick does not restart the countdown"
        );
        assert_eq!(on_disk().aa, AaMode::Off, "AA persists during pending");
        assert_eq!(
            on_disk().mode,
            WindowMode::Windowed,
            "pending exclusive mode still not in the file"
        );
        let state = echo(&rx);
        assert_eq!(state.aa, proto::AaMode::Off);
        assert!(state.pending_confirm, "confirm still pending in echo");
        app.handle_video_request(
            req(
                proto::VideoRequestKind::Revert,
                proto::WindowMode::Fullscreen,
                1920,
                1080,
            ),
            92_000,
        );
        assert_eq!(app.video.settings.mode, WindowMode::Windowed);
        assert_eq!(app.video.settings.aa, AaMode::Off, "Revert keeps the AA pick");
        assert_eq!(on_disk().aa, AaMode::Off);
        let _ = echo(&rx);

        // Live-emitters Options row (2026-12-26): an
        // explicit pick applies live, persists at once,
        // echoes, and never pends a confirm. (The seeded
        // confirmed settings have live_emitters off; every
        // pick above carried Unspecified and kept it off.)
        assert!(!app.video.settings.live_emitters, "old senders kept emitters off");
        let mut emitters_pick = pick(proto::WindowMode::Windowed, 1280, 720);
        emitters_pick.live_emitters = proto::LiveEmittersMode::On;
        app.handle_video_request(emitters_pick, 100_000);
        assert!(app.video_pending.is_none(), "emitters pick never pends");
        assert!(app.video.settings.live_emitters);
        assert!(
            app.frame_args.live_emitters_enabled,
            "emitters seated for next frame (env unset in tests)"
        );
        assert!(on_disk().live_emitters, "emitters pick persists at once");
        assert_eq!(
            echo(&rx).live_emitters,
            proto::LiveEmittersMode::On,
            "echo confirms emitters On"
        );

        // An Unspecified live-emitters field (old sender)
        // keeps the current setting across a mode pick.
        app.handle_video_request(pick(proto::WindowMode::Borderless, 1280, 720), 101_000);
        assert!(
            app.video.settings.live_emitters,
            "old sender cannot reset live emitters"
        );
        let _ = echo(&rx);
        app.handle_video_request(pick(proto::WindowMode::Windowed, 1280, 720), 102_000);
        let _ = echo(&rx);

        // Emitters pick while an exclusive confirm is
        // pending: applies + persists without touching
        // the countdown or leaking the pending mode into
        // the file; the later Revert keeps the pick.
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 110_000);
        assert!(app.video_pending.is_some());
        let _ = echo(&rx);
        let deadline = app.video_pending.expect("pending").deadline_ms;
        let mut emitters_pick = pick(proto::WindowMode::Fullscreen, 1920, 1080);
        emitters_pick.live_emitters = proto::LiveEmittersMode::Off;
        app.handle_video_request(emitters_pick, 111_000);
        assert!(!app.video.settings.live_emitters, "emitters applies during pending");
        assert_eq!(
            app.video_pending.expect("still pending").deadline_ms,
            deadline,
            "emitters pick does not restart the countdown"
        );
        assert!(!on_disk().live_emitters, "emitters persists during pending");
        assert_eq!(
            on_disk().mode,
            WindowMode::Windowed,
            "pending exclusive mode still not in the file"
        );
        let state = echo(&rx);
        assert_eq!(state.live_emitters, proto::LiveEmittersMode::Off);
        assert!(state.pending_confirm, "confirm still pending in echo");
        app.handle_video_request(
            req(
                proto::VideoRequestKind::Revert,
                proto::WindowMode::Fullscreen,
                1920,
                1080,
            ),
            112_000,
        );
        assert_eq!(app.video.settings.mode, WindowMode::Windowed);
        assert!(!app.video.settings.live_emitters, "Revert keeps the emitters pick");
        assert!(!on_disk().live_emitters);
        let _ = echo(&rx);

        // Wall panels row (wall-line menu lane,
        // 2026-12-29): default OFF in the seeded
        // settings, every pick above carried Unspecified
        // and kept it off; an explicit pick applies
        // live, persists at once, echoes, never pends.
        assert!(!app.video.settings.wall_panels, "old senders kept wall panels off");
        assert!(!app.frame_args.wall_panels, "default off seated");
        let mut wall_pick = pick(proto::WindowMode::Windowed, 1280, 720);
        wall_pick.wall_panels = proto::WallPanelsMode::On;
        app.handle_video_request(wall_pick, 120_000);
        assert!(app.video_pending.is_none(), "wall-panels pick never pends");
        assert!(app.video.settings.wall_panels);
        assert!(
            app.frame_args.wall_panels,
            "wall panels seated for next rebuild (env unset in tests)"
        );
        assert!(on_disk().wall_panels, "wall-panels pick persists at once");
        assert_eq!(
            echo(&rx).wall_panels,
            proto::WallPanelsMode::On,
            "echo confirms wall panels On"
        );
        // Old sender cannot reset it; pick during a
        // pending confirm applies + persists and the
        // later Revert keeps it.
        app.handle_video_request(pick(proto::WindowMode::Windowed, 1280, 720), 121_000);
        assert!(app.video.settings.wall_panels, "old sender cannot reset wall panels");
        let _ = echo(&rx);
        app.handle_video_request(pick(proto::WindowMode::Fullscreen, 1920, 1080), 130_000);
        assert!(app.video_pending.is_some());
        let _ = echo(&rx);
        let deadline = app.video_pending.expect("pending").deadline_ms;
        let mut wall_pick = pick(proto::WindowMode::Fullscreen, 1920, 1080);
        wall_pick.wall_panels = proto::WallPanelsMode::Off;
        app.handle_video_request(wall_pick, 131_000);
        assert!(!app.video.settings.wall_panels, "wall panels applies during pending");
        assert!(!app.frame_args.wall_panels, "wall panels unseated during pending");
        assert_eq!(
            app.video_pending.expect("still pending").deadline_ms,
            deadline,
            "wall-panels pick does not restart the countdown"
        );
        assert!(!on_disk().wall_panels, "wall panels persists during pending");
        assert_eq!(on_disk().mode, WindowMode::Windowed, "pending mode not in file");
        let state = echo(&rx);
        assert_eq!(state.wall_panels, proto::WallPanelsMode::Off);
        assert!(state.pending_confirm, "confirm still pending in echo");
        app.handle_video_request(
            req(
                proto::VideoRequestKind::Revert,
                proto::WindowMode::Fullscreen,
                1920,
                1080,
            ),
            132_000,
        );
        assert!(!app.video.settings.wall_panels, "Revert keeps the wall-panels pick");
        assert!(!on_disk().wall_panels);
        let _ = echo(&rx);

        std::fs::remove_dir_all(&dir).ok();
    }
}
