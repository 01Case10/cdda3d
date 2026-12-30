//! Video options slice 2 scenario gate (plan
//! ~/workspace/your_files/video-options-plan-2026-12-14.md
//! §3): the full wire loop over a real socket — a fake
//! engine seeds `VideoState`, drives Options, picks
//! Borderless then Fullscreen, and the sim must emit
//! `VideoSettingsRequest` for each pick while its rows keep
//! showing the confirmed values until the engine's echo
//! lands. The final echo is CLAMPED (the engine applied a
//! different size than picked), and the rows must visibly
//! correct to the clamped value. The in-process dual-drive
//! half is `t_video_options_rows_both_styles` in
//! menu_equivalence_gate; the engine's validate/apply/echo
//! half is unit-tested in `engine::video` + the App wiring
//! test. Window behaviour itself needs a desktop (slice 5).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use proto::samples::sample_hello_ack;
use proto::{
    decode_message, encode_message, AaMode, AoMode, FrameDecoder, FrameEncoder, InputKind, InputT,
    FirstPersonMode, HeldItemMode, LiveEmittersMode, MenuViewT, WallPanelsMode, MessageT, ShutdownT,
    VideoRequestKind, VideoResolutionT,
    VideoStateT, WindowMode,
};
use sim::{run_server, ServerConfig};

const KEY_ENTER: i32 = 0x1002;
const KEY_RIGHT: i32 = 0x1011;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

/// The fake engine's socket end.
struct Engine {
    stream: UnixStream,
    dec: FrameDecoder,
}

impl Engine {
    fn send(&mut self, msg: &MessageT) {
        let framed = FrameEncoder::encode(&encode_message(msg));
        self.stream.write_all(&framed).expect("engine send");
    }

    fn recv(&mut self) -> MessageT {
        loop {
            if let Some(frame) = self.dec.next_frame().expect("frame decode") {
                return decode_message(&frame).expect("message decode");
            }
            let mut buf = [0u8; 65536];
            let n = self.stream.read(&mut buf).expect("engine recv");
            assert!(n > 0, "sim closed the socket early");
            self.dec.push(&buf[..n]);
        }
    }

    /// Collect messages up to and including the next UiFrame
    /// (one publish).
    fn recv_publish(&mut self) -> Vec<MessageT> {
        let mut msgs = Vec::new();
        loop {
            let msg = self.recv();
            let done = matches!(msg, MessageT::UiFrame(_));
            msgs.push(msg);
            if done {
                return msgs;
            }
        }
    }

    fn key(&mut self, code: i32) -> Vec<MessageT> {
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = code;
        input.pressed = true;
        self.send(&MessageT::Input(Box::new(input)));
        self.recv_publish()
    }
}

fn video_state(mode: WindowMode, res: (u32, u32), refresh: u32) -> VideoStateT {
    let r = |w: u32, h: u32, hz: u32| {
        let mut res = VideoResolutionT::default();
        res.width = w;
        res.height = h;
        res.refresh_millihertz = hz;
        res
    };
    let mut state = VideoStateT::default();
    state.mode = mode;
    state.resolution = Some(Box::new(r(res.0, res.1, refresh)));
    state.resolutions = Some(vec![
        r(2560, 1440, 144_000),
        r(1920, 1080, 144_000),
        r(1600, 900, 60_000),
        r(1280, 720, 60_000),
        r(800, 600, 60_000),
    ]);
    state.native_resolution = Some(Box::new(r(2560, 1440, 144_000)));
    state.ao = AoMode::RayTraced;
    state.aa = AaMode::Off;
    state.live_emitters = LiveEmittersMode::On;
    state.wall_panels = WallPanelsMode::Off;
    state.first_person = FirstPersonMode::Off;
    state.show_held_item = HeldItemMode::On;
    state
}

fn video_state_pending(mode: WindowMode, res: (u32, u32), refresh: u32, ms: u32) -> VideoStateT {
    let mut state = video_state(mode, res, refresh);
    state.pending_confirm = true;
    state.confirm_remaining_ms = ms;
    state
}

fn menu_view(msgs: &[MessageT]) -> &MenuViewT {
    msgs.iter()
        .find_map(|m| match m {
            MessageT::MenuView(v) => Some(&**v),
            _ => None,
        })
        .expect("publish carries a MenuView (Modern Options)")
}

fn row_checked<'a>(view: &'a MenuViewT, id: &str) -> &'a str {
    view.rows
        .as_ref()
        .expect("rows")
        .iter()
        .find(|r| r.id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("row {id} present"))
        .checked_text
        .as_deref()
        .expect("checked_text")
}

