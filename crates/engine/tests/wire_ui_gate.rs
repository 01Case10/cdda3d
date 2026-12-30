//! Wire UI gate (Launch-Sim symptom 4, display half): the
//! live session must PUBLISH the sim's prepared UI frames to
//! the shared slot the windowed app composites — before the
//! fix, the session validated each `UiFrame`, logged it, and
//! discarded it, so no menu could ever appear in the live
//! window even though the sim opened it.
//!
//! Proof, against a real sim-server (street_block) over a
//! real socket: the handshake publishes a MapInput UI frame;
//! sending `i` (inventory) publishes a UiInput frame with a
//! newer seq; KEY_ESCAPE closes it back to MapInput; and a
//! KEY_DOWN code — which the pre-fix byte channel could not
//! even represent — moves the player. The gate fails on
//! pre-fix code by construction (the `ui_share` slot and the
//! key-code channel did not exist), and the App-side seating
//! of the slot is covered by
//! `app_wiring_tests::live_app_seats_the_published_ui_frame`.
//!
//! Round 2 (thread topology): UiFrames are prepared +
//! published by the client's dedicated UI lane thread, and
//! inputs are forwarded by its input lane thread — this
//! gate now also round-trips `;` (LookAround, the key Joey
//! reported as silent): `;` must publish a UiInput frame
//! with NO world publish involved, and Esc must return to
//! MapInput. The App-side independence property (a lone UI
//! publish wakes + seats) is covered by
//! `app_wiring_tests::live_poll_surfaces_publishes_and_tracks_the_sim_mode`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engine::client::{spawn_connect, ConnectConfig, ConnectInput, LiveInput, SharedUiScene};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}

