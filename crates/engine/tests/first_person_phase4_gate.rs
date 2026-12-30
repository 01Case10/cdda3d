//! First-person plan Phase 4 gate: centre crosshair, LightUpdate
//! contents, ground-item seating.
//!
//! - A light-only update relights the frame (plan test table):
//!   the same wire room captured dark, then after folding one
//!   `LightUpdate` (no Delta, no Snapshot) captured again —
//!   mean luminance must rise. CPU half: the derived lighting
//!   grid carries the new lit level.
//! - Ground items derive visible-only: a seen pile seats with
//!   its item string id + count, an unseen (BLANK) pile does
//!   not leak, and per-kind def ids do not collide.
//! - The crosshair draws at the FP frame centre and not in
//!   orbit (pixel half; the pick itself is unit-gated in
//!   `crosshair.rs`).
//!
//! GPU halves are adapter-conditional in the established
//! pattern: NoAdapter prints a loud banner and skips — a skip
//! is not a pass. Serialized: parallel captures on a shared
//! software adapter are historically vacuous.

use std::path::PathBuf;
use std::sync::Mutex;

use engine::capture::{run_capture, CaptureArgs, CaptureError, RendererKind};
use engine::wire::WireScene;
use glam::Vec3;

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cdda_fp_phase4_gate_{}_{}",
        std::process::id(),
        tag
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn def(id: u32, sid: &str, kind: proto::TileKind) -> proto::TileDefT {
    let mut d = proto::TileDefT::default();
    d.id = id;
    d.string_id = Some(sid.to_string());
    d.kind = kind;
    d
}

fn defs() -> proto::TileDefsT {
    let mut defs = proto::TileDefsT::default();
    defs.defs = Some(vec![
        def(1, "t_floor", proto::TileKind::Terrain),
        def(2, "t_wall", proto::TileKind::Terrain),
        def(3, "rock", proto::TileKind::Item),
        def(4, "crowbar", proto::TileKind::Item),
        // Per-kind id collision: terrain id 3 must not shadow
        // item id 3.
        def(3, "t_grass", proto::TileKind::Terrain),
    ]);
    defs
}

/// 12x12 room: floor, wall row at y=3, player at (6,8).
/// `lit` fills the whole block; seen everywhere.
fn room_snapshot(lit: proto::LitLevel) -> proto::SnapshotT {
    let mut block = proto::SubmapBlockT::default();
    block.origin = Some(proto::Vec3iT { x: 0, y: 0, z: 0 });
    let mut terrain = vec![1u32; 144];
    for x in 0..12 {
        terrain[3 * 12 + x] = 2;
    }
    block.terrain = Some(terrain);
    block.seen = Some(vec![255u8; 144]);
    block.lit = Some(vec![lit; 144]);
    let mut player = proto::EntityT::default();
    player.id = 1;
    player.sprite_id = Some("player_male".into());
    player.pos = Some(proto::Vec3iT { x: 6, y: 8, z: 0 });
    let mut snap = proto::SnapshotT::default();
    snap.blocks = Some(vec![block]);
    snap.entities = Some(vec![player]);
    snap
}

fn capture(args: &CaptureArgs) -> Option<image::RgbaImage> {
    match run_capture(args) {
        Ok(_) => Some(image::open(&args.out).unwrap().to_rgba8()),
        Err(CaptureError::NoAdapter) => {
            eprintln!("first_person_phase4_gate: SKIPPED — no wgpu adapter (not a pass)");
            None
        }
        Err(e) => panic!("capture failed: {e}"),
    }
}

fn mean_luminance(img: &image::RgbaImage) -> f64 {
    let sum: u64 = img
        .pixels()
        .map(|p| (p.0[0] as u64 * 3 + p.0[1] as u64 * 6 + p.0[2] as u64) / 10)
        .sum();
    sum as f64 / (img.width() as f64 * img.height() as f64)
}

#[test]
fn light_only_update_relights_the_frame() {
    let _lock = gpu_lock();
    let defs = defs();
    let mut snap = room_snapshot(proto::LitLevel::DARK);

    // CPU half: grid before/after the fold.
    let grid_lit = |snap: &proto::SnapshotT| {
        engine::frame::LightingScene::from_snapshot(snap, 0)
            .grid
            .get(6, 6, 0)
            .lit
    };
    assert_eq!(grid_lit(&snap), proto::LitLevel::DARK);

    let dir = tmpdir("light");
    let args_for = |snap: &proto::SnapshotT, out: PathBuf| {
        let wire = WireScene::from_wire(
            &defs,
            snap,
            &engine::wire::palette_resolver(&defs),
            None,
        );
        let mut args = CaptureArgs {
            snapshot: "wire".into(),
            renderer: RendererKind::Raster,
            size: (320, 180),
            camera_target: (6.0, 6.0),
            distance: 14.0,
            cutaway_z: 0,
            out,
            ..CaptureArgs::default()
        };
        args.lighting = Some(engine::frame::LightingScene::from_snapshot(snap, 0));
        args.wire = Some(wire);
        args
    };

    let dark_args = args_for(&snap, dir.join("dark.png"));
    let Some(dark_img) = capture(&dark_args) else {
        return;
    };

    // The light-only turn: one LightUpdate, nothing else.
    let mut lu = proto::LightUpdateT::default();
    lu.seq = 7;
    lu.epoch = 1;
    lu.origin = Some(proto::Vec3iT { x: 0, y: 0, z: 0 });
    lu.lit = Some(vec![proto::LitLevel::BRIGHT; 144]);
    lu.seen = Some(vec![255u8; 144]);
    lu.light_frac = Some(vec![255u8; 144]);
    assert!(
        engine::wire::apply_light_update_to_snapshot(&mut snap, &lu),
        "stored block matched"
    );
    assert_eq!(grid_lit(&snap), proto::LitLevel::BRIGHT);

    // An update for an unstored block is dropped, not panicked.
    let mut stray = lu.clone();
    stray.origin = Some(proto::Vec3iT { x: 48, y: 0, z: 0 });
    assert!(!engine::wire::apply_light_update_to_snapshot(
        &mut snap, &stray
    ));

    let bright_args = args_for(&snap, dir.join("bright.png"));
    let Some(bright_img) = capture(&bright_args) else {
        return;
    };
    let (dark, bright) = (mean_luminance(&dark_img), mean_luminance(&bright_img));
    assert!(
        bright > dark + 10.0,
        "light-only update relights: dark mean {dark:.1}, bright mean {bright:.1}"
    );
}

