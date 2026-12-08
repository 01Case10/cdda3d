//! Wire seating gate (2026-11-30, Joey's structural fix):
//! `WireScene::from_wire` seats the furniture prop scene,
//! the tree model scene and the shrub model scene ITSELF
//! when the caller hands it the fine-model table. Before
//! this, seating was an opt-in per call site (`with_props`
//! / `with_trees`), and every path that forgot silently
//! rendered trees as coarse columns and furniture as
//! blocks: the live window (2026-11-25), the city captures
//! (the city_capture example loaded the table and discarded
//! it), and the top-sun captures (a bare from_wire).
//! Passing `None` remains possible, but it is now an
//! explicit, visible choice at the call site — which is
//! what the second test pins.
//!
//! Failing-first: on pre-fix code this file does not compile
//! (from_wire took no table argument), which is its
//! failing-first form; the assertions below are the runtime
//! half — they fail if the constructor ever accepts a table
//! and seats nothing.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::wire::{palette_resolver, WireScene};
use proto::{SnapshotT, TileDefsT};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../crates/sim/scenes/{name}.toml"))
}

fn ultica_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}

fn have_table() -> bool {
    ultica_dir().join("materials.json").exists()
}

fn wire_for(scene_name: &str) -> (TileDefsT, SnapshotT) {
    let reg = DefRegistry::load(&defs_path()).expect("sim registry loads");
    let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("sim world builds");
    let snap = world.snapshot(&reg);
    (reg.tiledefs().clone(), snap)
}

/// street_block's three tree tiles (same census as
/// wire_tree_gate).
const TREES: [(i32, i32); 3] = [(13, 4), (10, 13), (15, 18)];

#[test]
fn from_wire_seats_trees_and_props_when_given_the_table() {
    if !have_table() {
        eprintln!("SKIP wire seating gate: model table absent (assets/ultica_run1)");
        return;
    }
    let table =
        engine::materials::MaterialTable::load_cached(&ultica_dir()).expect("table loads");
    let (defs, snap) = wire_for("street_block");
    let scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), Some(&table));

    let trees = scene.trees.as_ref().expect(
        "from_wire with the model table seats the tree scene (the structural fix)",
    );
    assert_eq!(
        trees.placements.len(),
        TREES.len(),
        "one tree placement per tree tile"
    );
    for (x, y) in TREES {
        assert!(
            trees.placements.iter().any(|p| p.x == x && p.y == y && p.level == 0),
            "a tree placement at ({x}, {y})"
        );
    }
    let props = scene
        .props
        .as_ref()
        .expect("from_wire with the model table seats the furniture prop scene");
    assert!(
        !props.placements.is_empty(),
        "street_block's furniture (the house's f_table) is placed"
    );

    // The seated scenes change the prepared geometry: the
    // raster prep (the same stat wire_tree_gate measures)
    // gains the tree models' fine quads over the bare scene,
    // whose trees are three coarse columns. (world_from_wire
    // is the coarse contract world for both — the fine blend
    // is a render-prep step, so prep stats are the honest
    // surface for this assertion.)
    let visible: Vec<i32> = (-10..=0).collect();
    let (_m, stats_seated, _) =
        engine::scene_prep::prepare_raster_wire(&visible, &scene, None, None, Some(&ultica_dir()), None)
            .expect("seated prep");
    let bare_scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), None);
    let (_m, stats_bare, _) =
        engine::scene_prep::prepare_raster_wire(&visible, &bare_scene, None, None, Some(&ultica_dir()), None)
            .expect("bare prep");
    assert!(
        stats_seated.quads > stats_bare.quads + 500,
        "the seated scene carries the fine tree geometry: {} quads vs bare {}",
        stats_seated.quads,
        stats_bare.quads
    );
}

#[test]
fn from_wire_without_a_table_is_explicitly_bare() {
    let (defs, snap) = wire_for("street_block");
    let scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), None);
    assert!(scene.trees.is_none(), "no table, no tree scene");
    assert!(scene.shrubs.is_none(), "no table, no shrub scene");
    assert!(scene.props.is_none(), "no table, no prop scene");
}

#[test]
fn rt_close_up_of_a_from_wire_world_shows_the_canopy() {
    if !have_table() {
        eprintln!("SKIP wire seating gate: model table absent (assets/ultica_run1)");
        return;
    }
    let table =
        engine::materials::MaterialTable::load_cached(&ultica_dir()).expect("table loads");
    let (defs, snap) = wire_for("street_block");
    // No with_trees, no with_props: the constructor alone
    // must produce a world whose trees render as voxel
    // canopies. This is the capture that came back with
    // square stumps three times.
    let scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), Some(&table));
    let out = std::env::temp_dir().join(format!("wire-seating-gate-{}.png", std::process::id()));
    let mut args = CaptureArgs::default();
    args.renderer = RendererKind::Rt;
    args.textures = Some(ultica_dir());
    args.wire = Some(scene);
    args.cutaway_z = 0;
    args.camera_target = (13.5, 4.5);
    args.yaw_deg = 0.0;
    args.pitch_deg = 35.0;
    args.distance = 10.0;
    args.size = (800, 600);
    args.out = out.clone();
    match run_capture(&args) {
        Ok(o) => {
            // Same threshold as wire_tree_gate's close-up:
            // a stump-only close-up measures ~200 distinct
            // colours; a voxel canopy is far richer.
            assert!(
                o.distinct_colors > 350,
                "tree close-up shows the voxel canopy ({} distinct colours)",
                o.distinct_colors
            );
        }
        Err(e) => {
            eprintln!("SKIP wire seating pixel gate: capture unavailable: {e}");
        }
    }
}
