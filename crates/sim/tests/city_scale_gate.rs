//! City scale gate (city-scene plan 2026-11-30, P2).
//!
//! Measures the city against street_block on the sim side of the
//! wire: world build time, snapshot build time, snapshot bytes,
//! submap (block) count. The gate asserts near-linear scaling
//! with submap count (bytes/submap within a factor of 2 across a
//! 36x size jump) — its job is catching quadratic blowups and
//! silent caps, not hitting a millisecond target on this VM.
//! The printed table is the P2 record; engine-side numbers
//! (chunks/quads/tree/textures) live in the engine's
//! city_render_gate.

use std::path::PathBuf;
use std::time::Instant;

use proto::{encode_message, MessageT};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

struct Row {
    name: &'static str,
    submaps: usize,
    world_build_ms: f64,
    snapshot_build_ms: f64,
    snapshot_bytes: usize,
    entities: usize,
    vehicles: usize,
}

fn measure(reg: &DefRegistry, name: &'static str) -> Row {
    let scene = Scene::load_file(&scene_path(name)).expect("scene load");
    let t = Instant::now();
    let mut world = World::from_scene(reg, &scene).expect("world builds");
    let world_build_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let snap = world.snapshot(reg);
    let snapshot_build_ms = t.elapsed().as_secs_f64() * 1e3;
    let blocks = snap.blocks.as_ref().map(|b| b.len()).unwrap_or(0);
    let entities = snap.entities.as_ref().map(|e| e.len()).unwrap_or(0);
    let vehicles = snap.vehicles.as_ref().map(|v| v.len()).unwrap_or(0);
    let snapshot_bytes = encode_message(&MessageT::Snapshot(Box::new(snap))).len();
    Row {
        name,
        submaps: blocks,
        world_build_ms,
        snapshot_build_ms,
        snapshot_bytes,
        entities,
        vehicles,
    }
}

#[test]
fn city_scale_measurements() {
    let reg = DefRegistry::load(&defs_path()).expect("defs load");
    let small = measure(&reg, "street_block");
    let city = measure(&reg, "city");
    for r in [&small, &city] {
        println!(
            "SCALE {}: submaps={} world_build={:.1}ms snapshot_build={:.1}ms snapshot_bytes={} bytes/submap={:.0} entities={} vehicles={}",
            r.name,
            r.submaps,
            r.world_build_ms,
            r.snapshot_build_ms,
            r.snapshot_bytes,
            r.snapshot_bytes as f64 / r.submaps as f64,
            r.entities,
            r.vehicles
        );
    }
    assert_eq!(small.submaps, 4, "street_block is 2x2 submaps x 1 z-level");
    assert_eq!(
        city.submaps, 432,
        "city is 12x12 submaps x 3 z-levels of Snapshot blocks"
    );
    // Near-linear: bytes per submap within a factor of 2 across a
    // 36x size jump (a quadratic term would blow this away).
    let ratio = (city.snapshot_bytes as f64 / city.submaps as f64)
        / (small.snapshot_bytes as f64 / small.submaps as f64);
    println!("bytes/submap ratio city/street_block: {ratio:.2}");
    assert!(
        (0.5..=2.0).contains(&ratio),
        "snapshot bytes must scale near-linearly with submaps (ratio {ratio:.2})"
    );
    assert!(city.entities >= 30, "city snapshot carries its creatures");
    assert!(city.vehicles >= 25, "city snapshot carries its vehicles");
}
