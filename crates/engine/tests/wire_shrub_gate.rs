//! Wire shrub gate: SHRUB-flagged terrain in a live (wire-fed)
//! world seats its voxelizer Standing model — standing on
//! the tile's floor SLAB, like trees — instead of rendering
//! as the coarse 1-voxel-high textured block that read as a
//! flat rectangle with the sprite stretched across it in the
//! city captures.
//!
//! shrub_walk carries two `t_shrub` tiles at (3, 5) and
//! (4, 5) and one `t_tree` at (2, 4). Proofs:
//! 1. The shrub derivation (the live session's own step)
//!    resolves one placement per shrub tile against the real
//!    model table; `from_wire` alone (no table) carries no
//!    shrubs; trees are NOT in the shrub scene and shrubs
//!    are NOT in the tree scene.
//! 2. The slab-top stamper seats the model at fine z 32
//!    (the slab top of shrub_walk's single level) and
//!    replaces the coarse column with the scene's floor
//!    slab (fill above it aired); a tile whose slab block
//!    is air (cutaway/mask) is skipped.
//! 3. No-poke (the tree-top defect, fixed in a parallel
//!    lane): every seated shrub model is at most 64 fine
//!    cells tall, so slab-top seating (32 + height) never
//!    writes above its own level (96) — the shared stamper
//!    needs no change for shrubs.
//! 4. Behavioural, through the pre-existing public prep API:
//!    meshing the wire world WITH its shrub scene produces
//!    the shrub geometry (far more quads than the same world
//!    meshed with trees only). Before the fix the two
//!    meshings had identical quad counts — the wire world
//!    never seated shrub models at all.
//! 5. Pixel level (GPU, loud-skip with no adapter or no
//!    atlas): an RT close-up on a shrub shows the voxel
//!    foliage's colour variety, not the flat rectangle's
//!    handful.
//! 6. City scale: the city scene's 36 shrub tiles (19
//!    `t_shrub` + 17 `t_underbrush` in city.toml) all seat
//!    — the symptom that started this lane was city bushes
//!    rendering as flat rectangles.
//!
//! The model table is machine-local generated data
//! (`assets/*` is gitignored), so a machine without it
//! loud-skips, per the frame_gate convention.

use std::path::PathBuf;

