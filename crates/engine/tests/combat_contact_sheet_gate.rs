//! Combat effects, slice 6 (sign-off contact sheet): textured
//! captures of REAL sim emission, both renderers.
//!
//! Each panel drives a real sim-server session over a real socket
//! (the slice-4 live-loop pattern) and collects the real `Effects`
//! message the sim emits for that shot — real from/to tiles, real
//! D7 durations — then seats those effects at a chosen instant
//! through the session's own `LiveWorld::capture_args` (the slice-4
//! live loop, not a hand-built scene) over the textured wire world
//! (voxelizer textures dir + the tileset's own sprite atlas, so the
//! player/zombie billboards are real tileset sprites, never invented
//! art). Nothing here invents an emitter: a hand-built
//! `TransientScene` appears only in the horde perf fixture, which
//! is labelled synthetic and is not a showcase panel.
//!
//! Panels (11 x 2 renderers = 22 frames):
//!   melee from N/E/S/W + diagonal (zombie attacks the waiting player)
//!   bullet short (1 tile) / long (12 tiles, range cap, precise-aimed) / miss (empty tile)
//!   throw a rock at a zombie
//!   muzzle flash at fire (+30 ms) + impact flash at hit
//!   (70 ms after arrival) — two instants of one shot: the
//!   muzzle (60 ms) is gone before the bullet arrives, and
//!   the hit flash is delayed by the flight time (slice-6
//!   `delay_ms`), so at +30 ms the muzzle panel shows no hit
//!   flash at all.
//!
//! Per-panel gates (failing-first pins): the seated scene carries
//! the expected effect kind/family at the expected tiles with the
//! expected D7 duration, and the rendered frame differs from its
//! no-effects twin by a bounded fraction (effects add pixels, they
//! must not move the world) with a bright-pixel increase. The sheet
//! itself is judged by Joey, not by a pixel gate — the bounds are
//! loose on purpose.
//!
//! Output: `$CONTACT_SHEET_DIR` or
//! `~/workspace/your_files/combat-effects-contact-sheet-2026-12-07/`
//! (never /tmp — attachments must live under ~/workspace). Each
//! panel writes its PNGs plus a manifest fragment
//! (`manifest-<stem>.json`); the stitch script
//! `crates/engine/tests/stitch_contact_sheet.py` assembles the
//! labelled sheet from the fragments.
//!
//! GPU halves are adapter-conditional in the established pattern:
//! on NoAdapter they print a loud banner and skip — never a
//! silent pass. lavapipe counts as an adapter. RT frames are slow
//! on lavapipe (slice 4: ~4-5 s per 320x180 frame); panels are
//! 640x360 — the first panel run measures it, and the total stays
//! well under 10 minutes.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engine::capture::{run_capture, CaptureArgs, CaptureError, RendererKind};
use engine::client::{
    spawn_connect, ConnectConfig, ConnectInput, LiveInput, LiveWorld, SharedTransients,
    SharedUiScene, SharedWireScene,
};
use proto::EffectKind;
use transient::{EffectFamily, Emitter, TransientSystem};

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Serializes session DRIVES (server start + key sends + drain)
/// across the tests in this file. Slice-6 finding: 13 sessions
/// driving in parallel on this VM's 1.5 shared CPUs starve each
/// other — a sim-server can take >15 s to reach its socket while
/// 12 siblings load defs, the client's 15 s poll-connect deadline
/// expires, the client thread ends, and the drive fails (dropped
/// input channel / never-published wire scene / no attack). The
/// drives are the slow part; renders already serialize on the
/// GPU lock. This is a harness constraint, not a product change:
/// the 15 s connect deadline itself is untouched.
static SESSION_LOCK: Mutex<()> = Mutex::new(());

fn session_lock() -> std::sync::MutexGuard<'static, ()> {
    SESSION_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn loud_skip(what: &str) {
    eprintln!("SKIP {what}: no wgpu adapter available");
    println!("SKIP {what}: no wgpu adapter available");
}

const SIZE: (u32, u32) = (640, 360);
const KEY_ENTER: i32 = 0x1002;

const PLAYER: [i32; 3] = [5, 10, 0];

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn ultica_dir() -> PathBuf {
    // The voxelizer output lives in the MAIN checkout, not in
    // this worktree: assets/ is generated output, so the worktree
    // has no assets/ dir at all (a relative
    // CARGO_MANIFEST_DIR join silently resolves to a missing
    // dir, and the capture then fails loading materials.json).
    // Resolve it absolutely from HOME, and fail loudly if it is
    // absent — a missing atlas must never silently render flat.
    let home = std::env::var("HOME").expect("HOME");
    let dir = PathBuf::from(home).join("workspace/cdda-voxel/assets/ultica_run1");
    assert!(
        dir.join("sprites.json").exists() && dir.join("materials.json").exists(),
        "ultica textures dir missing at {} (sprites.json + materials.json expected)",
        dir.display()
    );
    dir
}

fn m2_yard_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sim/scenes/m2_yard.toml")
}

fn out_dir() -> PathBuf {
    if let Ok(d) = std::env::var("CONTACT_SHEET_DIR") {
        let dir = PathBuf::from(d);
        std::fs::create_dir_all(&dir).expect("contact sheet dir");
        return dir;
    }
    let home = std::env::var("HOME").expect("HOME");
    let dir = PathBuf::from(home)
        .join("workspace/your_files/combat-effects-contact-sheet-2026-12-07");
    std::fs::create_dir_all(&dir).expect("contact sheet dir");
    dir
}

