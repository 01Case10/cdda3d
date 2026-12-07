//! Void-entry gate (batch 12, the final batch, 2026-12-01).
//!
//! The four open-air defs (`t_open_air`, `t_open_air_rooved`,
//! `t_open_air_rooved_outside`, `t_floor_brood_fake`) carry
//! EMPTY generated entries by Joey's called decision: a
//! zero-solid-voxel model plus fully transparent layers, so
//! the def seats and renders as nothing and the defs-wide
//! gate goes fully green (282/282). This test locks the
//! mechanism end to end, against the REAL generated set —
//! not a fixture model:
//!
//! 1. The loader accepts the empty model: each void id's
//!    active-table entry exists, carries a model, and that
//!    model has exactly 0 solid voxels. (A rejected model
//!    would fail the load, and a missing one would fail the
//!    defs-wide gate — but neither failure would say *why*
//!    the void renders as nothing, which is what this test
//!    is for.)
//! 2. The coarse path samples nothing: every layer the
//!    entry points at is a 32x32 RGBA image whose alpha is 0
//!    everywhere.
//! 3. The fine path stamps nothing: `stamp_terrain` over a
//!    column carrying a void tile stamps zero fine-layer
//!    cells at that tile, while the neighbouring grass
//!    control tile stamps normally — the void contributes
//!    nothing to the scene, it does not merely hide behind
//!    another model.
//!
//! Skips (loudly, like the fallback gate) when the
//! generated set has not been produced yet.

use std::path::PathBuf;

use engine::materials::{MaterialTable, ModelKind, ModelSurface, PropModelData};
use engine::snapshot_world::{build_columns, stamp_terrain, ColumnSpec};
use mesher::fine::FineLayer;
use mesher::scale::WorldScale;
use mesher::{Block, Pass};
use proto::TileKind;
use sim::DefRegistry;

