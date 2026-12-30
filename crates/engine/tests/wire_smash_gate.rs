//! Wire smash / seq-gap gate (Joey's 2026-11-25 live report:
//! "after smashing something input stops working").
//!
//! Root cause pinned by this gate: the sim stamps EVERY
//! stream message with the next seq (Delta, LightUpdate,
//! EnvironmentUpdate, Effects — world.rs: "Seq advances by
//! exactly 1 per message, in flush order"), and a successful
//! smash always queues HitFlash + Sound effects, which ride
//! their own `Effects` message right after the smash's Delta.
//! The client fed only Snapshot/Delta to its `SeqTracker`,
//! so the Effects seq was never counted: the NEXT turn's
//! Delta appeared to skip a seq, the client entered its
//! awaiting-snapshot posture, and — the protocol having no
//! resync request — it discarded every later Delta forever.
//! The world froze while UI frames (own lane, own seq) kept
//! flowing, so the session looked like dead input.
//!
//! Two proofs:
//! 1. `smash_then_move_keeps_the_world_in_sync`: a real
//!    sim-server + real client over a real socket. Walk
//!    north, smash the house table west, walk south twice.
//!    The client's player position must track every move.
//! 2. `dropped_delta_recovers_via_resync`: a frame-level
//!    proxy between the real server and the real client
//!    deliberately drops the 2nd Delta. The client must
//!    detect the gap, ask for a resync (additive
//!    `ResyncRequest`), receive a fresh Snapshot, and end
//!    in sync with the sim — not wedged on the pre-drop
//!    state.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use engine::client::{spawn_connect, ConnectConfig, ConnectInput, LiveInput};
use proto::{decode_message, FrameDecoder, FrameEncoder, MessageT};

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
        scene_path: scene_path("street_block"),
        weather: None,
        ui_shm_path: None,
        ui_start: None,
        seed: None,
        record_path: None,
    };
    std::thread::spawn(move || sim::server::run_server(&server_cfg))
}

fn connect_config(rx: std::sync::mpsc::Receiver<LiveInput>) -> ConnectConfig {
    ConnectConfig {
        input: ConnectInput::Channel(rx),
        share: None,
        ui_share: None,
        menu_share: None,
        hud_share: None,
        transient_share: None,
        clock_start: None,
        captures: None,
        models_dir: None,
        billboards_dir: None,
        video_requests: None,
        ..Default::default()
    }
}

fn send_keys(tx: &std::sync::mpsc::Sender<LiveInput>, keys: &[i32]) {
    for k in keys {
        tx.send(LiveInput::Key(*k)).expect("client input channel open");
        std::thread::sleep(Duration::from_millis(60));
    }
}

