//! Wire stairs gate: GOES_UP / GOES_DOWN terrain in a live
//! (wire-fed) world seats its voxelizer stepped model —
//! seated at the level base (the model is 96 fine cells,
//! a full storey, fix 5a's tall-Standing rule) with the
//! coarse standing fill above the floor slab aired —
//! instead of rendering as the full-level coarse column
//! that swallowed the player billboard standing on the
//! multistorey spawn stair (2026-12-23 sanity drive:
//! player invisible on `t_stairs_up` at yaw 45 and 225).
//!
//! Root cause, in chain: stair defs carry no FLAT flag, so
//! `build_columns`' fill rule gives them the full-level
//! coarse fill; the wire path seated fine terrain models
//! only for furniture, TREE, SHRUB and fence terrain, so
//! the stepped model the voxelizer already emits
//! (`terrain_stairs`, kind Standing) never stamped; and
//! the billboard feet anchor (floor-slab top) sits inside
//! that solid column. The fix follows the tree/shrub
//! pattern: derive a stairs scene by the game's own
//! GOES_UP / GOES_DOWN flags, seat it in both renderers,
//! and lift an entity standing on a stair tile to the
//! mid-flight step height.
//!
//! multistorey carries four stair tiles: basement (3,3,-1)
//! `t_stairs_up`, ground (3,3,0) `t_stairs_down` and
//! (7,7,0) `t_stairs_up` (the player spawn), first floor
//! (7,7,1) `t_stairs_down`. Proofs:
//! 1. Behavioural, through the pre-existing public prep
//!    API: meshing the wire world WITH its table-derived
//!    scenes produces the stepped geometry (far more quads
//!    than the same world meshed table-less, where the
//!    stairs stay coarse columns). Before the fix the two
//!    meshings had identical quad counts for the stairs —
//!    the wire world never seated stair models at all.
//! 2. The player entity standing on the spawn stair
//!    carries the mid-flight lift; an entity on flat
//!    ground carries none.
//! 3. The derivation resolves one placement per stair
//!    tile against the real model table, and only stair
//!    tiles; `from_wire` without the table carries no
//!    stairs scene (nothing fabricated).
//! 4. The stamper seats the 96-cell model at the level
//!    base (no poke into the level above), keeps the
//!    stair slab, and airs the coarse fill above it —
//!    the air above the low steps is what un-swallows the
//!    billboard.
//!
//! The model table is machine-local generated data
//! (`assets/*` is gitignored), so a machine without it
//! loud-skips, per the frame_gate convention.

use std::path::PathBuf;

use mesher::VoxelSampler as _;

use engine::scene_prep::prepare_raster_wire;
use engine::wire::WireScene;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}
fn ultica_dir() -> PathBuf {
    if let Ok(d) = std::env::var("ULTICA_PACK_DIR") {
        return PathBuf::from(d);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}
fn have_table() -> bool {
    ultica_dir().join("materials.json").exists()
}

/// multistorey over the wire: `from_wire` with the real
/// table (the live session's construction) and the same
/// world built table-less (coarse columns only), so the
/// table-derived scenes are the only difference.
fn multistorey_wire() -> (proto::TileDefsT, proto::SnapshotT, WireScene, WireScene) {
    let reg = sim::DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = sim::Scene::load_file(&scene_path("multistorey")).expect("scene loads");
    let mut world = sim::World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&ultica_dir()).expect("table loads");
    let full = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        Some(&table),
    );
    let coarse = WireScene::from_wire(&defs, &snap, &engine::wire::palette_resolver(&defs), None);
    (defs, snap, full, coarse)
}