fn request(msgs: &[MessageT]) -> Option<(VideoRequestKind, WindowMode, (u32, u32))> {
    msgs.iter().find_map(|m| match m {
        MessageT::VideoSettingsRequest(req) => Some((
            req.kind,
            req.mode,
            req.resolution
                .as_ref()
                .map(|r| (r.width, r.height))
                .unwrap_or((0, 0)),
        )),
        _ => None,
    })
}

fn request_ao(msgs: &[MessageT]) -> Option<AoMode> {
    msgs.iter().find_map(|m| match m {
        MessageT::VideoSettingsRequest(req) => Some(req.ao),
        _ => None,
    })
}

fn request_aa(msgs: &[MessageT]) -> Option<AaMode> {
    msgs.iter().find_map(|m| match m {
        MessageT::VideoSettingsRequest(req) => Some(req.aa),
        _ => None,
    })
}

fn request_live_emitters(msgs: &[MessageT]) -> Option<LiveEmittersMode> {
    msgs.iter().find_map(|m| match m {
        MessageT::VideoSettingsRequest(req) => Some(req.live_emitters),
        _ => None,
    })
}

fn request_wall_panels(msgs: &[MessageT]) -> Option<WallPanelsMode> {
    msgs.iter().find_map(|m| match m {
        MessageT::VideoSettingsRequest(req) => Some(req.wall_panels),
        _ => None,
    })
}

fn request_show_held_item(msgs: &[MessageT]) -> Option<HeldItemMode> {
    msgs.iter().find_map(|m| match m {
        MessageT::VideoSettingsRequest(req) => Some(req.show_held_item),
        _ => None,
    })
}