use mesher::VoxelSampler as _;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::scene_prep::prepare_raster_wire;
use engine::wire::{shrub_scene_for_wire, tree_scene_for_wire, WireScene};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}
fn ultica_dir() -> PathBuf {
    // ULTICA_PACK_DIR points the gate at a scratch regen
    // (the in-tree pack is a symlink to the shared main-tree
    // pack, which a model-builder lane must not overwrite).
    if let Ok(d) = std::env::var("ULTICA_PACK_DIR") {
        return PathBuf::from(d);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}
fn have_table() -> bool {
    ultica_dir().join("materials.json").exists()
}

/// shrub_walk over the wire: `from_wire` with the real
/// table (the live session's construction — it seats props,
/// trees AND shrubs), and the same world built without the
/// table plus trees only, so the shrub contribution is the
/// only difference between the two meshings.
fn shrub_walk_wire() -> (proto::TileDefsT, proto::SnapshotT, WireScene, WireScene) {
    let reg = sim::DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = sim::Scene::load_file(&scene_path("shrub_walk")).expect("scene loads");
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
    let trees_only = WireScene::from_wire(&defs, &snap, &engine::wire::palette_resolver(&defs), None)
        .with_trees(tree_scene_for_wire(&defs, &snap, &table));
    (defs, snap, full, trees_only)
}

const SHRUBS: [(i32, i32); 2] = [(3, 5), (4, 5)];

#[test]
fn shrub_scene_derives_the_shrub_walk_shrubs() {
    if !have_table() {
        eprintln!("SKIP wire shrub gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (defs, snap, full, _trees_only) = shrub_walk_wire();
    assert!(
        full.shrubs.is_some(),
        "from_wire with the table seats the shrub scene"
    );
    let shrubs = full.shrubs.as_ref().expect("shrubs attached");
    assert_eq!(shrubs.placements.len(), SHRUBS.len(), "one placement per shrub tile");
    for (x, y) in SHRUBS {
        assert!(
            shrubs.placements.iter().any(|p| p.x == x && p.y == y && p.level == 0),
            "a shrub placement at ({x}, {y})"
        );
    }
    // The tree is NOT seated as a shrub.
    assert!(
        !shrubs.placements.iter().any(|p| p.x == 2 && p.y == 4),
        "the tree tile (2, 4) is not in the shrub scene"
    );
    // The placed model is the real t_shrub voxel model.
    let (_id, model) = &shrubs.models[0];
    assert_eq!(model.size, [32, 25, 32], "t_shrub model dimensions");
    // The same derivation, called directly.
    let table = engine::materials::MaterialTable::load_cached(&ultica_dir()).expect("table loads");
    let derived = shrub_scene_for_wire(&defs, &snap, &table).expect("shrub_walk has shrubs");
    assert_eq!(derived.placements.len(), SHRUBS.len());
    // And the shrubs are NOT in the tree scene.
    let trees = tree_scene_for_wire(&defs, &snap, &table).expect("shrub_walk has a tree");
    assert_eq!(trees.placements.len(), 1, "one tree placement");
    assert!(
        trees.placements.iter().any(|p| p.x == 2 && p.y == 4 && p.level == 0),
        "the tree placement is at (2, 4)"
    );
    assert!(
        !trees.placements.iter().any(|p| (p.x == 3 || p.x == 4) && p.y == 5),
        "no shrub tile is in the tree scene"
    );
}

#[test]
fn slab_top_stamp_seats_the_shrub_on_the_surface() {
    if !have_table() {
        eprintln!("SKIP wire shrub gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (_defs, _snap, full, _trees_only) = shrub_walk_wire();
    let shrubs = full.shrubs.clone().expect("shrubs attached");
    let visible: Vec<i32> = (-10..=0).collect();
    let mut filtered = engine::world::filtered_map(&full.map, full.min_game_z, &visible);
    let scale = mesher::scale::WorldScale::default();
    let mut layer = mesher::fine::FineLayer::new(scale.blocks_per_z_level as i32 * mesher::fine::FINE);
    // Adapters over the shrub scene with an empty colour set
    // (ids/layers are irrelevant to the seating assertions).
    let colors = engine::textures::PropColorSet::default();
    let block_fn = engine::snapshot_world::prop_block_for(&colors, 1000, 0);
    let adapters: Vec<(u32, engine::snapshot_world::PropModelCells<'_>)> = shrubs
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
    let floor_id = full
        .material_ids
        .as_ref()
        .expect("material ids")
        .iter()
        .find(|(_, sid)| sid.as_str() == "t_floor")
        .map(|(id, _)| *id)
        .expect("shrub_walk presents t_floor");
    let floor_block = filtered.block_at(0, 0, 0);
    assert_eq!(floor_block.id, floor_id, "probe tile (0,0) is floor");
    let report = engine::snapshot_world::stamp_slab_top_standing(
        &mut filtered,
        &mut layer,
        &shrubs.placements,
        scale,
        &resolve,
        Some(floor_block),
    )
    .expect("stamp runs");
    assert_eq!(report.skipped, 0, "no shrub tile is skipped on the full map");
    for (x, y) in SHRUBS {
        // The model volume sits at the slab top: fine z 32
        // for shrub_walk's single level (1 slab block x 32).
        let vols = layer.volumes_for_tile((x, y));
        assert_eq!(vols.len(), 1, "one volume at shrub tile ({x}, {y})");
        assert_eq!(vols[0].z0, 32, "the shrub stands on the slab top");
        // No-poke (the tree-top defect, fixed in a parallel
        // lane): the seated model is short enough that
        // slab-top seating never writes above its own level
        // (level depth 96 - slab 32 = 64 cells of headroom).
        let (_id, model) = &shrubs.models[0];
        assert!(
            model.size[1] <= 64,
            "shrub model height {} fits the 64-cell band above the slab",
            model.size[1]
        );
        // The coarse column became the floor slab, with the
        // standing fill above it aired.
        assert_eq!(
            filtered.block_at(x, y, 0).id,
            floor_id,
            "shrub column slab block is floor"
        );
        for bz in 1..3 {
            assert_eq!(
                filtered.block_at(x, y, bz).id,
                0,
                "shrub column block bz{bz} is aired above the slab"
            );
        }
    }
    // A tile whose slab block is air is skipped, not floated.
    let mut filtered2 = engine::world::filtered_map(&full.map, full.min_game_z, &visible);
    filtered2.set_global_block(3, 5, 0, mesher::block::Block::AIR);
    let mut layer2 = mesher::fine::FineLayer::new(scale.blocks_per_z_level as i32 * mesher::fine::FINE);
    let report2 = engine::snapshot_world::stamp_slab_top_standing(
        &mut filtered2,
        &mut layer2,
        &shrubs.placements,
        scale,
        &resolve,
        Some(floor_block),
    )
    .expect("stamp runs");
    assert_eq!(report2.skipped, 1, "the aired-slab shrub is skipped");
    assert!(
        layer2.volumes_for_tile((3, 5)).is_empty(),
        "no volume floats over the aired tile"
    );
}

#[test]
fn stamp_without_ground_still_airs_the_column() {
    // Regression (2026-12-08 shrub shape lane): a wire scene
    // with no t_grass tile (shrub_walk is all t_floor) gave
    // the stamper ground=None, and the coarse column was
    // never aired — the fine model stamped INSIDE it and
    // the render showed the coarse rectangle, occluding
    // the model. Airing above the slab must not depend on
    // a ground replacement being available.
    if !have_table() {
        eprintln!("SKIP wire shrub gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (_defs, _snap, full, _trees_only) = shrub_walk_wire();
    let shrubs = full.shrubs.clone().expect("shrubs attached");
    let visible: Vec<i32> = (-10..=0).collect();
    let mut filtered = engine::world::filtered_map(&full.map, full.min_game_z, &visible);
    let scale = mesher::scale::WorldScale::default();
    let mut layer = mesher::fine::FineLayer::new(scale.blocks_per_z_level as i32 * mesher::fine::FINE);
    let colors = engine::textures::PropColorSet::default();
    let block_fn = engine::snapshot_world::prop_block_for(&colors, 1000, 0);
    let adapters: Vec<(u32, engine::snapshot_world::PropModelCells<'_>)> = shrubs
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
    let report = engine::snapshot_world::stamp_slab_top_standing(
        &mut filtered,
        &mut layer,
        &shrubs.placements,
        scale,
        &resolve,
        None,
    )
    .expect("stamp runs");
    assert_eq!(report.skipped, 0, "no shrub tile is skipped");
    for (x, y) in SHRUBS {
        assert_eq!(
            layer.volumes_for_tile((x, y)).len(),
            1,
            "one volume at shrub tile ({x}, {y})"
        );
        for bz in 1..3 {
            assert_eq!(
                filtered.block_at(x, y, bz).id,
                0,
                "shrub column block bz{bz} aired above the slab even with no ground block"
            );
        }
    }
}

#[test]
fn textured_wire_mesh_gains_the_shrub_geometry() {
    if !have_table() {
        eprintln!("SKIP wire shrub gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (_defs, _snap, full, trees_only) = shrub_walk_wire();
    let visible: Vec<i32> = (-10..=0).collect();
    let (_m, stats_trees, _) =
        prepare_raster_wire(&visible, &trees_only, None, None, Some(&ultica_dir()), None)
            .expect("trees-only prep");
    let (_m, stats_full, _) =
        prepare_raster_wire(&visible, &full, None, None, Some(&ultica_dir()), None)
            .expect("full prep");
    assert!(
        stats_full.quads > stats_trees.quads + 50,
        "seating the shrub scene adds the shrubs' fine geometry: \
         with shrubs {} quads vs trees-only {} quads",
        stats_full.quads,
        stats_trees.quads
    );
}

#[test]
fn rt_close_up_shows_the_voxel_shrub() {
    if !have_table() {
        eprintln!("SKIP wire shrub gate: model table absent (assets/ultica_run1)");
        return;
    }
    let (_defs, _snap, full, _trees_only) = shrub_walk_wire();
    let out = std::env::temp_dir().join(format!("wire-shrub-gate-{}.png", std::process::id()));
    let mut args = CaptureArgs::default();
    args.renderer = RendererKind::Rt;
    args.textures = Some(ultica_dir());
    args.wire = Some(full);
    args.cutaway_z = 0;
    args.camera_target = (3.5, 5.5);
    args.yaw_deg = 0.0;
    args.pitch_deg = 35.0;
    args.distance = 8.0;
    args.size = (400, 300);
    args.out = out.clone();
    match run_capture(&args) {
        Ok(o) => {
            // The flat-rectangle close-up of the pre-fix world
            // measures only a handful of distinct colours (one
            // stretched sprite over a slab); a voxel shrub
            // (per-cell palette colours under the tracer's
            // lighting) is far richer.
            assert!(
                o.distinct_colors > 150,
                "shrub close-up shows the voxel foliage ({} distinct colours)",
                o.distinct_colors
            );
        }
        Err(e) => {
            eprintln!("SKIP wire shrub pixel gate: capture unavailable: {e}");
        }
    }
}

#[test]
fn city_scene_seats_all_its_shrubs() {
    if !have_table() {
        eprintln!("SKIP wire shrub gate: model table absent (assets/ultica_run1)");
        return;
    }
    let reg = sim::DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = sim::Scene::load_file(&scene_path("city")).expect("scene loads");
    let mut world = sim::World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&ultica_dir()).expect("table loads");
    let wire = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        Some(&table),
    );
    let shrubs = wire.shrubs.as_ref().expect("city seats a shrub scene");
    // city.toml's legend: j = t_shrub (19 tiles),
    // s = t_underbrush (17 tiles); both carry the SHRUB
    // flag and their own Standing model.
    assert_eq!(
        shrubs.placements.len(),
        36,
        "one shrub placement per city shrub tile"
    );
}
