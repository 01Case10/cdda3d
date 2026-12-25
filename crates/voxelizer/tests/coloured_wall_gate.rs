//! Coloured-wall Mockup C gate (Joey 2026-12-25): the 60-id
//! coloured-wall family (5 bases x 12 colours) bakes with HSV
//! saturation scaled x0.35, hue/value preserved, at pack build.
//! Synthetic tileset: family members in their real UltiCa dominant
//! colours, beige `t_wall` and near-miss `t_wall_broken` controls
//! that must stay byte-identical in colour.

use image::{Rgba, RgbaImage};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use tileset::{SpriteGeom, SpriteRef, TileEntry, Tileset};
use voxelizer::*;

const BLUE: [u8; 3] = [36, 102, 208]; // t_wall_b dominant, S=0.83
const PURPLE: [u8; 3] = [183, 106, 243]; // t_wall_p dominant, S=0.56
const ORANGE: [u8; 3] = [209, 92, 35]; // t_*_orange dominant, S=0.83
const BEIGE: [u8; 3] = [214, 207, 192]; // t_wall dominant, S=0.10
const RED: [u8; 3] = [200, 30, 30]; // near-miss control, S=0.85

fn hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn dominant(img: &RgbaImage) -> [u8; 3] {
    let mut counts: BTreeMap<[u8; 3], u32> = BTreeMap::new();
    for p in img.pixels() {
        if p[3] >= 128 {
            *counts.entry([p[0], p[1], p[2]]).or_default() += 1;
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).unwrap().0
}

fn sprite_png(dir: &PathBuf, name: &str, rgb: [u8; 3]) -> PathBuf {
    // 32x32: 4px darker trim band on top, solid colour below,
    // like the UltiCa wall sprites.
    let mut img = RgbaImage::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            let c = if y < 4 {
                [rgb[0] / 3, rgb[1] / 3, rgb[2] / 3]
            } else {
                rgb
            };
            img.put_pixel(x, y, Rgba([c[0], c[1], c[2], 255]));
        }
    }
    let p = dir.join(format!("{name}.png"));
    img.save(&p).unwrap();
    p
}

fn entry(id: &str, sprite: &str) -> TileEntry {
    TileEntry {
        ids: vec![id.to_string()],
        fg: Some(SpriteRef::Name(sprite.to_string())),
        bg: None,
        multitile: false,
        rotates: false,
        additional_tiles: BTreeMap::new(),
        sheet_file: None,
    }
}

fn synthetic_tileset(dir: &PathBuf) -> Tileset {
    let members: [(&str, [u8; 3]); 5] = [
        ("t_wall_b", BLUE),
        ("t_wall_p", PURPLE),
        ("t_concrete_wall_orange", ORANGE),
        ("t_wall", BEIGE),
        ("t_wall_broken", RED),
    ];
    let mut entries = BTreeMap::new();
    let mut sprites_by_name = BTreeMap::new();
    for (id, rgb) in members {
        let sprite = format!("{id}_sprite");
        let png = sprite_png(dir, &sprite, rgb);
        sprites_by_name.insert(
            sprite.clone(),
            SpriteGeom {
                name: sprite.clone(),
                width: 32,
                height: 32,
                offset_x: 0,
                offset_y: 0,
                sheet_file: String::new(),
                png_path: Some(png),
            },
        );
        let mut e = entry(id, &sprite);
        if id == "t_wall_b" {
            // Multitile edge subtile: its variant layers must
            // desaturate too.
            e.multitile = true;
            let edge_sprite = "t_wall_b_edge_ew".to_string();
            let png = sprite_png(dir, &edge_sprite, BLUE);
            sprites_by_name.insert(
                edge_sprite.clone(),
                SpriteGeom {
                    name: edge_sprite.clone(),
                    width: 32,
                    height: 32,
                    offset_x: 0,
                    offset_y: 0,
                    sheet_file: String::new(),
                    png_path: Some(png),
                },
            );
            e.additional_tiles
                .insert("edge".to_string(), entry("edge", &edge_sprite));
        }
        entries.insert(id.to_string(), e);
    }
    Tileset {
        name: "synthetic".into(),
        base_width: 32,
        base_height: 32,
        sheets: BTreeMap::new(),
        entries,
        sprites_by_name,
        sprites_by_index: BTreeMap::new(),
        root: dir.clone(),
        composed: false,
        billboard_only: BTreeSet::new(),
    }
}