const VOID_IDS: [&str; 4] = [
    "t_floor_brood_fake",
    "t_open_air",
    "t_open_air_rooved",
    "t_open_air_rooved_outside",
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn gen_dir() -> PathBuf {
    root().join("assets/ultica_run1_generated")
}

fn have_generated() -> bool {
    gen_dir().join("materials.json").exists()
}

fn terrain_id(defs: &proto::TileDefsT, sid: &str) -> u32 {
    defs.defs
        .as_ref()
        .unwrap()
        .iter()
        .find(|d| d.kind == TileKind::Terrain && d.string_id.as_deref() == Some(sid))
        .unwrap_or_else(|| panic!("{sid} present in defs"))
        .id
}

#[test]
fn void_entries_load_with_empty_models() {
    if !have_generated() {
        eprintln!("SKIP void_entries_load_with_empty_models: no generated set");
        return;
    }
    let table = MaterialTable::load_cached(&gen_dir()).expect("generated table loads");
    for sid in VOID_IDS {
        let mat = table.get(sid).unwrap_or_else(|| panic!("{sid} has a generated entry"));
        // (The marked-generated requirement is the defs-wide
        // gate's job — it parses the raw JSON marker. This
        // test is about the entry's content.)
        let model = mat
            .model
            .as_ref()
            .unwrap_or_else(|| panic!("{sid} entry carries a model"));
        assert_eq!(
            model.solid_count(),
            0,
            "{sid} model must be empty (0 solid voxels)"
        );
        // The material fields mirror the base run's own
        // t_open_air entry: transparent, not cutout.
        assert_eq!(mat.transparency, "transparent", "{sid} transparency");
        assert!(mat.transparent, "{sid} transparent flag");
        assert!(!mat.cutout, "{sid} cutout flag");
    }
}

#[test]
fn void_layers_are_fully_transparent() {
    if !have_generated() {
        eprintln!("SKIP void_layers_are_fully_transparent: no generated set");
        return;
    }
    let table = MaterialTable::load_cached(&gen_dir()).expect("generated table loads");
    for sid in VOID_IDS {
        let mat = table.get(sid).unwrap_or_else(|| panic!("{sid} has a generated entry"));
        for (name, layer) in [
            ("top", mat.top_layer),
            ("side", mat.side_layer),
            ("bottom", mat.bottom_layer),
            ("sprite", mat.sprite_layer),
        ] {
            let path = gen_dir().join(format!("blocks/layer_{layer:04}.png"));
            let img = image::open(&path)
                .unwrap_or_else(|e| panic!("{sid} {name} layer readable: {e}"))
                .to_rgba8();
            assert_eq!((img.width(), img.height()), (32, 32), "{sid} {name} layer size");
            let max_alpha = img.pixels().map(|p| p.0[3]).max().unwrap_or(0);
            assert_eq!(
                max_alpha, 0,
                "{sid} {name} layer must be fully transparent (max alpha {max_alpha})"
            );
        }
    }
}

fn coarse_block(_id: u32) -> Block {
    Block {
        id: 7,
        color: [0.5, 0.5, 0.5, 1.0],
        pass: Pass::Opaque,
        tex_layers: None,
    }
}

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

/// Fine-layer blocks at one tile, over a fine z range.
/// Level 1's band is fine z 96..192 (WorldScale default:
/// 3 blocks per level, FINE 32 — level_base_block(1) * 32).
/// The count must be scoped to the void's level: the grass
/// slab at level 0 stamps the same tile's lower band, and
/// counting the whole column would blame the void for the
/// grass under it.
fn tile_blocks(layer: &FineLayer, tx: i32, ty: i32, zlo: i32, zhi: i32) -> usize {
    let mut n = 0usize;
    for fz in zlo..zhi {
        for ly in 0..32 {
            for lx in 0..32 {
                if layer
                    .block_at_fine(tx * 32 + lx, ty * 32 + ly, fz)
                    .is_some()
                {
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn void_tiles_stamp_nothing_in_a_scene() {
    if !have_generated() {
        eprintln!("SKIP void_tiles_stamp_nothing_in_a_scene: no generated set");
        return;
    }
    let table = MaterialTable::load_cached(&gen_dir()).expect("generated table loads");
    let reg = DefRegistry::load(&root().join("tools/sim-defs/generated/defs.json"))
        .expect("defs load");
    let defs = reg.tiledefs().clone();
    let hard = hardcases::DefTable::from_tiledefs(&defs);

    let grass = terrain_id(&defs, "t_grass");
    // (tile x, void id): one void per column, over grass,
    // plus a grass-over-grass control column.
    let voids: [(i32, &str); 4] = [
        (0, "t_open_air_rooved"),
        (1, "t_open_air_rooved_outside"),
        (2, "t_floor_brood_fake"),
        (3, "t_open_air"),
    ];
    let mut columns: Vec<ColumnSpec> = voids
        .iter()
        .map(|(x, sid)| ColumnSpec {
            x: *x,
            y: 0,
            z_min: 0,
            terrain: vec![grass, terrain_id(&defs, sid)],
        })
        .collect();
    columns.push(ColumnSpec {
        x: 4,
        y: 0,
        z_min: 0,
        terrain: vec![grass, grass],
    });

    let resolve = |id: &str| -> Option<(&PropModelData, ModelKind, ModelSurface)> {
        table.get(id).and_then(|m| {
            m.model
                .as_ref()
                .map(|mo| (mo, m.model_kind, m.model_surface))
        })
    };
    let scale = WorldScale::default();
    let mut map = build_columns(&hard, &columns, scale, &coarse_block);
    let mut layer = FineLayer::new(96);
    let report = stamp_terrain(
        &mut map,
        &mut layer,
        &hard,
        &columns,
        scale,
        &resolve,
        &colour_block,
    )
    .expect("stamp succeeds with void models");
    let _ = report;

    // The control column stamps its grass slab at level 1:
    // the harness itself works, so a zero below is the
    // void's doing.
    let control = tile_blocks(&layer, 4, 0, 96, 192);
    assert!(control > 0, "control grass tile stamps ({control} cells)");

    // Every void tile stamps nothing at all at its level.
    for (x, sid) in voids {
        let n = tile_blocks(&layer, x, 0, 96, 192);
        assert_eq!(n, 0, "{sid} tile must stamp nothing ({n} cells)");
    }
}