#[test]
fn smash_then_move_keeps_the_world_in_sync() {
    let dir = std::env::temp_dir().join(format!("wire-smash-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let socket = dir.join("sim.sock");
    let server = start_server(socket.clone());

    let (tx, rx) = std::sync::mpsc::channel::<LiveInput>();
    let client = spawn_connect(&socket, connect_config(rx));

    // (5,5) -k-> (5,4); 's' arms Bash, 'h' smashes the
    // f_table at (4,4) — a landed smash queues HitFlash +
    // Sound effects, which ride their own seq'd Effects
    // message after the smash Delta. Then -j-> (5,5) -j->
    // (5,6): those two Deltas are the ones the pre-fix
    // client discarded (the second post-smash Delta is the
    // first to observe the Effects seq gap).
    send_keys(&tx, &[b'k' as i32, b's' as i32, b'h' as i32, b'j' as i32, b'j' as i32]);
    std::thread::sleep(Duration::from_millis(500));
    drop(tx);

    let report = client
        .join()
        .expect("client thread panicked")
        .expect("connect session failed");
    server
        .join()
        .expect("server thread panicked")
        .expect("sim-server exited cleanly");
    assert_eq!(report.inputs_sent, 5, "k + s + h + j + j were forwarded");
    assert_eq!(
        report.player_pos,
        Some([5, 6, 0]),
        "post-smash movement must reach the client world (pre-fix it froze at [5, 4, 0])"
    );
}

/// A frame-level relay: client <-> proxy <-> server. The
/// server->client pump drops exactly one Delta (the 2nd)
/// and forwards everything else byte-for-byte; the
/// client->server pump is a raw byte copy (so any client
/// request — including a ResyncRequest — reaches the
/// server unmodified).
fn start_drop_proxy(
    listen: PathBuf,
    upstream: PathBuf,
) -> (std::thread::JoinHandle<()>, Arc<AtomicBool>) {
    let dropped = Arc::new(AtomicBool::new(false));
    let dropped_thread = dropped.clone();
    let handle = std::thread::spawn(move || {
        let listener = UnixListener::bind(&listen).expect("proxy bind");
        let (mut client_side, _) = listener.accept().expect("proxy accept");
        // The sim-server may still be starting (defs load):
        // poll-connect, mirroring the client's own connect.
        let mut server_side = {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                match UnixStream::connect(&upstream) {
                    Ok(s) => break s,
                    Err(e) => {
                        assert!(
                            std::time::Instant::now() < deadline,
                            "proxy connect upstream: {e}"
                        );
                        std::thread::sleep(Duration::from_millis(25));
                    }
                }
            }
        };
        let mut c2s = client_side.try_clone().expect("proxy clone");
        let mut s2c_src = server_side.try_clone().expect("proxy clone");
        let up = std::thread::spawn(move || {
            let mut buf = [0u8; 16384];
            loop {
                match client_side.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = server_side.shutdown(std::net::Shutdown::Write);
                        break;
                    }
                    Ok(n) => {
                        if server_side.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut dec = FrameDecoder::new();
        let mut deltas_seen = 0usize;
        let mut buf = [0u8; 16384];
        loop {
            match s2c_src.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = c2s.shutdown(std::net::Shutdown::Write);
                    break;
                }
                Ok(n) => {
                    dec.push(&buf[..n]);
                    while let Ok(Some(frame)) = dec.next_frame() {
                        let is_second_delta = match decode_message(&frame) {
                            Ok(MessageT::Delta(_)) => {
                                deltas_seen += 1;
                                deltas_seen == 2
                            }
                            _ => false,
                        };
                        if is_second_delta {
                            dropped_thread.store(true, Ordering::Relaxed);
                            continue; // swallowed: the injected gap
                        }
                        if c2s.write_all(&FrameEncoder::encode(&frame)).is_err() {
                            break;
                        }
                    }
                }
            }
        }
        let _ = up.join();
    });
    (handle, dropped)
}

#[test]
fn dropped_delta_recovers_via_resync() {
    let dir = std::env::temp_dir().join(format!("wire-resync-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let server_socket = dir.join("sim.sock");
    let proxy_socket = dir.join("proxy.sock");
    let server = start_server(server_socket.clone());
    let (proxy, dropped) = start_drop_proxy(proxy_socket.clone(), server_socket);

    let (tx, rx) = std::sync::mpsc::channel::<LiveInput>();
    let client = spawn_connect(&proxy_socket, connect_config(rx));

    // (5,5) -l-> (6,5) -l-> (7,5) -l-> (8,5). The proxy
    // drops the (7,5) Delta: the client sees seqs 1,3 and
    // must resync rather than wedge.
    send_keys(&tx, &[b'l' as i32, b'l' as i32, b'l' as i32]);
    // Give the gap + resync round-trip time to land before
    // the session drains (the drain also covers it, but the
    // explicit wait keeps the assertion about the resync,
    // not about drain timing).
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !dropped.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        dropped.load(Ordering::Relaxed),
        "the proxy really dropped a Delta (injection happened)"
    );
    std::thread::sleep(Duration::from_millis(750));
    drop(tx);

    let report = client
        .join()
        .expect("client thread panicked")
        .expect("connect session failed");
    server
        .join()
        .expect("server thread panicked")
        .expect("sim-server exited cleanly");
    let _ = proxy.join();
    assert!(
        report.snapshots >= 2,
        "a fresh Snapshot must arrive after the gap (got {} snapshots)",
        report.snapshots
    );
    assert_eq!(
        report.player_pos,
        Some([8, 5, 0]),
        "after resync the client world must match the sim (pre-fix it wedged at [6, 5, 0])"
    );
}
