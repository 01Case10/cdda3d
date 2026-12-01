//! Fine-tree span gate (fix/rt-fine-span, 2026-11-30): a fine
//! world whose extent exceeds the depth-6 span (4^6 = 4096 fine
//! units) must still build, with every cell actually in the tree.
//!
//! Background: the city scene is 144 tiles wide; its fine world
//! (`VoxelWorld::from_fine_layer`) is expressed in fine units
//! (32 per tile), so the fine extent is 144 * 32 = 4608 > 4096.
//! `build_tree`'s auto-depth used to clamp at depth 6, so any fine
//! cell past 4096 on an axis was rejected with
//! `BuildError::OutOfBounds` — on the city that was the prop cell
//! [12, 4362, 45] (tile (0, 136), local (12, 10), fine z 45), and
//! the RT capture path had to run with the fine scene off, leaving
//! standing terrain (walls, trees) at flat semantic colour.
//!
//! This gate reproduces that exact span geometry synthetically
//! (a handful of cells, no city build): the reported cell, the
//! near origin, and the far corners that set the 4608 extent.
//! It asserts the cells are not merely accepted but retrievable
//! as leaves at their exact coordinates — no silent truncation
//! or clamping into the span passes.

use treebuild::build::{build_tree, BuildConfig};
use treebuild::cpu::{occupied_at, point_node};
use treebuild::world::{VoxelCell, VoxelWorld};

/// Fine units per tile edge (`mesher::fine::FINE`).
const FINE: i32 = 32;
/// City width in tiles (`crates/sim/scenes/city.toml`).
const CITY_TILES: i32 = 144;
/// City fine extent: 144 * 32 = 4608 — past the depth-6 span 4096.
const CITY_FINE_EXTENT: i32 = CITY_TILES * FINE;

fn cell() -> VoxelCell {
    VoxelCell::new([0.4, 0.3, 0.2], 7)
}

/// Cells: the exact prop cell the city build rejected, a cell at
/// the fine origin, and the far x/y corners that force the 4608
/// extent (plus the top of the 3-level z range: 3 levels * 96).
fn city_span_world() -> (VoxelWorld, Vec<[i32; 3]>) {
    let cells = vec![
        [0, 0, 0],
        [12, 4362, 45], // the reported rejection: tile (0,136) local (12,10)
        [CITY_FINE_EXTENT - 1, 0, 0],
        [0, CITY_FINE_EXTENT - 1, 0],
        [CITY_FINE_EXTENT - 1, CITY_FINE_EXTENT - 1, 287],
        [2312, 2312, 96], // scene centre, second z level
    ];
    let mut world = VoxelWorld::new();
    for &p in &cells {
        world.set(p, cell());
    }
    (world, cells)
}

#[test]
fn fine_world_wider_than_depth6_span_builds_with_cells_present() {
    let (world, cells) = city_span_world();
    let built = build_tree(&world, BuildConfig::default())
        .expect("fine world with 4608 extent must build, not reject cells past 4096");
    assert!(
        built.size >= CITY_FINE_EXTENT as u32,
        "tree span {} must cover the fine extent {CITY_FINE_EXTENT}",
        built.size
    );
    assert_eq!(built.voxel_count, cells.len(), "no cell may be dropped");
    for &p in &cells {
        assert!(occupied_at(&built, p), "cell {p:?} must be in the tree");
        let node = point_node(&built, p).expect("point query must find the leaf");
        assert_eq!(
            built.leaf_voxel(node),
            Some(p),
            "leaf for {p:?} must reconstruct to its exact coordinates"
        );
    }
}

#[test]
fn worlds_within_depth6_span_keep_depth6() {
    // A 128-tile fine world is exactly 4096 fine units: depth 6
    // covers it, and the fix must not inflate every existing
    // scene's tree by changing depths that already worked.
    let mut world = VoxelWorld::new();
    world.set([0, 0, 0], cell());
    world.set([4095, 4095, 95], cell());
    let built = build_tree(&world, BuildConfig::default()).expect("4096-extent world builds");
    assert_eq!(built.depth, 6);
    assert_eq!(built.size, 4096);
    assert!(occupied_at(&built, [4095, 4095, 95]));

    // And a small coarse world keeps its small depth.
    let mut small = VoxelWorld::new();
    small.set([0, 0, 0], cell());
    small.set([23, 23, 5], cell());
    let built = build_tree(&small, BuildConfig::default()).expect("small world builds");
    assert_eq!(built.depth, 3); // 4^2 = 16 < 24 <= 64 = 4^3
    assert!(occupied_at(&built, [23, 23, 5]));
}