#[test]
fn ground_items_derive_visible_only() {
    let defs = defs();
    let mut snap = room_snapshot(proto::LitLevel::LIT);
    let block = &mut snap.blocks.as_mut().unwrap()[0];
    let mut top = vec![0u32; 144];
    let mut count = vec![0u16; 144];
    // Seen rock pile at (6,6) x3; crowbar at (4,6) made unseen.
    top[6 * 12 + 6] = 3;
    count[6 * 12 + 6] = 3;
    top[6 * 12 + 4] = 4;
    count[6 * 12 + 4] = 1;
    block.top_item = Some(top);
    block.item_count = Some(count);
    block.seen.as_mut().unwrap()[6 * 12 + 4] = 0;
    block.lit.as_mut().unwrap()[6 * 12 + 4] = proto::LitLevel::BLANK;

    let items = engine::wire::ground_item_tiles(&defs, &snap);
    assert_eq!(items.len(), 1, "one block carries a visible pile");
    let tiles = &items[0];
    assert_eq!(tiles.origin, [0, 0, 0]);
    assert_eq!(tiles.top_item_sprite[6 * 12 + 6].as_deref(), Some("rock"));
    assert_eq!(tiles.item_count[6 * 12 + 6], 3);
    assert_eq!(
        tiles.top_item_sprite[6 * 12 + 4], None,
        "unseen pile must not leak"
    );

    // The wire scene seats them for the billboard pass.
    let scene = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        None,
    );
    assert_eq!(scene.items.len(), 1);
}

#[test]
fn crosshair_draws_at_fp_centre_not_in_orbit() {
    let _lock = gpu_lock();
    let defs = defs();
    let snap = room_snapshot(proto::LitLevel::LIT);
    let dir = tmpdir("crosshair");
    let base = CaptureArgs {
        snapshot: "wire".into(),
        renderer: RendererKind::Raster,
        size: (320, 180),
        camera_target: (6.5, 8.5),
        distance: 14.0,
        cutaway_z: 1,
        ..CaptureArgs::default()
    };
    let wire = || {
        WireScene::from_wire(&defs, &snap, &engine::wire::palette_resolver(&defs), None)
    };

    // FP at the player tile looking north at the wall row.
    let mut fp_args = base.clone();
    fp_args.wire = Some(wire());
    fp_args.lighting = Some(engine::frame::LightingScene::from_snapshot(&snap, 0));
    fp_args.fp = Some(engine::camera::FirstPersonCamera::new(
        Vec3::new(6.5, 1.0, -8.5),
        0.0,
        0.0,
    ));
    fp_args.fp_player_tile = Some([6, 8, 0]);
    fp_args.out = dir.join("fp.png");
    let Some(fp_img) = capture(&fp_args) else {
        return;
    };

    let mut orbit_args = base;
    orbit_args.wire = Some(wire());
    orbit_args.lighting = Some(engine::frame::LightingScene::from_snapshot(&snap, 0));
    orbit_args.out = dir.join("orbit.png");
    let Some(orbit_img) = capture(&orbit_args) else {
        return;
    };

    // Arm pixels 7px right / above centre are near-white in
    // FP (320x180: scale 0.75, gap 4, arm to 11px).
    let (cx, cy) = (160u32, 90u32);
    for (x, y, what) in [
        (cx + 7, cy, "right arm"),
        (cx - 7, cy, "left arm"),
        (cx, cy - 7, "top arm"),
        (cx, cy + 7, "bottom arm"),
    ] {
        let p = fp_img.get_pixel(x, y).0;
        assert!(
            p[0] > 230 && p[1] > 230 && p[2] > 230,
            "FP crosshair {what} at ({x},{y}) is {p:?}, not near-white"
        );
    }
    // Orbit: no crosshair — the same arm pixels are world.
    let mut white_arms = 0;
    for (x, y) in [(cx + 7, cy), (cx - 7, cy), (cx, cy - 7), (cx, cy + 7)] {
        let p = orbit_img.get_pixel(x, y).0;
        if p[0] > 230 && p[1] > 230 && p[2] > 230 {
            white_arms += 1;
        }
    }
    assert!(
        white_arms < 4,
        "orbit frame must not carry the crosshair (white arms: {white_arms}/4)"
    );
}
