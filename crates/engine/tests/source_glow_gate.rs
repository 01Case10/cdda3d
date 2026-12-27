//! Live-emitter source glow (Joey 2026-12-26: "Why is the
//! light a square? It should be emitted from the model. We
//! shouldn't just have a random square").
//!
//! The overlay glow volume is gone. Instead, model voxels
//! the voxelizer marks emissive code 3 (potential light
//! source: lamp head, shade, lens) stamp with a dormant
//! marker and render as ordinary paint; when a live emitter
//! seats at that tile, exactly those voxels recolour to the
//! emitter colour at the strong emissive marker. No emitter
//! (dead lamp) = no glow, byte-identical stamp.

use engine::materials::PropModelData;
use engine::scene_prep::apply_emitter_source_glow;
use engine::snapshot_world::PropModelCells;
use mesher::block::{SOURCE_ACTIVE_ALPHA, SOURCE_POTENTIAL_ALPHA};
use mesher::fine::{stamp_model_rotated, FineLayer};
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
        tex_layers: Some([7, 7, 7, 7]),
    }
}

/// 4x2x1 plate: palette 0 post, 1 lens (code 3 potential
/// source), 2 plain trim.
fn lamp() -> PropModelData {
    PropModelData {
        size: [4, 2, 1],
        palette: vec![[80, 80, 80], [240, 230, 200], [60, 60, 60]],
        emissive_palette: vec![0, 3, 0],
        voxels: vec![0, 1, 1, 2, 0, 1, 1, 0],
    }
}

fn stamp_at(tile: (i32, i32)) -> FineLayer {
    let scale = WorldScale::default();
    let mut layer = FineLayer::new(scale.blocks_per_z_level as i32 * 32);
    let model = lamp();
    let adapter = PropModelCells::new(&model, &colour_block);
    stamp_model_rotated(&mut layer, tile, 0, &adapter, 0).expect("stamp");
    layer
}

fn blocks(layer: &FineLayer, tile: (i32, i32)) -> Vec<Block> {
    let mut out = Vec::new();
    for vol in layer.volumes_for_tile(tile) {
        for ly in 0..32 {
            for lx in 0..32 {
                for off in 0..vol.depth_z {
                    if let Some(b) = vol.get(lx, ly, vol.z0 + off) {
                        out.push(b);
                    }
                }
            }
        }
    }
    out
}

fn emitter_at(tile: (i32, i32), kind: u8) -> lighting::Emitter {
    // Lighting game space: x east, y NORTH (negated south).
    lighting::Emitter::new(
        [tile.0 as f32 + 0.5, -(tile.1 as f32 + 0.5), 0.85],
        [0.0, 0.0, -1.0],
        180.0,
        6.0,
        1.4,
        [1.0, 0.6, 0.2],
    )
    .with_kind(kind)
}

#[test]
fn source_voxels_dormant_without_emitter() {
    let layer = stamp_at((3, 4));
    let bs = blocks(&layer, (3, 4));
    let dormant = bs
        .iter()
        .filter(|b| (b.color[3] - SOURCE_POTENTIAL_ALPHA).abs() < 0.01)
        .count();
    assert_eq!(dormant, 4, "lens voxels stamp dormant marker");
    assert!(
        bs.iter()
            .all(|b| (b.color[3] - SOURCE_ACTIVE_ALPHA).abs() > 0.01),
        "dead lamp carries no active emissive marker"
    );
    // RT conversion: dormant source cells are ordinary cells.
    let world = treebuild::world::VoxelWorld::from_fine_layer(&layer);
    assert!(
        world.iter().all(|(_, c)| c.flags
            & (treebuild::world::FLAG_EMISSIVE
                | treebuild::world::FLAG_EMISSIVE_SLOT)
            == 0),
        "dormant source voxels get no RT emissive flag"
    );
    assert!(
        world.iter().all(|(_, c)| c.alpha == 1.0),
        "dormant marker alpha normalized in RT cells"
    );
}

#[test]
fn source_voxels_glow_with_emitter_at_tile() {
    let mut layer = stamp_at((3, 4));
    let n = apply_emitter_source_glow(&mut layer, &[emitter_at((3, 4), 0)]);
    assert_eq!(n, 4, "exactly the lens voxels recolour");
    let bs = blocks(&layer, (3, 4));
    let glowing: Vec<&Block> = bs
        .iter()
        .filter(|b| (b.color[3] - SOURCE_ACTIVE_ALPHA).abs() < 0.01)
        .collect();
    assert_eq!(glowing.len(), 4);
    for b in glowing {
        assert_eq!(&b.color[..3], &[1.0, 0.6, 0.2], "emitter colour");
        assert_eq!(b.tex_layers, None, "flat albedo = emitter colour");
    }
    // RT flags follow.
    let world = treebuild::world::VoxelWorld::from_fine_layer(&layer);
    let flagged = world
        .iter()
        .filter(|(_, c)| c.flags & treebuild::world::FLAG_EMISSIVE_SOURCE != 0)
        .count();
    assert_eq!(flagged, 4, "RT source-emissive flag on lens cells");
    assert!(
        world
            .iter()
            .filter(|(_, c)| c.flags & treebuild::world::FLAG_EMISSIVE_SOURCE != 0)
            .all(|(_, c)| c.color == [1.0, 0.6, 0.2]),
        "RT source cells carry emitter colour, not palette colour"
    );
}

