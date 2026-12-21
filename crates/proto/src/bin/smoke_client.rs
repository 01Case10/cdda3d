//! smoke-client: live-IPC smoke probe for the real CDDA fork.
//!
//! Connects to the fork's `--frontend ipc` socket (retrying until it
//! appears), handshakes, then logs every message type it receives.
//! Once a Snapshot carrying the avatar entity (id 1) arrives, it
//! sends movement keys as IPC `Input` events — the real frontend
//! path — and asserts the avatar position changes across the
//! resulting Delta/Snapshot stream.
//!
//! The fork's heartbeat times a handshaken peer out after 3 s of
//! silence, so this client Pings every 500 ms and answers Pings
//! with Pongs for the whole session (chargen/worldgen included).
//!
//! Usage: smoke-client <socket-path> [--timeout-secs N]
//!        [--moves KEYS] [--min-moved N]
//! Exit 0 = TileDefs + Snapshot seen and >= min-moved successful
//! moves; exit 1 otherwise, with the reason on the RESULT line.

use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use uds_windows::UnixStream;
use std::time::{Duration, Instant};

use proto::samples::sample_hello_ack;
use proto::{
    check_handshake, decode_message, encode_message, FrameDecoder, FrameEncoder, InputKind,
    InputT, MessageT, PingT, PongT,
};

fn send(stream: &mut UnixStream, msg: &MessageT) -> std::io::Result<()> {
    let framed = FrameEncoder::encode(&encode_message(msg));
    stream.write_all(&framed)
}

fn key_input(key: char) -> MessageT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = key as i32;
    input.button = -1;
    input.pressed = true;
    MessageT::Input(Box::new(input))
}

type Pos = (i32, i32, i32);

fn avatar_pos(entities: &Option<Vec<proto::EntityT>>) -> Option<Pos> {
    entities
        .as_ref()?
        .iter()
        .find(|e| e.id == 1)
        .and_then(|e| e.pos.as_ref().map(|p| (p.x, p.y, p.z)))
}