#[test]
fn session_publishes_ui_frames_and_the_inventory_opens() {
    let dir = std::env::temp_dir().join(format!("wire-ui-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let socket = dir.join("sim.sock");

    let server_cfg = sim::server::ServerConfig {
        socket_path: socket.clone(),
        defs_path: Some(defs_path()),
        scene_path: scene_path("street_block"),
        weather: None,
        ui_shm_path: None,
        ui_start: None,
        seed: None,
        record_path: None,
    };
    let server = std::thread::spawn(move || sim::server::run_server(&server_cfg));

    let (tx, rx) = std::sync::mpsc::channel::<LiveInput>();
    let ui_share: SharedUiScene = Arc::new(Mutex::new(None));
    let client = spawn_connect(
        &socket,
        ConnectConfig {
            input: ConnectInput::Channel(rx),
            share: None,
            ui_share: Some(ui_share.clone()),
            menu_share: None,
            hud_share: None,
            transient_share: None,
            clock_start: None,
            captures: None,
            models_dir: None,
            billboards_dir: None,
            video_requests: None,
            ..Default::default()
        },
    );

    let wait_mode = |want: proto::UiMode, what: &str| -> u64 {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(ui) = ui_share.lock().expect("ui share lock").as_ref() {
                if ui.mode == want {
                    return ui.seq;
                }
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(25));
        }
    };

    // Wait for a UiInput frame NEWER than `after` and return
    // its seq + pixels (menu-mouse: the wheel/click rounds
    // below assert on the frame CHANGE — the selection
    // highlight moving rows is the observable cursor move).
    let wait_frame_after = |after: u64, what: &str| -> (u64, Vec<u8>) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(ui) = ui_share.lock().expect("ui share lock").as_ref() {
                if ui.mode == proto::UiMode::UiInput && ui.seq > after {
                    return (ui.seq, ui.tight.clone());
                }
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(25));
        }
    };

    // The handshake's UiFrame publishes in MapInput mode.
    let seq0 = wait_mode(proto::UiMode::MapInput, "the initial MapInput UI frame");
    // Open the inventory: the sim switches to UiInput and the
    // session must publish THAT frame too.
    tx.send(LiveInput::Key(b'i' as i32)).expect("client input channel open");
    let seq1 = wait_mode(proto::UiMode::UiInput, "the inventory (UiInput) UI frame");
    assert!(seq1 > seq0, "inventory frame is newer ({seq1} > {seq0})");

    // Menu-mouse (2026-11-30): the widened lane carries full
    // Inputs, not just key codes. A Wheel Input (+1 = the
    // selection moves DOWN, the sim's convention) must move
    // the inventory cursor: a newer UiInput frame whose
    // pixels differ (the highlight left row 0). Pre-fix this
    // send could not even be expressed — the channel was
    // i32 key codes and the sim never saw a wheel.
    let (_, tight1) = wait_frame_after(seq0, "the inventory frame's pixels");
    tx.send(LiveInput::Input(ui_share::input::wheel_to_input(
        100,
        100,
        1,
        ui_share::input::Modifiers::default(),
    )))
    .expect("client input channel open");
    let (seq1w, tight1w) = wait_frame_after(seq1, "the wheel-scrolled inventory frame");
    assert_ne!(tight1w, tight1, "the wheel moved the selection (frame changed)");

    // A MouseButton Input at row 0's coordinates selects
    // row 0 again: another newer frame, pixels back to the
    // pre-wheel frame. RE-DERIVED for Parity P3: the
    // inventory is an inset window now, so the old
    // full-frame list coordinates (list_top_row/list_left_
    // col of a standalone 1280x720 Ui) land above the
    // window's list area and select nothing. Row 0's
    // coordinates are read off an in-process sim's rendered
    // grid for the same scene AT THE SESSION'S SIZE — the
    // size the shared slot's prepared frame reports (the
    // handshake's HelloAck is 1920x1080, so the server's
    // grid is not the 1280x720 default; the old geometry
    // was forgiving enough to hide that). The row is the
    // one spelling the first carried stack ("rock";
    // street_block carries rock + stick, one Spare parts
    // group in that order).
    let (row0_x, row0_y) = {
        let size = ui_share
            .lock()
            .expect("ui share lock")
            .as_ref()
            .map(|u| u.size)
            .expect("a prepared frame is shared by now");
        let reg = sim::DefRegistry::load(&defs_path()).expect("registry loads");
        let scene = sim::Scene::load_file(&scene_path("street_block")).expect("scene loads");
        let mut probe = sim::World::from_scene(&reg, &scene).expect("world builds");
        probe.apply_resize(&reg, size.0, size.1);
        let mut open = proto::InputT::default();
        open.kind = proto::InputKind::Key;
        open.key_code = 'i' as i32;
        open.pressed = true;
        probe.apply_input(&reg, &open);
        let layout = probe.ui.layout();
        let rows = probe.ui_grid().row_strings();
        let rock_row = rows
            .iter()
            .position(|r| r.contains("rock"))
            .expect("the probe inventory spells the rock row");
        let rock_byte = rows[rock_row].find("rock").expect("rock in its row");
        let rock_col = rows[rock_row][..rock_byte].chars().count();
        (
            (rock_col as u32 * layout.cell_w + 2) as i32,
            (rock_row as u32 * layout.cell_h + 2) as i32,
        )
    };
    tx.send(LiveInput::Input(ui_share::input::mouse_button_to_input(
        row0_x,
        row0_y,
        0,
        true,
        ui_share::input::Modifiers::default(),
    )))
    .expect("client input channel open");
    let (seq1c, tight1c) = wait_frame_after(seq1w, "the click-selected inventory frame");
    assert_eq!(
        tight1c, tight1,
        "clicking row 0 selects row 0 (frame identical to the pre-wheel frame)"
    );

    // Escape closes the menu (a special key code through the
    // channel), and the Down arrow then moves the player —
    // the two key classes the pre-fix window never delivered.
    tx.send(LiveInput::Key(ui_share::input::KEY_ESCAPE))
        .expect("client input channel open");
    let seq2 = wait_mode(proto::UiMode::MapInput, "the menu closed back to MapInput");
    assert!(seq2 > seq1c, "close frame is newer ({seq2} > {seq1c})");
    tx.send(LiveInput::Key(ui_share::input::KEY_DOWN))
        .expect("client input channel open");

    // ';' (look): the sim opens LookAround (UiInput) and the
    // UI lane must publish it — a UI-only change, no world
    // publish involved. Esc closes it back to MapInput.
    // (Wait for the Down turn's MapInput frame to settle
    // first is unnecessary: wait_mode keys on mode, and the
    // look frame's seq must exceed the inventory round's.)
    tx.send(LiveInput::Key(b';' as i32)).expect("client input channel open");
    let seq3 = wait_mode(proto::UiMode::UiInput, "the look (UiInput) UI frame");
    assert!(seq3 > seq2, "look frame is newer ({seq3} > {seq2})");
    // Look-cursor round-trip (2026-11-30): the client's
    // prepared frame must carry the look cursor — on the
    // player tile after ';' (the player moved Down above, so
    // (5, 6, 0)), one tile east after 'l', and cleared after
    // Esc. Before the fix the UiFrame had no cursor fields at
    // all, so the prepared frame could never carry one.
    let wait_cursor = |want: Option<[i32; 3]>, what: &str| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(ui) = ui_share.lock().expect("ui share lock").as_ref() {
                if ui.look_cursor == want {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    wait_cursor(Some([5, 6, 0]), "the look cursor on the player tile");
    tx.send(LiveInput::Key(b'l' as i32))
        .expect("client input channel open");
    wait_cursor(Some([6, 6, 0]), "the look cursor one tile east after 'l'");
    tx.send(LiveInput::Key(ui_share::input::KEY_ESCAPE))
        .expect("client input channel open");
    let seq4 = wait_mode(proto::UiMode::MapInput, "the look closed back to MapInput");
    assert!(seq4 > seq3, "look-close frame is newer ({seq4} > {seq3})");
    wait_cursor(None, "the look cursor cleared after Esc");

    drop(tx); // input close: drain + Shutdown.
    let report = client
        .join()
        .expect("client thread panicked")
        .expect("connect session failed");
    server
        .join()
        .expect("server thread panicked")
        .expect("sim-server exited cleanly");
    // Count history: 5 originally (i + Esc + Down + ; + Esc);
    // look-cursor added 'l' (6); menu-mouse added the wheel +
    // click Inputs above (8) — the widened lane counts every
    // Input message it forwards, keys included.
    assert_eq!(
        report.inputs_sent, 8,
        "i + wheel + click + Esc + Down + ; + l + Esc were forwarded"
    );
    assert_eq!(
        report.player_pos,
        Some([5, 6, 0]),
        "the Down arrow moved the player south"
    );
}

/// Lane M1 (2026-11-30): a NEW menu — the message log (`P`) —
/// opens over the same socket session: the handshake publishes
/// MapInput, `P` publishes a UiInput frame with a newer seq,
/// and Escape returns to MapInput. (The pickup/drop selector
/// execution over the wire is covered in-process by the sim's
/// ui_gate M1 tests plus this session's mode round-trip shape.)
#[test]
fn session_opens_the_message_log_over_the_socket() {
    let dir = std::env::temp_dir().join(format!("wire-ui-gate-m1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let socket = dir.join("sim.sock");

    let server_cfg = sim::server::ServerConfig {
        socket_path: socket.clone(),
        defs_path: Some(defs_path()),
        scene_path: scene_path("street_block"),
        weather: None,
        ui_shm_path: None,
        ui_start: None,
        seed: None,
        record_path: None,
    };
    let server = std::thread::spawn(move || sim::server::run_server(&server_cfg));

    let (tx, rx) = std::sync::mpsc::channel::<LiveInput>();
    let ui_share: SharedUiScene = Arc::new(Mutex::new(None));
    let client = spawn_connect(
        &socket,
        ConnectConfig {
            input: ConnectInput::Channel(rx),
            share: None,
            ui_share: Some(ui_share.clone()),
            menu_share: None,
            hud_share: None,
            transient_share: None,
            clock_start: None,
            captures: None,
            models_dir: None,
            billboards_dir: None,
            video_requests: None,
            ..Default::default()
        },
    );

    let wait_mode = |want: proto::UiMode, what: &str| -> u64 {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(ui) = ui_share.lock().expect("ui share lock").as_ref() {
                if ui.mode == want {
                    return ui.seq;
                }
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(25));
        }
    };

    let seq0 = wait_mode(proto::UiMode::MapInput, "the initial MapInput UI frame");
    tx.send(LiveInput::Key(b'P' as i32)).expect("client input channel open");
    let seq1 = wait_mode(proto::UiMode::UiInput, "the message log (UiInput) frame");
    assert!(seq1 > seq0, "message log frame is newer ({seq1} > {seq0})");
    // The published log frame is a full-frame takeover: no
    // terrain rect rides it.
    {
        let ui = ui_share.lock().expect("ui share lock");
        let ui = ui.as_ref().expect("a published frame");
        assert!(ui.terrain_rect.is_none(), "message log frame carries no terrain rect");
    }
    tx.send(LiveInput::Key(ui_share::input::KEY_ESCAPE))
        .expect("client input channel open");
    let seq2 = wait_mode(proto::UiMode::MapInput, "the log closed back to MapInput");
    assert!(seq2 > seq1, "close frame is newer ({seq2} > {seq1})");

    drop(tx);
    let report = client
        .join()
        .expect("client thread panicked")
        .expect("connect session failed");
    server
        .join()
        .expect("server thread panicked")
        .expect("sim-server exited cleanly");
    assert_eq!(report.inputs_sent, 2, "P + Esc were forwarded");
}
