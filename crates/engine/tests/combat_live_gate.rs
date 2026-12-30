//! Combat effects, slice 4 (live loop): a real sim-server session
//! over a real socket publishes its melee scratch to the shared
//! transient slot, so the windowed frame loop can seat it.
//!
//! The m2_yard zombie chases the waiting player from (9,10,0) and
//! attacks when adjacent; the attack's `MeleeSlash` (zombie ->
//! player, 180 ms) rides the turn's `Effects` message, and the
//! client must publish it — not just observe the seq (the
//! pre-slice-4 client did exactly that: counted the effects and
//! threw them away, so no live scratch could ever render).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engine::client::{
    spawn_connect, ConnectConfig, ConnectInput, LiveInput, SharedTransients, SharedWireScene,
};
use proto::EffectKind;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}

fn start_server(socket: PathBuf) -> std::thread::JoinHandle<proto::Result<()>> {
    let server_cfg = sim::server::ServerConfig {
        socket_path: socket,
        defs_path: Some(defs_path()),
        scene_path: scene_path("m2_yard"),
        weather: None,
        ui_shm_path: None,
        ui_start: None,
        seed: None,
        record_path: None,
    };
    std::thread::spawn(move || sim::server::run_server(&server_cfg))
}

fn send_keys(tx: &std::sync::mpsc::Sender<LiveInput>, keys: &[i32]) {
    for k in keys {
        tx.send(LiveInput::Key(*k)).expect("client input channel open");
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn chebyshev(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

#[test]
fn live_melee_scratch_publishes_to_transient_share() {
    let dir = std::env::temp_dir().join(format!("combat-live-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let socket = dir.join("sim.sock");
    let server = start_server(socket.clone());

    let (tx, rx) = std::sync::mpsc::channel::<LiveInput>();
    let share: SharedWireScene = Arc::new(Mutex::new(None));
    let transient_share: SharedTransients = Arc::new(Mutex::new(None));
    let client = spawn_connect(
        &socket,
        ConnectConfig {
            input: ConnectInput::Channel(rx),
            share: Some(share.clone()),
            ui_share: None,
            menu_share: None,
            hud_share: None,
            transient_share: Some(transient_share.clone()),
            clock_start: None,
            captures: None,
            models_dir: None,
            billboards_dir: None,
            video_requests: None,
            ..Default::default()
        },
    );

    // The player never moves (only '.' waits), so the victim tile
    // is pinned to the scene's player start (5,10,0). The zombie
    // closes one tile per wait turn and attacks when adjacent —
    // poll the transient slot after each wait for its scratch.
    let player = [5.0f32, 10.0, 0.0];
    let mut found: Option<(String, [f32; 3], [f32; 3], u32)> = None;
    for _ in 0..20 {
        send_keys(&tx, &[b'.' as i32]);
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(snap) = transient_share.lock().expect("transient share lock").as_ref() {
                for e in &snap.emitters {
                    if e.kind == EffectKind::MeleeSlash {
                        found = Some((
                            format!("{:?}", e.family),
                            e.from,
                            e.to,
                            e.duration_ms,
                        ));
                        break;
                    }
                }
            }
            if found.is_some() {
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    drop(tx);
    let report = client
        .join()
        .expect("client thread panicked")
        .expect("connect session failed");
    server
        .join()
        .expect("server thread panicked")
        .expect("sim-server exited cleanly");

    let (family, from, to, duration_ms) = found.expect("no MeleeSlash ever published (zombie never attacked, or the client dropped the Effects)");
    assert_eq!(family, "MeleeScratch", "published scratch must resolve to the scratch family");
    assert_eq!(to, player, "scratch victim is the waiting player");
    assert_eq!(
        chebyshev(from, to),
        1.0,
        "scratch attacker is adjacent to the player (from={from:?})"
    );
    assert_eq!(duration_ms, 180, "scratch duration is the D7 default");
    assert_eq!(
        report.player_pos,
        Some([5, 10, 0]),
        "the world still tracks the player while effects flow"
    );
}