#[test]
fn options_pick_fullscreen_request_then_clamped_echo_corrects_rows() {
    let socket = std::env::temp_dir().join(format!(
        "cdda-video-slice2-{}-{}.sock",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let config = ServerConfig {
        socket_path: socket.clone(),
        defs_path: Some(defs_path()),
        scene_path: scene_path("parity_lab"),
        weather: None,
        ui_shm_path: None,
        ui_start: Some("main-menu".to_string()),
        seed: None,
        record_path: None,
    };
    let server = std::thread::spawn(move || run_server(&config));

    // Connect (the server binds after building its world).
    let stream = {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            match UnixStream::connect(&socket) {
                Ok(s) => break s,
                Err(e) => {
                    assert!(std::time::Instant::now() < deadline, "connect: {e}");
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("read timeout");
    let mut engine = Engine {
        stream,
        dec: FrameDecoder::new(),
    };

    // Handshake: Hello out, HelloAck in, then TileDefs +
    // Snapshot + the initial UiFrame.
    assert!(matches!(engine.recv(), MessageT::Hello(_)), "Hello first");
    engine.send(&MessageT::HelloAck(Box::new(sample_hello_ack())));
    assert!(matches!(engine.recv(), MessageT::TileDefs(_)), "TileDefs");
    assert!(matches!(engine.recv(), MessageT::Snapshot(_)), "Snapshot");
    let _ = engine.recv_publish();

    // Seed the holder, as the windowed engine does right
    // after the handshake.
    engine.send(&MessageT::VideoState(Box::new(video_state(
        WindowMode::Windowed,
        (1280, 720),
        60_000,
    ))));
    let _ = engine.recv_publish();

    // Main menu -> Settings ('t') -> Options (Enter) ->
    // Modern radio (Enter): the MenuView rows show the
    // seeded video values.
    let _ = engine.key('t' as i32);
    let _ = engine.key(KEY_ENTER);
    let msgs = engine.key(KEY_ENTER);
    let view = menu_view(&msgs);
    assert_eq!(row_checked(view, "video-mode"), "Windowed");
    assert_eq!(row_checked(view, "video-resolution"), "1280x720");
    assert_eq!(row_checked(view, "video-ao"), "Ray-traced");
    assert_eq!(row_checked(view, "video-aa"), "Off");
    assert_eq!(row_checked(view, "video-live-emitters"), "On");
    assert_eq!(row_checked(view, "video-show-held-item"), "On");

    // Cursor to the Window mode row (index 5).
    let mut msgs = Vec::new();
    for _ in 0..5 {
        msgs = engine.key('j' as i32);
    }
    assert_eq!(menu_view(&msgs).cursor, 5, "cursor on Window mode");

    // Pick Borderless: request emitted, rows still show
    // the confirmed Windowed until the echo.
    let msgs = engine.key(KEY_RIGHT);
    assert_eq!(
        request(&msgs),
        Some((VideoRequestKind::Pick, WindowMode::Borderless, (1280, 720))),
        "pick emits VideoSettingsRequest"
    );
    assert_eq!(
        row_checked(menu_view(&msgs), "video-mode"),
        "Windowed",
        "unconfirmed pick is not displayed"
    );

    // Echo Borderless: rows update, resolution shows native.
    engine.send(&MessageT::VideoState(Box::new(video_state(
        WindowMode::Borderless,
        (1280, 720),
        60_000,
    ))));
    let msgs = engine.recv_publish();
    let view = menu_view(&msgs);
    assert_eq!(row_checked(view, "video-mode"), "Borderless");
    assert_eq!(row_checked(view, "video-resolution"), "native 2560x1440");

    // Pick Fullscreen at the stored 1280x720.
    let msgs = engine.key(KEY_RIGHT);
    assert_eq!(
        request(&msgs),
        Some((VideoRequestKind::Pick, WindowMode::Fullscreen, (1280, 720))),
        "fullscreen pick requests the stored resolution"
    );
    assert_eq!(row_checked(menu_view(&msgs), "video-mode"), "Borderless");

    // The engine clamps to the nearest real exclusive mode
    // (1600x900 here): the echo corrects the rows visibly.
    engine.send(&MessageT::VideoState(Box::new(video_state(
        WindowMode::Fullscreen,
        (1600, 900),
        60_000,
    ))));
    let msgs = engine.recv_publish();
    let view = menu_view(&msgs);
    assert_eq!(row_checked(view, "video-mode"), "Fullscreen");
    assert_eq!(
        row_checked(view, "video-resolution"),
        "1600x900 @ 60 Hz",
        "clamped echo corrects the row"
    );

    // Slice 4: the exclusive change is pending
    // confirmation — the echo carries the countdown and
    // the publish shows Keep/Revert rows, cursor on Keep.
    engine.send(&MessageT::VideoState(Box::new(video_state_pending(
        WindowMode::Fullscreen,
        (1600, 900),
        60_000,
        15_000,
    ))));
    let msgs = engine.recv_publish();
    let view = menu_view(&msgs);
    assert_eq!(
        view.rows.as_ref().expect("rows").len(),
        17,
        "confirm rows up"
    );
    assert_eq!(row_checked(view, "video-keep"), "15 s");
    assert_eq!(view.cursor, 15, "cursor focuses Keep");
    let keep_detail = view
        .rows
        .as_ref()
        .expect("rows")
        .iter()
        .find(|r| r.id.as_deref() == Some("video-keep"))
        .expect("keep row")
        .detail
        .as_deref()
        .expect("keep detail");
    assert_eq!(keep_detail, "Keep this display mode? Reverts in 15 s");

    // Enter answers Keep over the wire; rows hold until
    // the resolving echo.
    let msgs = engine.key(KEY_ENTER);
    assert_eq!(
        request(&msgs).map(|(kind, _, _)| kind),
        Some(VideoRequestKind::Keep),
        "Enter on Keep sends kind=Keep"
    );
    assert_eq!(menu_view(&msgs).rows.as_ref().expect("rows").len(), 17);
    engine.send(&MessageT::VideoState(Box::new(video_state(
        WindowMode::Fullscreen,
        (1600, 900),
        60_000,
    ))));
    let msgs = engine.recv_publish();
    assert_eq!(
        menu_view(&msgs).rows.as_ref().expect("rows").len(),
        15,
        "kept echo drops the confirm rows"
    );

    // Pending again: j to Revert, Enter sends kind=Revert.
    engine.send(&MessageT::VideoState(Box::new(video_state_pending(
        WindowMode::Fullscreen,
        (1600, 900),
        60_000,
        15_000,
    ))));
    let _ = engine.recv_publish();
    let _ = engine.key('j' as i32);
    let msgs = engine.key(KEY_ENTER);
    assert_eq!(
        request(&msgs).map(|(kind, _, _)| kind),
        Some(VideoRequestKind::Revert),
        "Enter on Revert sends kind=Revert"
    );

    // AO-modes lane: resolving echo (cursor falls back
    // to Window mode), j j to the Ambient occlusion row,
    // Right picks Base — request carries the current
    // mode/resolution, row holds Ray-traced until the
    // echo confirms Base.
    engine.send(&MessageT::VideoState(Box::new(video_state(
        WindowMode::Fullscreen,
        (1600, 900),
        60_000,
    ))));
    let msgs = engine.recv_publish();
    assert_eq!(menu_view(&msgs).cursor, 5, "cursor back on Window mode");
    let _ = engine.key('j' as i32);
    let msgs = engine.key('j' as i32);
    assert_eq!(menu_view(&msgs).cursor, 7, "cursor on Ambient occlusion");
    let msgs = engine.key(KEY_RIGHT);
    assert_eq!(
        request(&msgs),
        Some((VideoRequestKind::Pick, WindowMode::Fullscreen, (1600, 900))),
        "AO pick carries current mode/resolution"
    );
    assert_eq!(request_ao(&msgs), Some(AoMode::Base), "Right cycles Ray-traced -> Base");
    assert_eq!(
        row_checked(menu_view(&msgs), "video-ao"),
        "Ray-traced",
        "unconfirmed AO pick is not displayed"
    );
    let mut echo = video_state(WindowMode::Fullscreen, (1600, 900), 60_000);
    echo.ao = AoMode::Base;
    engine.send(&MessageT::VideoState(Box::new(echo)));
    let msgs = engine.recv_publish();
    assert_eq!(row_checked(menu_view(&msgs), "video-ao"), "Base", "echo updates AO row");

    // TAA lane: j to the Anti-aliasing row, Right picks
    // TAA — request carries the current mode/resolution
    // and AO, row holds Off until the echo confirms TAA.
    let msgs = engine.key('j' as i32);
    assert_eq!(menu_view(&msgs).cursor, 8, "cursor on Anti-aliasing");
    let msgs = engine.key(KEY_RIGHT);
    assert_eq!(
        request(&msgs),
        Some((VideoRequestKind::Pick, WindowMode::Fullscreen, (1600, 900))),
        "AA pick carries current mode/resolution"
    );
    assert_eq!(request_ao(&msgs), Some(AoMode::Base), "AA pick carries current AO");
    assert_eq!(request_aa(&msgs), Some(AaMode::Taa), "Right toggles Off -> TAA");
    assert_eq!(
        row_checked(menu_view(&msgs), "video-aa"),
        "Off",
        "unconfirmed AA pick is not displayed"
    );
    let mut echo = video_state(WindowMode::Fullscreen, (1600, 900), 60_000);
    echo.ao = AoMode::Base;
    echo.aa = AaMode::Taa;
    engine.send(&MessageT::VideoState(Box::new(echo)));
    let msgs = engine.recv_publish();
    assert_eq!(row_checked(menu_view(&msgs), "video-aa"), "TAA", "echo updates AA row");

    // Live-emitters Options row (2026-12-26): j to the
    // Live light emitters row, Right picks Off — request
    // carries the current mode/resolution, AO and AA, row
    // holds On until the echo confirms Off. Left then
    // toggles back toward On.
    let msgs = engine.key('j' as i32);
    assert_eq!(menu_view(&msgs).cursor, 9, "cursor on Live light emitters");
    let msgs = engine.key(KEY_RIGHT);
    assert_eq!(
        request(&msgs),
        Some((VideoRequestKind::Pick, WindowMode::Fullscreen, (1600, 900))),
        "live-emitters pick carries current mode/resolution"
    );
    assert_eq!(request_ao(&msgs), Some(AoMode::Base), "pick carries current AO");
    assert_eq!(request_aa(&msgs), Some(AaMode::Taa), "pick carries current AA");
    assert_eq!(
        request_live_emitters(&msgs),
        Some(LiveEmittersMode::Off),
        "Right toggles On -> Off"
    );
    assert_eq!(
        row_checked(menu_view(&msgs), "video-live-emitters"),
        "On",
        "unconfirmed live-emitters pick is not displayed"
    );
    let mut echo = video_state(WindowMode::Fullscreen, (1600, 900), 60_000);
    echo.ao = AoMode::Base;
    echo.aa = AaMode::Taa;
    echo.live_emitters = LiveEmittersMode::Off;
    engine.send(&MessageT::VideoState(Box::new(echo)));
    let msgs = engine.recv_publish();
    assert_eq!(
        row_checked(menu_view(&msgs), "video-live-emitters"),
        "Off",
        "echo updates live-emitters row"
    );
    let msgs = engine.key(0x1010); // Left
    assert_eq!(
        request_live_emitters(&msgs),
        Some(LiveEmittersMode::On),
        "Left toggles Off -> On"
    );

    // Wall panels row (wall-line menu lane,
    // 2026-12-29): j to the Wall panels row, Right
    // picks On — request carries the current
    // mode/resolution, AO, AA and live emitters, row
    // holds Off until the echo confirms On. Left then
    // toggles back toward Off.
    let msgs = engine.key('j' as i32);
    assert_eq!(menu_view(&msgs).cursor, 10, "cursor on Wall panels");
    let msgs = engine.key(KEY_RIGHT);
    assert_eq!(
        request(&msgs),
        Some((VideoRequestKind::Pick, WindowMode::Fullscreen, (1600, 900))),
        "wall-panels pick carries current mode/resolution"
    );
    assert_eq!(request_ao(&msgs), Some(AoMode::Base), "pick carries current AO");
    assert_eq!(request_aa(&msgs), Some(AaMode::Taa), "pick carries current AA");
    assert_eq!(
        request_live_emitters(&msgs),
        Some(LiveEmittersMode::Off),
        "pick carries current live emitters"
    );
    assert_eq!(
        request_wall_panels(&msgs),
        Some(WallPanelsMode::On),
        "Right toggles Off -> On"
    );
    assert_eq!(
        row_checked(menu_view(&msgs), "video-wall-panels"),
        "Off",
        "unconfirmed wall-panels pick is not displayed"
    );
    let mut echo = video_state(WindowMode::Fullscreen, (1600, 900), 60_000);
    echo.ao = AoMode::Base;
    echo.aa = AaMode::Taa;
    echo.live_emitters = LiveEmittersMode::Off;
    echo.wall_panels = WallPanelsMode::On;
    engine.send(&MessageT::VideoState(Box::new(echo)));
    let msgs = engine.recv_publish();
    assert_eq!(
        row_checked(menu_view(&msgs), "video-wall-panels"),
        "On",
        "echo updates wall-panels row"
    );
    let msgs = engine.key(0x1010); // Left
    assert_eq!(
        request_wall_panels(&msgs),
        Some(WallPanelsMode::Off),
        "Left toggles On -> Off"
    );

    // Show held item row (held-item plan Version 1
    // item 6): j j past First person to the Show held
    // item row, Right picks Off — request carries the
    // current mode/resolution, AO, AA, live emitters
    // and wall panels, row holds On until the echo
    // confirms Off. Left then toggles back toward On.
    let _ = engine.key('j' as i32);
    let msgs = engine.key('j' as i32);
    assert_eq!(menu_view(&msgs).cursor, 12, "cursor on Show held item");
    let msgs = engine.key(KEY_RIGHT);
    assert_eq!(
        request(&msgs),
        Some((VideoRequestKind::Pick, WindowMode::Fullscreen, (1600, 900))),
        "show-held-item pick carries current mode/resolution"
    );
    assert_eq!(request_ao(&msgs), Some(AoMode::Base), "pick carries current AO");
    assert_eq!(request_aa(&msgs), Some(AaMode::Taa), "pick carries current AA");
    assert_eq!(
        request_live_emitters(&msgs),
        Some(LiveEmittersMode::Off),
        "pick carries current live emitters"
    );
    assert_eq!(
        request_wall_panels(&msgs),
        Some(WallPanelsMode::On),
        "pick carries current wall panels"
    );
    assert_eq!(
        request_show_held_item(&msgs),
        Some(HeldItemMode::Off),
        "Right toggles On -> Off"
    );
    assert_eq!(
        row_checked(menu_view(&msgs), "video-show-held-item"),
        "On",
        "unconfirmed show-held-item pick is not displayed"
    );
    let mut echo = video_state(WindowMode::Fullscreen, (1600, 900), 60_000);
    echo.ao = AoMode::Base;
    echo.aa = AaMode::Taa;
    echo.live_emitters = LiveEmittersMode::Off;
    echo.wall_panels = WallPanelsMode::On;
    echo.show_held_item = HeldItemMode::Off;
    engine.send(&MessageT::VideoState(Box::new(echo)));
    let msgs = engine.recv_publish();
    assert_eq!(
        row_checked(menu_view(&msgs), "video-show-held-item"),
        "Off",
        "echo updates show-held-item row"
    );
    let msgs = engine.key(0x1010); // Left
    assert_eq!(
        request_show_held_item(&msgs),
        Some(HeldItemMode::On),
        "Left toggles Off -> On"
    );

    let mut shutdown = ShutdownT::default();
    shutdown.reason = Some("video scenario done".to_string());
    engine.send(&MessageT::Shutdown(Box::new(shutdown)));
    drop(engine);
    server
        .join()
        .expect("server thread")
        .expect("server exits cleanly");
}
