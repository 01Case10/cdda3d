//! Translucent model-voxel gate (flat-quality pass 2,
//! lane A, Joey 2026-12-28): per-palette voxel codes 5
//! (translucent volume, sunken-helicopter water) and 6
//! (translucent glass, windshield panes) in the
//! `emissive_palette` channel stamp as Pass::Transparent
//! cells carrying real opacity, become RT
//! FLAG_TRANSPARENT cells with that alpha, and reach
//! the raster transparent mesh; code 0 stays opaque
//! (rotor mast / wreck / frame control).

use engine::materials::PropModelData;
use engine::snapshot_world::PropModelCells;
use mesher::fine::{mesh_chunk_fine, stamp_model_rotated, FineLayer};
use mesher::scale::WorldScale;
use mesher::{Block, Pass};

fn colour_block(rgb: [u8; 3]) -> Block {
    Block {
        id: 42,
        color: [
            rgb[0] as f32 / 255.0,
            rgb[1] as f32 / 255.0,
            rgb[2] as f32 / 255.0,
            1.0,
        ],
        pass: Pass::Opaque,
        tex_layers: None,
    }
}

/// 4x2x1 plate: palette 0 opaque wreck, 1 water volume
/// (code 5), 2 glass (code 6).
fn plate(coded: bool) -> PropModelData {
    PropModelData {
        size: [4, 2, 1],
        palette: vec![[40, 44, 46], [16, 90, 100], [150, 200, 205]],
        emissive_palette: if coded { vec![0, 5, 6] } else { Vec::new() },
        voxels: vec![0, 1, 1, 2, 0, 1, 2, 0],
    }
}

fn stamp(coded: bool) -> FineLayer {
    let scale = WorldScale::default();
    let mut layer = FineLayer::new(scale.blocks_per_z_level as i32 * 32);
    let model = plate(coded);
    let adapter = PropModelCells::new(&model, &colour_block);
    stamp_model_rotated(&mut layer, (0, 0), 0, &adapter, 0).expect("stamp");
    layer
}

#[test]
fn translucent_codes_stamp_blend_and_flag() {
    let layer = stamp(true);
    let world = treebuild::world::VoxelWorld::from_fine_layer(&layer);
    let (mut volume, mut glass, mut opaque) = (0, 0, 0);
    for (_pos, cell) in world.iter() {
        if cell.flags & treebuild::world::FLAG_TRANSPARENT != 0 {
            assert!(
                cell.alpha > 0.15 && cell.alpha < 0.75,
                "translucent alpha is real opacity, got {}",
                cell.alpha
            );
            if cell.color[0] > 0.4 {
                glass += 1;
                assert!(cell.alpha > 0.38 && cell.alpha < 0.5, "glass alpha {}", cell.alpha);
            } else {
                volume += 1;
                assert!(cell.alpha > 0.3 && cell.alpha < 0.38, "volume alpha {}", cell.alpha);
            }
        } else {
            opaque += 1;
            assert_eq!(cell.alpha, 1.0);
        }
    }
    assert_eq!((volume, glass, opaque), (3, 2, 3));

    // Raster: translucent vertices land in the transparent
    // pass mesh with material alpha; opaque pass has none
    // of the partial alphas.
    let mut map = mesher::chunk::ChunkMap::new(WorldScale::default());
    map.add_chunk([0, 0], 1);
    let meshes =
        mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), false).expect("mesh");
    let transparent = &meshes.meshes[Pass::Transparent.index()];
    assert!(
        transparent
            .colors
            .iter()
            .any(|c| c[3] > 0.15 && c[3] < 0.75),
        "transparent mesh carries partial-alpha vertices"
    );
    let opaque_mesh = &meshes.meshes[Pass::Opaque.index()];
    assert!(
        opaque_mesh.colors.iter().all(|c| c[3] == 1.0),
        "opaque mesh alphas stay 1.0"
    );

    // Control: no codes -> everything opaque (pre-change
    // pack shape byte-identical in pass/alpha terms).
    let layer = stamp(false);
    let world = treebuild::world::VoxelWorld::from_fine_layer(&layer);
    assert!(world
        .iter()
        .all(|(_, c)| c.flags & treebuild::world::FLAG_TRANSPARENT == 0 && c.alpha == 1.0));
}