struct State {
    hello: bool,
    tiledefs: Option<usize>,
    snapshots: u64,
    deltas: u64,
    other: u64,
    avatar: Option<Pos>,
    start: Option<Pos>,
    moved: u64,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| {
        eprintln!("usage: smoke-client <socket-path> [--timeout-secs N] [--moves KEYS] [--min-moved N]");
        std::process::exit(2);
    });
    let mut timeout_secs = 600u64;
    let mut moves = "lljjhhkklljj".to_string();
    let mut min_moved = 3u64;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--timeout-secs" => {
                timeout_secs = args[i + 1].parse().expect("--timeout-secs N");
                i += 2;
            }
            "--moves" => {
                moves = args[i + 1].clone();
                i += 2;
            }
            "--min-moved" => {
                min_moved = args[i + 1].parse().expect("--min-moved N");
                i += 2;
            }
            other => {
                eprintln!("unknown arg {other}");
                std::process::exit(2);
            }
        }
    }

    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(timeout_secs);
    let el = |t0: Instant| t0.elapsed().as_secs_f64();

    // Connect, retrying: the driver starts us before/during chargen,
    // the socket appears when the frontend enables.
    let mut stream = loop {
        match UnixStream::connect(&path) {
            Ok(s) => break s,
            Err(e) => {
                if Instant::now() > deadline {
                    println!("RESULT FAIL connect: {e}");
                    std::process::exit(1);
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    };
    println!("[{:7.2}s] CONNECTED {path}", el(t0));
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();

    let mut dec = FrameDecoder::new();
    let mut st = State {
        hello: false,
        tiledefs: None,
        snapshots: 0,
        deltas: 0,
        other: 0,
        avatar: None,
        start: None,
        moved: 0,
    };
    let mut last_ping = Instant::now() - Duration::from_secs(1);
    let mut nonce = 0u64;
    // Movement phase state: keys left to try, current key awaiting
    // a position change, and when we give up on it.
    let mut move_keys: std::collections::VecDeque<char> = moves.chars().collect();
    let mut pending: Option<(char, Pos, Instant)> = None;
    let mut buf = [0u8; 65536];

    loop {
        if Instant::now() > deadline {
            println!(
                "RESULT FAIL timeout hello={} tiledefs={:?} snapshots={} deltas={} avatar={:?} moved={}",
                st.hello, st.tiledefs, st.snapshots, st.deltas, st.avatar, st.moved
            );
            std::process::exit(1);
        }
        // Heartbeat: fork drops a handshaken peer after 3 s silence.
        if st.hello && last_ping.elapsed() >= Duration::from_millis(500) {
            nonce += 1;
            let mut ping = PingT::default();
            ping.nonce = nonce;
            ping.sent_ms = t0.elapsed().as_millis() as u64;
            if send(&mut stream, &MessageT::Ping(Box::new(ping))).is_err() {
                println!("RESULT FAIL ping write (peer gone)");
                std::process::exit(1);
            }
            last_ping = Instant::now();
        }
        // Movement: send next key once in-world and not awaiting one.
        if st.start.is_some() && pending.is_none() {
            if st.moved >= min_moved {
                println!(
                    "RESULT PASS tiledefs={:?} snapshots={} deltas={} other={} start={:?} end={:?} moved={}",
                    st.tiledefs, st.snapshots, st.deltas, st.other, st.start, st.avatar, st.moved
                );
                std::process::exit(0);
            }
            match move_keys.pop_front() {
                Some(key) => {
                    let from = st.avatar.unwrap();
                    if send(&mut stream, &key_input(key)).is_err() {
                        println!("RESULT FAIL input write (peer gone)");
                        std::process::exit(1);
                    }
                    println!("[{:7.2}s] MOVE send {key:?} from {from:?}", el(t0));
                    pending = Some((key, from, Instant::now() + Duration::from_secs(8)));
                }
                None => {
                    println!(
                        "RESULT FAIL moves exhausted moved={} start={:?} end={:?}",
                        st.moved, st.start, st.avatar
                    );
                    std::process::exit(1);
                }
            }
        }
        if let Some((key, from, give_up)) = pending {
            if Instant::now() > give_up {
                println!(
                    "[{:7.2}s] MOVE {key:?} no position change from {from:?} in 8s",
                    el(t0)
                );
                pending = None;
            }
        }

        match stream.read(&mut buf) {
            Ok(0) => {
                println!(
                    "RESULT FAIL peer closed hello={} tiledefs={:?} snapshots={} deltas={} moved={}",
                    st.hello, st.tiledefs, st.snapshots, st.deltas, st.moved
                );
                std::process::exit(1);
            }
            Ok(n) => dec.push(&buf[..n]),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => {
                println!("RESULT FAIL read: {e}");
                std::process::exit(1);
            }
        }
        loop {
            let frame = match dec.next_frame() {
                Ok(Some(f)) => f,
                Ok(None) => break,
                Err(e) => {
                    println!("RESULT FAIL framing: {e:?}");
                    std::process::exit(1);
                }
            };
            let msg = match decode_message(&frame) {
                Ok(m) => m,
                Err(e) => {
                    println!("RESULT FAIL decode: {e:?}");
                    std::process::exit(1);
                }
            };
            match &msg {
                MessageT::Hello(h) => {
                    if let Err(e) = check_handshake(h.protocol_version) {
                        println!("RESULT FAIL handshake: {e:?}");
                        std::process::exit(1);
                    }
                    println!(
                        "[{:7.2}s] HELLO game={:?} tileset={:?} proto={}",
                        el(t0),
                        h.game_version,
                        h.tileset_id,
                        h.protocol_version
                    );
                    send(
                        &mut stream,
                        &MessageT::HelloAck(Box::new(sample_hello_ack())),
                    )
                    .expect("send HelloAck");
                    st.hello = true;
                }
                MessageT::TileDefs(td) => {
                    let n = td.defs.as_ref().map_or(0, |d| d.len());
                    println!("[{:7.2}s] TILEDEFS {n} defs", el(t0));
                    st.tiledefs = Some(n);
                }
                MessageT::Snapshot(s) => {
                    st.snapshots += 1;
                    let pos = avatar_pos(&s.entities);
                    println!(
                        "[{:7.2}s] SNAPSHOT seq={} epoch={} blocks={} entities={} avatar={pos:?}",
                        el(t0),
                        s.seq,
                        s.epoch,
                        s.blocks.as_ref().map_or(0, |b| b.len()),
                        s.entities.as_ref().map_or(0, |e| e.len())
                    );
                    if pos.is_some() {
                        note_avatar(&mut st, &mut pending, pos.unwrap(), t0);
                    }
                }
                MessageT::Delta(d) => {
                    st.deltas += 1;
                    let pos = avatar_pos(&d.entity_updates);
                    println!(
                        "[{:7.2}s] DELTA seq={} tile_changes={} entity_updates={} avatar={pos:?}",
                        el(t0),
                        d.seq,
                        d.tile_changes.as_ref().map_or(0, |t| t.len()),
                        d.entity_updates.as_ref().map_or(0, |e| e.len())
                    );
                    if pos.is_some() {
                        note_avatar(&mut st, &mut pending, pos.unwrap(), t0);
                    }
                }
                MessageT::Ping(p) => {
                    let mut pong = PongT::default();
                    pong.nonce = p.nonce;
                    pong.sent_ms = t0.elapsed().as_millis() as u64;
                    let _ = send(&mut stream, &MessageT::Pong(Box::new(pong)));
                }
                MessageT::Shutdown(s) => {
                    println!(
                        "[{:7.2}s] SHUTDOWN reason={:?}",
                        el(t0),
                        s.reason
                    );
                    println!(
                        "RESULT FAIL shutdown before pass moved={} snapshots={}",
                        st.moved, st.snapshots
                    );
                    std::process::exit(1);
                }
                _other => {
                    st.other += 1;
                }
            }
        }
    }
}

fn note_avatar(
    st: &mut State,
    pending: &mut Option<(char, Pos, Instant)>,
    pos: Pos,
    t0: Instant,
) {
    if st.start.is_none() {
        st.start = Some(pos);
        println!(
            "[{:7.2}s] AVATAR start {pos:?} (in-world)",
            t0.elapsed().as_secs_f64()
        );
    }
    if let Some((key, from, _)) = *pending {
        if pos != from {
            // A map shift rebases bubble coordinates (epoch resync
            // Snapshot): the avatar "jumps" many tiles without
            // moving. Only a 1-tile step counts as a move; a jump
            // re-anchors the pending key at the new position.
            let step = (pos.0 - from.0).abs().max((pos.1 - from.1).abs());
            if step == 1 && pos.2 == from.2 {
                st.moved += 1;
                println!(
                    "[{:7.2}s] MOVE {key:?} {from:?} -> {pos:?} (moved={})",
                    t0.elapsed().as_secs_f64(),
                    st.moved
                );
                *pending = None;
            } else {
                println!(
                    "[{:7.2}s] RESYNC avatar {from:?} -> {pos:?} (map shift, not a move)",
                    t0.elapsed().as_secs_f64()
                );
                *pending = Some((key, pos, Instant::now() + Duration::from_secs(8)));
            }
        }
    }
    st.avatar = Some(pos);
}