#[test]
fn textured_wire_mesh_gains_the_stair_steps() {
    if !have_table() {
        eprintln!("SKIP wire stairs gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (_defs, _snap, full, coarse) = multistorey_wire();
    let visible: Vec<i32> = (-10..=0).collect();
    let (_m, stats_coarse, _) =
        prepare_raster_wire(&visible, &coarse, None, None, Some(&ultica_dir()), None)
            .expect("coarse prep");
    let (_m, stats_full, _) =
        prepare_raster_wire(&visible, &full, None, None, Some(&ultica_dir()), None)
            .expect("full prep");
    assert!(
        stats_full.quads > stats_coarse.quads + 50,
        "seating the stairs scene adds the steps' fine geometry: \
         with table {} quads vs coarse-only {} quads",
        stats_full.quads,
        stats_coarse.quads
    );
}

#[test]
fn entity_on_stairs_carries_the_mid_flight_lift() {
    if !have_table() {
        eprintln!("SKIP wire stairs gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (_defs, _snap, full, _coarse) = multistorey_wire();
    let player = full
        .entities
        .iter()
        .find(|e| e.pos == [7, 7, 0])
        .expect("player spawns on the ground t_stairs_up tile");
    assert!(
        player.lift > 0.0,
        "player standing on stairs is lifted to the mid-flight step, lift={}",
        player.lift
    );
}

/// The four multistorey stair tiles as (x, y, level):
/// levels are snapshot-relative (min game z -1), so the
/// basement stair is level 0, ground stairs level 1, the
/// first-floor stair level 2.
const STAIRS: [(i32, i32, u32); 4] = [(3, 3, 0), (3, 3, 1), (7, 7, 1), (7, 7, 2)];

#[test]
fn stairs_scene_derives_the_multistorey_flights() {
    if !have_table() {
        eprintln!("SKIP wire stairs gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (defs, snap, full, coarse) = multistorey_wire();
    assert!(
        coarse.stairs.is_none(),
        "from_wire without the table fabricates no stairs scene"
    );
    let stairs = full.stairs.as_ref().expect("from_wire with the table seats the stairs scene");
    assert_eq!(
        stairs.placements.len(),
        STAIRS.len(),
        "one placement per GOES_UP/GOES_DOWN tile"
    );
    for (x, y, level) in STAIRS {
        assert!(
            stairs
                .placements
                .iter()
                .any(|p| p.x == x && p.y == y && p.level == level),
            "a stair placement at ({x}, {y}, level {level})"
        );
    }
    // The placed models are the real stepped models: a
    // full storey tall (96 fine cells), tile footprint.
    for (_id, model) in &stairs.models {
        assert_eq!(model.size, [32, 96, 32], "stair model dimensions");
    }
    // The same derivation, called directly.
    let table = engine::materials::MaterialTable::load_cached(&ultica_dir()).expect("table loads");
    let derived =
        engine::wire::stairs_scene_for_wire(&defs, &snap, &table).expect("multistorey has stairs");
    assert_eq!(derived.placements.len(), STAIRS.len());
    // Stair tiles are not seated as trees or shrubs.
    if let Some(trees) = &full.trees {
        assert!(
            !trees.placements.iter().any(|p| STAIRS.contains(&(p.x, p.y, p.level))),
            "no stair tile is in the tree scene"
        );
    }
    if let Some(shrubs) = &full.shrubs {
        assert!(
            !shrubs.placements.iter().any(|p| STAIRS.contains(&(p.x, p.y, p.level))),
            "no stair tile is in the shrub scene"
        );
    }
}

#[test]
fn level_stamp_seats_the_flight_and_airs_the_fill() {
    if !have_table() {
        eprintln!("SKIP wire stairs gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (_defs, _snap, full, _coarse) = multistorey_wire();
    let stairs = full.stairs.clone().expect("stairs attached");
    let visible: Vec<i32> = (-10..=0).collect();
    let mut filtered = engine::world::filtered_map(&full.map, full.min_game_z, &visible);
    let scale = mesher::scale::WorldScale::default();
    let mut layer =
        mesher::fine::FineLayer::new(scale.blocks_per_z_level as i32 * mesher::fine::FINE);
    let colors = engine::textures::PropColorSet::default();
    let block_fn = engine::snapshot_world::prop_block_for(&colors, 1000, 0);
    let adapters: Vec<(u32, engine::snapshot_world::PropModelCells<'_>)> = stairs
        .models
        .iter()
        .map(|(id, m)| (*id, engine::snapshot_world::PropModelCells::new(m, &block_fn)))
        .collect();
    let resolve = |id: u32| -> Option<&dyn mesher::fine::ModelCells> {
        adapters
            .iter()
            .find(|(fid, _)| *fid == id)
            .map(|(_, a)| a as &dyn mesher::fine::ModelCells)
    };
    // The ground spawn stair (7,7) at level 1: coarse
    // column before stamping is the full-level fill.
    let slab_id = filtered.block_at(7, 7, 3).id;
    assert_ne!(slab_id, 0, "spawn stair slab block present before stamping");
    for bz in 4..6 {
        assert_ne!(
            filtered.block_at(7, 7, bz).id,
            0,
            "pre-stamp coarse fill stands at bz{bz} (the monolith)"
        );
    }
    let report = engine::snapshot_world::stamp_level_standing(
        &mut filtered,
        &mut layer,
        &stairs.placements,
        scale,
        &resolve,
        None,
    )
    .expect("stamp runs");
    // The first-floor stair (level 2) is cut away at this
    // cutaway, so its tile is skipped, not floated; the
    // other three seat.
    assert_eq!(report.skipped, 1, "the cut-away first-floor stair is skipped");
    assert_eq!(report.volumes, 3, "three flights seated");
    for (x, y, level) in [(3, 3, 0u32), (3, 3, 1), (7, 7, 1)] {
        let vols = layer.volumes_for_tile((x, y));
        let vol = vols
            .iter()
            .find(|v| v.z0 == level as i32 * 96)
            .unwrap_or_else(|| panic!("a volume at the level base for stair ({x}, {y}, {level})"));
        assert_eq!(
            vol.z0,
            level as i32 * 96,
            "the 96-cell flight seats at its level base, no poke above"
        );
        // Slab kept (stair material), fill above aired.
        let base = level as i32 * 3;
        assert_ne!(
            filtered.block_at(x, y, base).id,
            0,
            "stair slab kept at ({x}, {y})"
        );
        for bz in base + 1..base + 3 {
            assert_eq!(
                filtered.block_at(x, y, bz).id,
                0,
                "coarse fill aired above the slab at ({x}, {y}, bz{bz})"
            );
        }
    }
    assert_eq!(
        filtered.block_at(7, 7, 3).id,
        slab_id,
        "spawn stair slab keeps its stair material"
    );
}
