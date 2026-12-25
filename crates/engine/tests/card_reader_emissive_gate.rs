//! Card-reader emissive engine gate (Joey 2026-12-25):
//! per-voxel emissive codes stamp alpha markers, become
//! RT flags, and reach raster vertices; a plain model
//! (broken-reader control) carries none.

use engine::materials::PropModelData;
use engine::snapshot_world::PropModelCells;
use mesher::block::{EMISSIVE_ALPHA, EMISSIVE_SLOT_ALPHA};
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

/// 4x2x1 plate: palette 0 plain housing, 1 window
/// (emissive 1), 2 slot (emissive 2).
fn plate(glow: bool) -> PropModelData {
    PropModelData {
        size: [4, 2, 1],
        palette: vec![[120, 120, 120], [180, 30, 30], [255, 40, 40]],
        emissive_palette: if glow { vec![0, 1, 2] } else { Vec::new() },
        voxels: vec![0, 1, 1, 2, 0, 1, 1, 0],
    }
}

fn stamp(glow: bool) -> FineLayer {
    let scale = WorldScale::default();
    let mut layer = FineLayer::new(scale.blocks_per_z_level as i32 * 32);
    let model = plate(glow);
    let adapter = PropModelCells::new(&model, &colour_block);
    stamp_model_rotated(&mut layer, (0, 0), 0, &adapter, 0).expect("stamp");
    layer
}

#[test]
fn emissive_markers_stamp_and_flag() {
    let layer = stamp(true);
    let world = treebuild::world::VoxelWorld::from_fine_layer(&layer);
    let (mut window, mut slot, mut plain) = (0, 0, 0);
    for (_pos, cell) in world.iter() {
        if cell.flags & treebuild::world::FLAG_EMISSIVE_SLOT != 0 {
            slot += 1;
            assert_eq!(cell.alpha, 1.0);
        } else if cell.flags & treebuild::world::FLAG_EMISSIVE != 0 {
            window += 1;
            assert_eq!(cell.alpha, 1.0);
        } else {
            plain += 1;
        }
    }
    assert_eq!((window, slot, plain), (4, 1, 3));

    // Raster vertices carry the markers.
    let mut map = mesher::chunk::ChunkMap::new(WorldScale::default());
    map.add_chunk([0, 0], 1);
    let meshes =
        mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), false).expect("mesh");
    let (mut wv, mut sv) = (0, 0);
    for pass in &meshes.meshes {
        for color in &pass.colors {
            if (color[3] - EMISSIVE_ALPHA).abs() < 0.01 {
                wv += 1;
            }
            if (color[3] - EMISSIVE_SLOT_ALPHA).abs() < 0.01 {
                sv += 1;
            }
        }
    }
    assert!(wv > 0 && sv > 0, "markers in mesh: window {wv} slot {sv}");

    // Control: no emissive palette -> no flags/markers
    // (broken reader shape).
    let layer = stamp(false);
    let world = treebuild::world::VoxelWorld::from_fine_layer(&layer);
    assert!(
        world.iter().all(|(_, c)| c.flags
            & (treebuild::world::FLAG_EMISSIVE | treebuild::world::FLAG_EMISSIVE_SLOT)
            == 0),
        "plain model carries no emissive flags"
    );
}