/// A melee scene variant: m2_yard with the one zombie spawned at
/// `spawn` instead of (9,10,0). Written to a temp file (like
/// wire_gi_gate's midnight rewrite) — no new files in the repo.
fn melee_scene(spawn: [i32; 3], tag: &str) -> PathBuf {
    let src = std::fs::read_to_string(m2_yard_path()).expect("m2_yard reads");
    assert!(
        src.contains("pos = [9, 10, 0]"),
        "m2_yard zombie spawn line moved; update the rewrite"
    );
    let variant = src.replacen(
        "pos = [9, 10, 0]",
        &format!("pos = [{}, {}, {}]", spawn[0], spawn[1], spawn[2]),
        1,
    );
    let dir = std::env::temp_dir()
        .join(format!("combat-sheet-{}-scenes", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scene temp dir");
    let path = dir.join(format!("melee_{tag}.toml"));
    std::fs::write(&path, variant).expect("melee scene written");
    path
}

/// A horde scene: m2_yard with 40 zombies in a ring around the
/// player (radius 3..8), for the horde-turn frame-time fixture.
/// Perf fixture only — not a showcase panel.
fn horde_scene() -> PathBuf {
    let src = std::fs::read_to_string(m2_yard_path()).expect("m2_yard reads");
    let mut spawns = String::new();
    let mut placed = 0;
    for r in 3i32..=8 {
        for dx in -r..=r {
            for dy in -r..=r {
                if dx.abs().max(dy.abs()) != r {
                    continue;
                }
                let (x, y) = (PLAYER[0] + dx, PLAYER[1] + dy);
                if !(0..24).contains(&x) || !(0..24).contains(&y) {
                    continue;
                }
                spawns.push_str(&format!(
                    "\n[[spawn]]\ntype = \"mon_zombie\"\npos = [{x}, {y}, 0]\nhp_frac = 255\nfacing = \"NONE\"\n"
                ));
                placed += 1;
                if placed >= 40 {
                    break;
                }
            }
            if placed >= 40 {
                break;
            }
        }
        if placed >= 40 {
            break;
        }
    }
    assert_eq!(placed, 40, "horde scene places 40 zombies");
    // Drop the stock zombie spawn block and append the ring:
    // the stock block is the only mon_zombie spawn in the file.
    let stock = "[[spawn]]\ntype = \"mon_zombie\"\npos = [9, 10, 0]\nhp_frac = 255\nfacing = \"NONE\"\n";
    let variant = src.replacen(stock, "", 1);
    let variant = format!("{variant}{spawns}");
    let dir = std::env::temp_dir()
        .join(format!("combat-sheet-{}-scenes", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scene temp dir");
    let path = dir.join("horde.toml");
    std::fs::write(&path, variant).expect("horde scene written");
    path
}

struct Session {
    tx: std::sync::mpsc::Sender<LiveInput>,
    transient_share: SharedTransients,
    wire_share: SharedWireScene,
    ui_share: SharedUiScene,
    client: std::thread::JoinHandle<Result<engine::client::ConnectReport, String>>,
    server: std::thread::JoinHandle<proto::Result<()>>,
}

fn start_session(scene_file: PathBuf, tag: &str) -> Session {
    let dir = std::env::temp_dir().join(format!("combat-sheet-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let socket = dir.join("sim.sock");
    let server_cfg = sim::server::ServerConfig {
        socket_path: socket.clone(),
        defs_path: Some(defs_path()),
        scene_path: scene_file,
        weather: None,
        ui_shm_path: None,
        ui_start: None,
        seed: None,
        record_path: None,
    };
    let t0 = Instant::now();
    let server = std::thread::spawn(move || sim::server::run_server(&server_cfg));
    let (tx, rx) = std::sync::mpsc::channel::<LiveInput>();
    let share: SharedWireScene = Arc::new(Mutex::new(None));
    let transient_share: SharedTransients = Arc::new(Mutex::new(None));
    // The aim sync (below) reads the prepared UI frame's look
    // cursor, so the session must publish it — the gate used
    // to pass ui_share: None and could only watch the UI lane's
    // stdout prints. Publishing is one mutex write per frame.
    let ui_share: SharedUiScene = Arc::new(Mutex::new(None));
    let ultica = ultica_dir();
    let client = spawn_connect(
        &socket,
        ConnectConfig {
            input: ConnectInput::Channel(rx),
            share: Some(share.clone()),
            ui_share: Some(ui_share.clone()),
            menu_share: None,
            hud_share: None,
            transient_share: Some(transient_share.clone()),
            clock_start: None,
            captures: None,
            models_dir: Some(ultica.clone()),
            billboards_dir: Some(ultica),
            video_requests: None,
            ..Default::default()
        },
    );
    // The established run_session pattern (wire_gi_gate): wait for
    // the first publish before driving. Keys sent before the
    // session is live sit in the channel, but the drive's waits
    // must not start until the world is actually there — the
    // fire/throw drives were timing out on a share that had not
    // published yet.
    let deadline = Instant::now() + Duration::from_secs(60);
    while share.lock().expect("wire share lock").is_none() {
        assert!(
            Instant::now() < deadline,
            "start_session {tag}: session never published a wire scene (socket {})",
            socket.display()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!(
        "start_session {tag}: first publish after {:.1}s",
        t0.elapsed().as_secs_f64()
    );
    Session {
        tx,
        transient_share,
        wire_share: share,
        ui_share,
        client,
        server,
    }
}

/// End the session (input close: drain + Shutdown) and return the
/// final live state — the world the captures render, plus the
/// transient system holding the shot's real emitters.
fn end_session(sess: Session) -> LiveWorld {
    drop(sess.tx);
    let report = sess
        .client
        .join()
        .expect("client thread panicked")
        .expect("connect session failed");
    sess.server
        .join()
        .expect("server thread panicked")
        .expect("sim-server exited cleanly");
    report.live
}

fn send_keys(tx: &std::sync::mpsc::Sender<LiveInput>, keys: &[i32]) {
    for k in keys {
        tx.send(LiveInput::Key(*k)).expect("client input channel open");
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn send_text(tx: &std::sync::mpsc::Sender<LiveInput>, s: &str) {
    for c in s.chars() {
        send_keys(tx, &[c as i32]);
    }
}

/// Move the targeting/look cursor from the player's tile to
/// `target` with vi-keys (UiInput: no turns pass, nothing in
/// the world moves) — the m2_gate `aim` helper, over the socket.
fn aim(tx: &std::sync::mpsc::Sender<LiveInput>, target: [i32; 3]) {
    let (dx, dy) = (target[0] - PLAYER[0], target[1] - PLAYER[1]);
    for _ in 0..dx.max(0) {
        send_keys(tx, &[b'l' as i32]);
    }
    for _ in 0..(-dx).max(0) {
        send_keys(tx, &[b'h' as i32]);
    }
    for _ in 0..dy.max(0) {
        send_keys(tx, &[b'j' as i32]);
    }
    for _ in 0..(-dy).max(0) {
        send_keys(tx, &[b'k' as i32]);
    }
}

/// Pick an item stack by filter in the open selector: '/' then
/// the text then one Enter (the m2_gate `pick_via_filter` flow).
fn pick_via_filter(tx: &std::sync::mpsc::Sender<LiveInput>, filter: &str) {
    send_keys(tx, &[b'/' as i32]);
    send_text(tx, filter);
    send_keys(tx, &[KEY_ENTER]);
}

fn wait_emitter(
    share: &SharedTransients,
    pred: impl Fn(&Emitter) -> bool,
    secs: u64,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if let Some(snap) = share.lock().expect("transient share lock").as_ref() {
            if snap.emitters.iter().any(&pred) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The aim sync (slice-6 flake fix): wait until the sim's
/// published look cursor reaches `target`, and return the last
/// cursor seen (None when no frame arrived at all).
///
/// Why this exists: the drive sends aim keys at a fixed 120 ms
/// pace, but each key costs the sim a full 1920x1080 UI frame
/// publish (render + rasterise + checksum + 8 MB shm write +
/// fsync) plus the client's prepare — ~0.3 s/key when quiet,
/// ~1.2 s/key under serial-run load on this 1.5-CPU VM. The
/// drive therefore builds a backlog of unprocessed keys, and
/// `wait_emitter`'s fixed 10 s budget starts when Enter is
/// SENT, not when it is PROCESSED: under load the backlog
/// drain (~13 s for 'f' + 12 aim keys) outruns the budget and
/// the test fails with "no projectile published" before the
/// sim ever sees Enter (run C: 9 of 12 aim keys logged, the
/// 10s wait expired with Enter still queued). The look cursor
/// is the precise proof of processing — it moves one tile per
/// aim key and can only reach the target once every aim key
/// has been applied — so Enter is sent to a drained queue and
/// the 10 s wait is ample again. The 60 s bound is a true
/// failure detector now (aim broken / sim stuck), not the
/// pacing mechanism. Monotone aim never overshoots, so the
/// cursor reaching the target is stable, not transient.
fn wait_look_cursor(
    share: &SharedUiScene,
    target: [i32; 3],
    secs: u64,
) -> Option<[i32; 3]> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut last: Option<[i32; 3]> = None;
    while Instant::now() < deadline {
        if let Some(prepared) = share.lock().expect("ui share lock").as_ref() {
            last = prepared.look_cursor;
            if last == Some(target) {
                return last;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    last
}

/// The zombie's current tile from the published wire scene
/// (the player never moves during these drives, but the zombie
/// closes in on every turn — read it fresh, as the m2 gates do).
fn wait_zombie_pos(share: &SharedWireScene, secs: u64) -> Option<[i32; 3]> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if let Some(w) = share.lock().expect("wire share lock").as_ref() {
            if let Some(z) = w.entities.iter().find(|e| e.sprite_id == "mon_zombie") {
                return Some(z.pos);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// The zombie's tile AFTER it has moved off `from` — the
/// post-turn publish, not the connect snapshot. `wait_zombie_pos`
/// returns the first pos it sees, which can be the stale connect
/// snapshot (zombie still at spawn) when the turn's flush has
/// not published yet; the fire drive reads the zombie's position
/// after the wield turn, so it must wait for the move. (Slice-6
/// finding: the muzzle/impact drives read the stale (9,10,0)
/// and aimed at an empty tile.)
fn wait_zombie_moved(share: &SharedWireScene, from: [i32; 3], secs: u64) -> Option<[i32; 3]> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if let Some(p) = wait_zombie_pos(share, 1) {
            if p != from {
                return Some(p);
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

fn emitter_of(live: &LiveWorld, pred: impl Fn(&Emitter) -> bool, what: &str) -> Emitter {
    live.transient_scene()
        .emitters
        .into_iter()
        .find(pred)
        .unwrap_or_else(|| panic!("no {what} emitter in the live transient system"))
}

fn chebyshev(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

fn tile_f(v: [f32; 3]) -> [i32; 3] {
    [v[0] as i32, v[1] as i32, v[2] as i32]
}

// ---------------------------------------------------------------------
// Drivers: real sim emission per shot
// ---------------------------------------------------------------------

/// Melee: the zombie spawns at `spawn`, chases the waiting player
/// and attacks. Returns the live world + the real MeleeSlash.
fn drive_melee(spawn: [i32; 3], tag: &str) -> (LiveWorld, Emitter) {
    let _session_guard = session_lock();
    let scene = melee_scene(spawn, tag);
    let sess = start_session(scene, &format!("melee-{tag}"));
    let mut found = false;
    for _ in 0..12 {
        send_keys(&sess.tx, &[b'.' as i32]);
        if wait_emitter(
            &sess.transient_share,
            |e| e.kind == EffectKind::MeleeSlash,
            5,
        ) {
            found = true;
            break;
        }
    }
    assert!(found, "melee-{tag}: zombie never attacked within 12 waits");
    let live = end_session(sess);
    let e = emitter_of(&live, |e| e.kind == EffectKind::MeleeSlash, "MeleeSlash");
    (live, e)
}

/// Fire: wield the Glock (one turn — the zombie closes in, so its
/// position is read fresh), 'f' for targeting, aim, Enter.
/// `target`: `Some(tile)` aims at a fixed tile; `None` aims at the
/// zombie's fresh position (a hit). `precise` fires with 'p'
/// (PRECISE_SHOT) instead of Enter: since Classic-menus slice 9
/// an unaimed shot rolls dispersion uniform in [0, MAX_RECOIL]
/// arcmin (sim::aim, CDDA ranged/dispersion parity), so at the
/// 12-tile range cap an unaimed round misses the aimed tile by
/// tiles (hit chance ~10%) — the long panel's 12-tile tracer to
/// the aimed tile only exists for an aimed shot. Precise aim
/// steadies recoil to the sight floor (44 arcmin at PER 8), so
/// missed_by <= 12*tan(44') ~= 0.15 tiles < 1 and the round
/// impacts the aimed tile for every seed. Returns the live
/// world, the real bullet + muzzle emitters, and the aimed tile.
fn drive_fire(
    target: Option<[i32; 3]>,
    tag: &str,
    precise: bool,
) -> (LiveWorld, Emitter, Emitter, [i32; 3]) {
    let _session_guard = session_lock();
    let sess = start_session(m2_yard_path(), &format!("fire-{tag}"));
    send_keys(&sess.tx, &[b'w' as i32]);
    pick_via_filter(&sess.tx, "glock");
    // The wield turn moves the zombie off its spawn — wait for
    // the post-turn publish, not the connect snapshot. Which tile
    // it steps to is the sim's business (greedy Chebyshev chase,
    // diagonals first in DIRS order — from (9,10,0) that is
    // (8,9,0), not (8,10,0)); the drive aims at wherever it
    // actually is, and the caller asserts against that tile.
    let zpos = wait_zombie_moved(&sess.wire_share, [9, 10, 0], 30)
        .expect("fire: zombie never moved after the wield turn");
    let aim_at = target.unwrap_or(zpos);
    send_keys(&sess.tx, &[b'f' as i32]);
    aim(&sess.tx, aim_at);
    // Aim sync (see wait_look_cursor): Enter must not be sent
    // while aim keys are still queued behind the sim's frame
    // publishes — the cursor reaching the target proves every
    // aim key was applied.
    let cursor = wait_look_cursor(&sess.ui_share, aim_at, 60);
    assert_eq!(
        cursor,
        Some(aim_at),
        "fire-{tag}: aim cursor never reached {aim_at:?} (last seen {cursor:?})"
    );
    if precise {
        send_keys(&sess.tx, &[b'p' as i32]);
    } else {
        send_keys(&sess.tx, &[KEY_ENTER]);
    }
    assert!(
        wait_emitter(
            &sess.transient_share,
            |e| e.kind == EffectKind::Projectile,
            // A precise shot spends 6 aim turns (each a world
            // flush + UI publish) before firing; the unaimed
            // budget starts at a drained queue and stays 10 s.
            if precise { 60 } else { 10 },
        ),
        "fire-{tag}: no projectile published after the shot"
    );
    let live = end_session(sess);
    let bullet = emitter_of(
        &live,
        |e| e.kind == EffectKind::Projectile && e.family == EffectFamily::Bullet,
        "bullet",
    );
    let muzzle = emitter_of(
        &live,
        |e| e.family == EffectFamily::MuzzleFlash,
        "muzzle_flash",
    );
    // The shot's target tile is the aimed tile.
    assert_eq!(
        tile_f(bullet.to),
        aim_at,
        "fire-{tag}: the bullet must end at the aimed tile"
    );
    (live, bullet, muzzle, aim_at)
}

/// Throw: 't', pick the rock, aim at the zombie's fresh position,
/// Enter. Returns the live world + the real thrown emitter.
fn drive_throw(tag: &str) -> (LiveWorld, Emitter) {
    let _session_guard = session_lock();
    let sess = start_session(m2_yard_path(), &format!("throw-{tag}"));
    let zpos = wait_zombie_pos(&sess.wire_share, 15).expect("throw: zombie on the wire share");
    send_keys(&sess.tx, &[b't' as i32]);
    pick_via_filter(&sess.tx, "rock");
    aim(&sess.tx, zpos);
    // Aim sync (see wait_look_cursor): same backlog race as the
    // fire drive — Enter only once the cursor proves the aim
    // keys were applied.
    let cursor = wait_look_cursor(&sess.ui_share, zpos, 60);
    assert_eq!(
        cursor,
        Some(zpos),
        "throw-{tag}: aim cursor never reached {zpos:?} (last seen {cursor:?})"
    );
    send_keys(&sess.tx, &[KEY_ENTER]);
    assert!(
        wait_emitter(
            &sess.transient_share,
            |e| e.family == EffectFamily::Thrown,
            10,
        ),
        "throw-{tag}: no thrown projectile published after the throw"
    );
    let live = end_session(sess);
    let e = emitter_of(&live, |e| e.family == EffectFamily::Thrown, "thrown");
    assert_eq!(
        tile_f(e.to),
        zpos,
        "throw: the rock must end at the zombie's tile"
    );
    (live, e)
}

// ---------------------------------------------------------------------
// Rendering: one panel (raster + RT) + twins
// ---------------------------------------------------------------------

fn lum(p: &image::Rgba<u8>) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// Pixels brighter than the twin by more than `margin` — the
/// effect ADDED light, whatever the effect's own brightness.
/// The absolute bright-pixel count is the wrong metric for dim
/// effects: a thrown rock (strength 0.4, beige) peaks at lum
/// ~191 and adds ~100 pixels at margin 20, while a white-hot
/// scratch core clears 200 easily. The margin count guards
/// against a missing effect (0) for every family.
fn brighter_count(a: &image::RgbaImage, b: &image::RgbaImage, margin: f32) -> usize {
    a.pixels()
        .zip(b.pixels())
        .filter(|(x, y)| lum(x) - lum(y) > margin)
        .count()
}

fn diff_fraction(a: &image::RgbaImage, b: &image::RgbaImage) -> f32 {
    assert_eq!(a.dimensions(), b.dimensions());
    let n = (a.width() * a.height()) as usize;
    let d = a.pixels().zip(b.pixels()).filter(|(x, y)| x.0 != y.0).count();
    d as f32 / n as f32
}

/// Render one capture; `None` = no adapter (loud skip).
fn capture(args: &CaptureArgs) -> Option<image::RgbaImage> {
    match run_capture(args) {
        Ok(_) => Some(image::open(&args.out).expect("capture png").to_rgba8()),
        Err(CaptureError::NoAdapter) => None,
        Err(e) => panic!("capture failed: {e}"),
    }
}

/// The panel's two PNGs. The fields are the deliverable record
/// (the manifest fragment carries them for the stitch script);
/// the tests only assert the render succeeded.
#[allow(dead_code)]
struct PanelOut {
    raster: PathBuf,
    rt: PathBuf,
}

/// Render one panel in both renderers at `seat_ms` (session-clock
/// ms) over the live world, plus a no-effects twin per renderer
/// (RT twin only when `rt_twin` — RT is the slow half). Asserts
/// the loose pixel bounds: effects add pixels, they must not move
/// the world, and the bright core must add bright pixels. Returns
/// the panel PNG paths. Also writes the manifest fragment for the
/// stitch script.
#[allow(clippy::too_many_arguments)]
fn render_panel(
    live: &mut LiveWorld,
    seat_ms: u64,
    cam: (f32, f32),
    distance: f32,
    stem: &str,
    label: &str,
    rt_twin: bool,
) -> Option<PanelOut> {
    let _guard = gpu_lock();
    let dir = out_dir();
    let mut paths: Vec<(RendererKind, PathBuf)> = Vec::new();
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let tag = match renderer {
            RendererKind::Raster => "raster",
            RendererKind::Rt => "rt",
        };
        let t0 = Instant::now();
        let out = dir.join(format!("{stem}-{tag}.png"));
        let mut args = live
            .capture_args(&out, SIZE, seat_ms)
            .expect("live state captures");
        args.textures = Some(ultica_dir());
        args.fx_fields = false;
        args.fx_post = false;
        args.effects_defs = None;
        args.camera_target = cam;
        args.distance = distance;
        args.yaw_deg = 45.0;
        args.pitch_deg = 45.0;
        args.renderer = renderer;
        let Some(img) = capture(&args) else {
            loud_skip(&format!("panel {stem}-{tag}"));
            return None;
        };
        let render_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!("panel {stem}-{tag}: rendered in {render_ms:.0} ms");
        // No-effects twin: the same world, transients unseated.
        if renderer == RendererKind::Raster || rt_twin {
            let twin_out = dir.join(format!("{stem}-{tag}-no-fx.png"));
            let mut twin = args.clone();
            twin.transients = None;
            twin.out = twin_out;
            let Some(twin_img) = capture(&twin) else {
                loud_skip(&format!("panel {stem}-{tag} twin"));
                return None;
            };
            let changed = diff_fraction(&img, &twin_img);
            // Floor 0.0002, not the capture gate's 0.001: a single
            // thin effect is small — a melee scratch is ~0.0008
            // of a 640x360 frame, a mid-flight tracer ~0.0005
            // (its 1-tile quad is ~115 px). The floor guards
            // against a MISSING effect (changed 0.0), not against
            // smallness — legibility is judged by eye, per panel.
            // The bright-core assertion below is the stronger
            // guard that the effect actually drew.
            assert!(
                changed > 0.0002,
                "{stem}-{tag}: effects must add pixels (changed {changed:.4})"
            );
            assert!(
                changed < 0.15,
                "{stem}-{tag}: effects must not move the world (changed {changed:.4})"
            );
            let brighter = brighter_count(&img, &twin_img, 20.0);
            assert!(
                brighter > 20,
                "{stem}-{tag}: the effect must add light over the twin ({brighter} px brighter by >20)"
            );
            println!(
                "panel {stem}-{tag}: twin diff {changed:.4}, brighter-than-twin {brighter}"
            );
        }
        paths.push((renderer, out));
    }
    let raster = paths
        .iter()
        .find(|(r, _)| matches!(r, RendererKind::Raster))
        .unwrap()
        .1
        .clone();
    let rt = paths
        .iter()
        .find(|(r, _)| matches!(r, RendererKind::Rt))
        .unwrap()
        .1
        .clone();
    let fragment = format!(
        "{{\"stem\": \"{stem}\", \"label\": \"{label}\", \"raster\": \"{}\", \"rt\": \"{}\"}}\n",
        raster.file_name().unwrap().to_string_lossy(),
        rt.file_name().unwrap().to_string_lossy(),
    );
    std::fs::write(dir.join(format!("manifest-{stem}.json")), fragment)
        .expect("manifest fragment written");
    Some(PanelOut { raster, rt })
}

/// Camera on a tile centre, slice-4 framing (distance 14).
fn tile_cam(t: [i32; 3]) -> (f32, f32) {
    (t[0] as f32 + 0.5, t[1] as f32 + 0.5)
}

fn mid_cam(a: [i32; 3], b: [i32; 3]) -> (f32, f32) {
    (
        (a[0] + b[0]) as f32 / 2.0 + 0.5,
        (a[1] + b[1]) as f32 / 2.0 + 0.5,
    )
}

// ---------------------------------------------------------------------
// Panels
// ---------------------------------------------------------------------

fn melee_panel(spawn: [i32; 3], tag: &str, label: &str, expect_from: [i32; 3]) {
    let (mut live, e) = drive_melee(spawn, tag);
    assert_eq!(e.family, EffectFamily::MeleeScratch, "melee-{tag}: scratch family");
    assert_eq!(tile_f(e.to), PLAYER, "melee-{tag}: victim is the player");
    assert_eq!(
        tile_f(e.from),
        expect_from,
        "melee-{tag}: attacker tile (direction)"
    );
    assert_eq!(
        chebyshev(e.from, e.to),
        1.0,
        "melee-{tag}: attacker adjacent"
    );
    assert_eq!(e.duration_ms, 180, "melee-{tag}: D7 scratch duration");
    // Seat at +120 ms of the 180 ms scratch: the hit flash (100 ms)
    // has expired by then, so the thin directional scratch reads
    // alone — at +90 ms the big soft flash blob swamps it. The
    // quad has no age fade, so the scratch looks the same, just
    // unaccompanied. Closer camera too (distance 10): the action
    // is two billboards + one tile of scratch.
    let seat = e.start_ms + 120;
    let out = render_panel(
        &mut live,
        seat,
        tile_cam(PLAYER),
        10.0,
        &format!("melee-{tag}"),
        label,
        false,
    );
    assert!(out.is_some(), "melee-{tag}: adapter missing, panel skipped");
}

#[test]
fn sheet_melee_north() {
    // Spawned ADJACENT: the sim's greedy chase resolves Chebyshev
    // ties in DIRS order (diagonals first), so a zombie spawned
    // 4 tiles out drifts diagonally and attacks from a diagonal
    // tile (slice-6 finding: east spawn attacked from (6,9,0)).
    // Adjacent spawn attacks from its own tile on the first wait.
    melee_panel([5, 9, 0], "n", "Melee — zombie attacks from the north", [5, 9, 0]);
}

#[test]
fn sheet_melee_east() {
    melee_panel([6, 10, 0], "e", "Melee — zombie attacks from the east", [6, 10, 0]);
}

#[test]
fn sheet_melee_south() {
    melee_panel([5, 11, 0], "s", "Melee — zombie attacks from the south", [5, 11, 0]);
}

#[test]
fn sheet_melee_west() {
    melee_panel([4, 10, 0], "w", "Melee — zombie attacks from the west", [4, 10, 0]);
}

#[test]
fn sheet_melee_diagonal() {
    melee_panel(
        [6, 9, 0],
        "diag",
        "Melee — zombie attacks from the north-east (diagonal)",
        [6, 9, 0],
    );
}

#[test]
fn sheet_bullet_short() {
    let (mut live, bullet, _muzzle, _aimed) = drive_fire(Some([6, 10, 0]), "short", false);
    assert_eq!(tile_f(bullet.from), PLAYER, "short: shot starts at the shooter");
    assert_eq!(bullet.duration_ms, 80, "short: 1 tile clamps to the 80 ms floor");
    // Seat at +65 ms of 80: the muzzle flash (60 ms) has expired,
    // so the short tracer reads alone. At +40 ms the muzzle blob
    // (a field volume at the shooter) swamps the 1-tile streak.
    let seat = bullet.start_ms + 65;
    let out = render_panel(
        &mut live,
        seat,
        tile_cam(PLAYER),
        14.0,
        "bullet-short",
        "Bullet — short shot, 1 tile (near target +65 ms)",
        false,
    );
    assert!(out.is_some(), "bullet-short: adapter missing, panel skipped");
}

#[test]
fn sheet_bullet_long() {
    let (mut live, bullet, _muzzle, _aimed) = drive_fire(Some([17, 10, 0]), "long", true);
    assert_eq!(tile_f(bullet.from), PLAYER, "long: shot starts at the shooter");
    assert_eq!(bullet.duration_ms, 400, "long: 12 tiles clamps to the 400 ms cap");
    let seat = bullet.start_ms + 200;
    let out = render_panel(
        &mut live,
        seat,
        mid_cam(PLAYER, [17, 10, 0]),
        14.0,
        "bullet-long",
        "Bullet — long shot, 12 tiles at the range cap (mid-flight +200 ms)",
        false,
    );
    assert!(out.is_some(), "bullet-long: adapter missing, panel skipped");
}

#[test]
fn sheet_bullet_miss() {
    let (mut live, bullet, _muzzle, _aimed) = drive_fire(Some([2, 10, 0]), "miss", false);
    assert_eq!(tile_f(bullet.from), PLAYER, "miss: shot starts at the shooter");
    assert_eq!(bullet.duration_ms, 105, "miss: 3 tiles at 35 ms/tile");
    // A miss draws its flight: no HitFlash rides this flush.
    let live_scene = live.transient_scene();
    assert!(
        !live_scene
            .emitters
            .iter()
            .any(|e| e.kind == EffectKind::HitFlash),
        "miss: no hit flash on an empty tile"
    );
    let seat = bullet.start_ms + 75;
    let out = render_panel(
        &mut live,
        seat,
        mid_cam(PLAYER, [2, 10, 0]),
        14.0,
        "bullet-miss",
        "Bullet — miss at an empty tile, 3 tiles west (near target +75 ms)",
        false,
    );
    assert!(out.is_some(), "bullet-miss: adapter missing, panel skipped");
}

#[test]
fn sheet_throw_rock() {
    let (mut live, e) = drive_throw("rock");
    assert_eq!(e.family, EffectFamily::Thrown, "throw: thrown family");
    assert_eq!(tile_f(e.from), PLAYER, "throw: starts at the player");
    assert_eq!(e.duration_ms, 320, "throw: 4 tiles at 80 ms/tile");
    let seat = e.start_ms + 160;
    let out = render_panel(
        &mut live,
        seat,
        mid_cam(PLAYER, tile_f(e.to)),
        14.0,
        "throw-rock",
        "Throw — rock at the zombie, 4 tiles (mid-flight +160 ms)",
        false,
    );
    assert!(out.is_some(), "throw-rock: adapter missing, panel skipped");
}

#[test]
fn sheet_muzzle() {
    let (mut live, _bullet, muzzle, aimed) = drive_fire(None, "hit", false);
    assert_eq!(tile_f(muzzle.from), PLAYER, "muzzle: flash starts at the shooter");
    assert_eq!(muzzle.duration_ms, 60, "muzzle: D7 60 ms");
    // The aimed tile is the zombie's fresh position after the
    // wield turn — wherever the sim's chase actually stepped
    // (diagonals first in DIRS order), not a hardcoded tile.
    // The muzzle carries the shot direction (from = shooter,
    // to = target) so the engine seats the star forward of
    // the shooter at the muzzle.
    assert_eq!(tile_f(muzzle.to), aimed, "muzzle: flash points at the target");
    let seat = muzzle.start_ms + 30;
    // Slice-6 delay: at +30 ms the hit flash (delayed by the
    // flight time) has not started — the muzzle panel must
    // show the star alone, no early blob at the victim.
    let seated = live.transient_scene_at(seat);
    assert!(
        seated.emitters.iter().any(|e| e.family == EffectFamily::MuzzleFlash),
        "muzzle: the star is alive at +30 ms"
    );
    assert!(
        !seated.emitters.iter().any(|e| e.kind == EffectKind::HitFlash),
        "muzzle: no hit flash alive at +30 ms (it is delayed by the flight)"
    );
    let out = render_panel(
        &mut live,
        seat,
        tile_cam(PLAYER),
        14.0,
        "muzzle",
        "Muzzle flash at fire (+30 ms of 60)",
        false,
    );
    assert!(out.is_some(), "muzzle: adapter missing, panel skipped");
}

#[test]
fn sheet_impact() {
    let (mut live, bullet, _muzzle, aimed) = drive_fire(None, "hit", false);
    assert_eq!(tile_f(bullet.from), PLAYER, "impact: shot starts at the shooter");
    assert_eq!(tile_f(bullet.to), aimed, "impact: bullet ends at the zombie's tile");
    // Duration is the D7 formula on the real flight, not a
    // hardcoded tile count: from (5,10) the zombie's fresh tile
    // may be diagonal (chase steps diagonals first).
    let dist = (((aimed[0] - PLAYER[0]).pow(2) + (aimed[1] - PLAYER[1]).pow(2)) as f32).sqrt();
    assert_eq!(
        bullet.duration_ms,
        ((dist * 35.0) as u32).clamp(80, 400),
        "impact: bullet duration is ~35 ms/tile on the real flight"
    );
    // The hit flash rides the same flush and lives 100 ms —
    // delayed by the flight time (slice-6 `delay_ms`), so it
    // starts when the bullet arrives. Seat 70 ms after
    // arrival, when the muzzle (60 ms) is long gone: the
    // impact frame, not the muzzle one.
    let live_scene = live.transient_scene();
    let hit = live_scene
        .emitters
        .iter()
        .find(|e| e.kind == EffectKind::HitFlash && tile_f(e.to) == aimed)
        .expect("impact: the hit flash rides the flush at the zombie tile");
    assert_eq!(
        hit.start_ms - bullet.start_ms,
        bullet.duration_ms as u64,
        "impact: the hit flash is delayed by exactly the flight time"
    );
    let seat = hit.start_ms + 70;
    let out = render_panel(
        &mut live,
        seat,
        tile_cam(aimed),
        14.0,
        "impact",
        "Impact flash at the hit tile (+70 ms after arrival; muzzle gone)",
        true,
    );
    assert!(out.is_some(), "impact: adapter missing, panel skipped");
}

// ---------------------------------------------------------------------
// Perf gates (slice 6, plan §6)
// ---------------------------------------------------------------------

/// Ingest µs/event on a horde-turn fixture: ~80 mixed events in one
/// flush, the gate 8.10 shape (which measured 3.21 µs for 2 events,
/// ~1.6 µs/event). The bound is generous on purpose — it guards
/// against a complexity regression, it does not invent a tight
/// budget. The number is printed for the report.
#[test]
fn perf_ingest_us_per_event() {
    use proto::{EffectEventT, EffectsT, Vec3iT};
    let mut events = Vec::new();
    for i in 0..80u32 {
        let mut e = EffectEventT::default();
        let (kind, id, dur) = match i % 4 {
            0 => (EffectKind::MeleeSlash, "melee_scratch", 180),
            1 => (EffectKind::Projectile, "bullet", 140),
            2 => (EffectKind::Projectile, "thrown", 320),
            _ => (EffectKind::HitFlash, "hit", 100),
        };
        e.kind = kind;
        e.effect_id = Some(id.into());
        e.from_pos = Some(Vec3iT {
            x: 5 + (i % 5) as i32,
            y: 10 + (i % 3) as i32,
            z: 0,
        });
        e.to_pos = Some(Vec3iT {
            x: 6 + (i % 5) as i32,
            y: 10,
            z: 0,
        });
        e.duration_ms = dur;
        events.push(e);
    }
    let mut fx = EffectsT::default();
    fx.seq = 1;
    fx.events = Some(events);
    let mut system = TransientSystem::new();
    let t0 = Instant::now();
    system.ingest(&fx);
    let dt = t0.elapsed();
    let us_per_event = dt.as_secs_f64() * 1e6 / 80.0;
    println!("perf ingest: 80 events in {dt:?} ({us_per_event:.2} µs/event)");
    assert_eq!(system.active().len(), 80, "all horde events ingest");
    assert!(
        us_per_event < 20.0,
        "ingest regressed past the generous bound: {us_per_event:.2} µs/event"
    );
}

/// Horde-turn frame time (lavapipe/software — NEVER present this as
/// a hardware number): 41 entities (player + 40 zombies, real
/// snapshot) + 64 live emitters (synthetic perf fixture, labelled
/// as such) through the frame path, raster, 640x360. Prints the
/// frame time with and without the effects.
#[test]
fn perf_horde_turn_frame_time() {
    // Session lock first, released when the drive ends — the
    // panel tests take the locks in the same order (session
    // during the drive, GPU during the render, never nested).
    let live = {
        let _session_guard = session_lock();
        let scene = horde_scene();
        let sess = start_session(scene, "horde");
        // No inputs: the connect snapshot is the horde at spawn.
        let deadline = Instant::now() + Duration::from_secs(30);
        while sess.wire_share.lock().expect("wire share lock").is_none() {
            assert!(Instant::now() < deadline, "horde session never published");
            std::thread::sleep(Duration::from_millis(25));
        }
        end_session(sess)
    };
    let _guard = gpu_lock();
    let mut live = live;
    let snap = live.snapshot().expect("horde snapshot");
    let n_entities = snap.entities.as_ref().map(|e| e.len()).unwrap_or(0);
    assert_eq!(n_entities, 41, "horde snapshot carries player + 40 zombies");

    // 64 mixed emitters (the live cap) around the player — a
    // synthetic perf fixture, not sim emission.
    use proto::{EffectEventT, EffectsT, Vec3iT};
    let mut events = Vec::new();
    for i in 0..64u32 {
        let mut e = EffectEventT::default();
        let (kind, id, dur) = match i % 3 {
            0 => (EffectKind::MeleeSlash, "melee_scratch", 180),
            1 => (EffectKind::Projectile, "bullet", 140),
            _ => (EffectKind::HitFlash, "hit", 100),
        };
        e.kind = kind;
        e.effect_id = Some(id.into());
        e.from_pos = Some(Vec3iT {
            x: 5 + (i % 7) as i32 - 3,
            y: 10 + (i % 5) as i32 - 2,
            z: 0,
        });
        e.to_pos = Some(Vec3iT {
            x: 6 + (i % 7) as i32 - 3,
            y: 10,
            z: 0,
        });
        e.duration_ms = dur;
        events.push(e);
    }
    let mut fx = EffectsT::default();
    fx.seq = 1;
    fx.events = Some(events);
    let scene_fx = engine::frame::TransientScene::from_effects(&[fx], 90);

    let dir = out_dir();
    let mut args = live
        .capture_args(&dir.join("horde-fx-raster.png"), SIZE, 90)
        .expect("horde live state captures");
    args.textures = Some(ultica_dir());
    args.fx_fields = false;
    args.fx_post = false;
    args.effects_defs = None;
    args.camera_target = tile_cam(PLAYER);
    args.distance = 14.0;
    args.yaw_deg = 45.0;
    args.pitch_deg = 45.0;
    args.renderer = RendererKind::Raster;
    args.transients = Some(scene_fx);
    let t0 = Instant::now();
    let Some(_) = capture(&args) else {
        loud_skip("horde frame time");
        return;
    };
    let fx_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut plain = args.clone();
    plain.transients = None;
    plain.out = dir.join("horde-no-fx-raster.png");
    let t0 = Instant::now();
    let _ = capture(&plain);
    let plain_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "perf horde frame (lavapipe, raster, 640x360, 41 entities, 64 emitters): {fx_ms:.0} ms with effects, {plain_ms:.0} ms without"
    );
}