#[test]
fn emitter_elsewhere_or_held_does_not_glow_lamp() {
    // Emitter at another tile: this lamp stays dead.
    let mut layer = stamp_at((3, 4));
    assert_eq!(
        apply_emitter_source_glow(&mut layer, &[emitter_at((9, 9), 0)]),
        0
    );
    // Held-item emitter (kind 2) at the lamp tile: a
    // flashlight in hand must not switch the lamp on.
    let mut layer = stamp_at((3, 4));
    assert_eq!(
        apply_emitter_source_glow(&mut layer, &[emitter_at((3, 4), 2)]),
        0
    );
    // Fire field emitter (kind 3): field volume is the
    // depiction; no model recolour.
    let mut layer = stamp_at((3, 4));
    assert_eq!(
        apply_emitter_source_glow(&mut layer, &[emitter_at((3, 4), 3)]),
        0
    );
}

#[test]
fn headlight_emitter_seats_back_on_part_tile() {
    // Vehicle headlight origin sits 0.9 tiles forward of the
    // part centre (self-shadow offset); the lens model is on
    // the part tile behind the origin.
    let mut layer = stamp_at((5, 5));
    let e = lighting::Emitter::new(
        [5.5 + 0.9, -5.5, 0.5],
        [1.0, 0.0, -0.02],
        45.0,
        14.0,
        2.2,
        [1.0, 0.85, 0.62],
    )
    .with_kind(1);
    assert_eq!(apply_emitter_source_glow(&mut layer, &[e]), 4);
}

#[test]
fn no_overlay_glow_path_remains() {
    // Joey's square: the fx overlay volume for emitter heads
    // must not exist in the frame path.
    let fxwire = include_str!("../src/fxwire.rs");
    let frame = include_str!("../src/frame.rs");
    assert!(
        !fxwire.contains("emitter_glow_instances"),
        "overlay glow constructor removed"
    );
    assert!(
        !frame.contains("emitter_glow_instances"),
        "frame path seats no overlay glow"
    );
}

#[test]
fn composed_headlight_tile_carries_dormant_lens() {
    // The capture car (headlight scene): one headlight part
    // on the front-centre tile. Its composed fine model
    // must carry code-3 lens voxels on the front surface
    // only — no other tile, no whole-car marking.
    use std::collections::HashMap;
    use std::path::PathBuf;
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1");
    if !dir.join("materials.json").exists() {
        eprintln!("SKIP: no ultica pack (assets/ultica_run1)");
        return;
    }
    let raw: &[(&str, [i32; 3], bool)] = &[
        ("wheel", [1, -1, 0], false),
        ("wheel", [1, 1, 0], false),
        ("wheel", [-1, -1, 0], false),
        ("wheel", [-1, 1, 0], false),
        ("frame", [1, 0, 0], false),
        ("frame", [-1, 0, 0], false),
        ("frame", [0, 0, 0], false),
        ("headlight", [1, 0, 0], false),
        ("seat", [0, 0, 0], false),
        ("door", [0, -1, 0], false),
        ("door", [0, 1, 0], false),
        ("trunk", [-1, 0, 0], false),
        ("roof", [0, 0, 0], true),
        ("controls", [0, 0, 0], false),
        ("engine_inline4", [1, 0, 0], false),
    ];
    let mut names: HashMap<String, u32> = HashMap::new();
    let mut vpart_names: HashMap<u32, String> = HashMap::new();
    let mut parts = Vec::new();
    for (base, mount, roof) in raw {
        let id = *names.entry(base.to_string()).or_insert_with(|| {
            let id = vpart_names.len() as u32 + 1;
            vpart_names.insert(id, base.to_string());
            id
        });
        parts.push(vehicles::PartModel {
            key: vehicles::PartKey { vpart: id, mount: *mount },
            abs_pos: [20 - mount[1], 16 + mount[0], 0],
            hp_frac: 255,
            open: false,
            broken: false,
            roof: *roof,
            variant: String::new(),
        });
    }
    let scene = engine::frame::VehicleScene {
        models: vec![vehicles::VehicleModel {
            id: 1,
            name: "car".into(),
            face_deg: 90.0,
            parts,
        }],
        vpart_names,
    };
    let (prop, _covered) = engine::scene_prep::vehicle_fine_scene(&scene, &dir)
        .expect("fine scene builds")
        .expect("car composes");
    let mut lens_tiles = Vec::new();
    for p in &prop.placements {
        let model = &prop
            .models
            .iter()
            .find(|(id, _)| *id == p.furn_id)
            .unwrap()
            .1;
        let [w, h, d] = model.size;
        let mut code3 = Vec::new();
        for y in 0..h {
            for z in 0..d {
                for x in 0..w {
                    if model.emissive_code_at(x, y, z) == 3 {
                        code3.push((x, y, z));
                    }
                }
            }
        }
        if !code3.is_empty() {
            lens_tiles.push((p.x, p.y));
            assert!(
                code3.iter().all(|&(x, y, z)| x >= 30
                    && (18..=25).contains(&y)
                    && (11..=21).contains(&z)),
                "lens voxels on front beltline ellipse only: {code3:?}"
            );
            assert!(
                !code3.contains(&(31, 18, 11)),
                "ellipse corners stay paint"
            );
        }
    }
    assert_eq!(lens_tiles, vec![(20, 17)], "only headlight tile marked");
}