#[test]
fn coloured_walls_bake_at_saturation_x035() {
    let dir = std::env::temp_dir().join(format!("vox_cwall_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ts = synthetic_tileset(&dir);
    let cfg = VoxelizerConfig {
        emit_v2: true,
        ..Default::default()
    };
    let out = dir.join("pack");
    run(&ts, &cfg, &out).expect("voxelizer run");
    let pack: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("materials.json")).unwrap())
            .unwrap();
    let mats = pack["materials"].as_array().unwrap();
    let mat = |id: &str| {
        mats.iter()
            .find(|m| m["id"] == id)
            .unwrap_or_else(|| panic!("material {id}"))
    };
    let layer = |idx: u64| {
        image::open(out.join("blocks").join(format!("layer_{idx:04}.png")))
            .unwrap()
            .to_rgba8()
    };

    // Family members: side-layer dominant saturation = source x0.35,
    // hue and value preserved.
    for (id, src) in [
        ("t_wall_b", BLUE),
        ("t_wall_p", PURPLE),
        ("t_concrete_wall_orange", ORANGE),
    ] {
        let side = layer(mat(id)["side_layer"].as_u64().unwrap());
        let got = dominant(&side);
        let (h0, s0, v0) = hsv(src);
        let (h1, s1, v1) = hsv(got);
        assert!(
            (s1 - s0 * 0.35).abs() < 0.02,
            "{id}: side dominant {got:?} S={s1:.3}, want {:.3}",
            s0 * 0.35
        );
        assert!((h1 - h0).abs() < 0.01, "{id}: hue {h1:.3} vs {h0:.3}");
        assert!((v1 - v0).abs() < 0.01, "{id}: value {v1:.3} vs {v0:.3}");
        // Top layer (generated wall cap) must not stay neon either.
        let top = layer(mat(id)["top_layer"].as_u64().unwrap());
        let (_, s_top, _) = hsv(dominant(&top));
        assert!(s_top < 0.40, "{id}: top dominant S={s_top:.3} still neon");
    }

    // Multitile edge variant layer desaturates too.
    let edge = mat("t_wall_b")["subtile_layers"]["edge"][0].as_u64().unwrap();
    let (_, s_edge, _) = hsv(dominant(&layer(edge)));
    assert!(
        (s_edge - hsv(BLUE).1 * 0.35).abs() < 0.02,
        "t_wall_b edge S={s_edge:.3}"
    );

    // Prop-model palette (v2 models table) carries no neon colour.
    let blue_idx = mat("t_wall_b")["material_index"].as_u64().unwrap();
    if let Some(models) = pack["models"].as_array() {
        for m in models.iter().filter(|m| m["material_index"] == blue_idx) {
            for c in m["palette"].as_array().unwrap() {
                let rgb = [
                    c[0].as_u64().unwrap() as u8,
                    c[1].as_u64().unwrap() as u8,
                    c[2].as_u64().unwrap() as u8,
                ];
                assert!(
                    hsv(rgb).1 <= hsv(BLUE).1 * 0.35 + 0.02,
                    "t_wall_b model palette neon {rgb:?}"
                );
            }
        }
    }

    // Controls: beige t_wall and near-miss t_wall_broken unchanged.
    for (id, src) in [("t_wall", BEIGE), ("t_wall_broken", RED)] {
        let side = layer(mat(id)["side_layer"].as_u64().unwrap());
        assert_eq!(dominant(&side), src, "{id} must not be recoloured");
    }
}
