//! Depicted light-source voxels carry emissive code 3
//! (dormant source; Joey 2026-12-26 live-emitter glow
//! must come from the model, not an overlay square).
//! The engine recolours code-3 voxels only when a live
//! emitter seats at the tile, so a dead lamp's head is
//! marked but dark, and non-source models carry none.

use std::path::PathBuf;
use voxelizer::*;

fn ultica_dir() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        manifest.join("../../../cdda-voxel/fork-src/tilesets/gfx/UltimateCataclysm"),
        manifest.join("../../fork-src/tilesets/gfx/UltimateCataclysm"),
    ];
    for c in &candidates {
        if c.join("tile_info.json").exists() {
            return c.clone();
        }
    }
    panic!("UltiCa tileset not found; tried {candidates:?}");
}

fn load(sprite_id: &str) -> image::RgbaImage {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let entry = ts
        .entries
        .get(sprite_id)
        .unwrap_or_else(|| panic!("tileset has {sprite_id}"));
    composite_entry(&ts, entry).expect("sprite composites")
}

fn code3_rows(m: &PropModel) -> Vec<u32> {
    let [w, h, d] = m.size;
    let mut rows = Vec::new();
    for y in 0..h {
        let mut any = false;
        for z in 0..d {
            for x in 0..w {
                if m.emissive_at(x, y, z) == 3 {
                    assert!(m.get(x, y, z).is_some(), "code 3 on empty voxel");
                    any = true;
                }
            }
        }
        if any {
            rows.push(y);
        }
    }
    rows
}

#[test]
fn lamp_heads_marked_dormant_source() {
    // Street light: head disc rows at the top of the post.
    let sprite = load("f_street_light");
    let m = model_for("f_street_light", &sprite).expect("street light model");
    let rows = code3_rows(&m);
    assert!(!rows.is_empty(), "street-light head marked");
    assert!(
        rows.iter().all(|&y| y + 8 >= m.size[1]),
        "only head rows marked: {rows:?} of height {}",
        m.size[1]
    );

    // Floor lamp: shade + bulb (manual model y 30..=41),
    // never the pole/base/cap.
    let sprite = load("f_floor_lamp");
    let m = model_for("f_floor_lamp", &sprite).expect("floor lamp model");
    let rows = code3_rows(&m);
    assert_eq!(
        rows,
        (30..=41).collect::<Vec<_>>(),
        "floor-lamp shade rows marked"
    );

    // Machinery light: lens-coloured voxels only.
    let sprite = load("f_machinery_light");
    let m = model_for("f_machinery_light", &sprite).expect("machinery light model");
    let rows = code3_rows(&m);
    assert!(!rows.is_empty(), "machinery lens marked");
    assert!(
        rows.iter().all(|&y| y >= 50),
        "only head-band lens voxels marked: {rows:?}"
    );

    // Exodii lamp (def light_emitted 90): marked somewhere
    // in the upper body, not the base.
    let sprite = load("f_exodii_lamp");
    let m = model_for("f_exodii_lamp", &sprite).expect("exodii lamp model");
    let rows = code3_rows(&m);
    assert!(!rows.is_empty(), "exodii lamp marked");
    assert!(
        rows.iter().all(|&y| y * 3 >= m.size[1]),
        "exodii base unmarked: {rows:?} of {}",
        m.size[1]
    );
}

fn code3_count(m: &PropModel) -> usize {
    let [w, h, d] = m.size;
    let mut n = 0;
    for y in 0..h {
        for z in 0..d {
            for x in 0..w {
                if m.emissive_at(x, y, z) == 3 {
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn tier1_furniture_sources_marked() {
    // Tier 1 (Joey 2026-12-28): backend def light_emitted
    // sources whose depicted subset was unmarked.
    // Console screen: exact pure-green voxels only.
    let sprite = load("f_console");
    let m = model_for("f_console", &sprite).expect("console model");
    assert_eq!(code3_count(&m), 513, "console screen voxels marked");
    let rows = code3_rows(&m);
    assert!(
        rows.iter().all(|&y| (22..=27).contains(&y)),
        "only screen rows marked: {rows:?}"
    );
    let [w, h, d] = m.size;
    for y in 0..h {
        for z in 0..d {
            for x in 0..w {
                if m.emissive_at(x, y, z) == 3 {
                    let px = m.get(x, y, z).expect("marked voxel solid");
                    assert_eq!([px[0], px[1], px[2]], [12, 255, 0]);
                }
            }
        }
    }
    // Broken console: no green, no marking.
    let sprite = load("f_console_broken");
    let m = model_for("f_console_broken", &sprite).expect("broken console model");
    assert_eq!(code3_count(&m), 0, "broken console unmarked");

    // Glowing tendril: blue voxels only.
    let sprite = load("f_alien_tendril");
    let m = model_for("f_alien_tendril", &sprite).expect("tendril model");
    assert_eq!(code3_count(&m), 508, "tendril blue voxels marked");
    let [w, h, d] = m.size;
    for y in 0..h {
        for z in 0..d {
            for x in 0..w {
                if m.emissive_at(x, y, z) == 3 {
                    let px = m.get(x, y, z).expect("marked voxel solid");
                    assert!(
                        px[2] > 100 && px[2] as i32 > px[0] as i32 + 20,
                        "tendril mark is blue: {px:?}"
                    );
                }
            }
        }
    }

    // Wafting anemone: teal tendril tips only.
    let sprite = load("f_alien_anemone");
    let m = model_for("f_alien_anemone", &sprite).expect("anemone model");
    assert_eq!(code3_count(&m), 125, "anemone teal voxels marked");
    let rows = code3_rows(&m);
    assert!(
        rows.iter().all(|&y| y >= 13),
        "anemone base unmarked: {rows:?}"
    );

    // Organ pod (ASSISTANT DEFAULT subset): pod body rows
    // y 19..=34; stalk (y 7..=13) and base bulb unmarked.
    let sprite = load("f_alien_pod_organ");
    let m = model_for("f_alien_pod_organ", &sprite).expect("pod model");
    let rows = code3_rows(&m);
    assert_eq!(
        rows,
        (19..=34).collect::<Vec<_>>(),
        "pod body rows marked, stalk excluded"
    );
    assert!(code3_count(&m) > 0);

    // Fleshy altar (ASSISTANT DEFAULT subset): topmost
    // voxel of each column only.
    let sprite = load("f_alien_table");
    let m = model_for("f_alien_table", &sprite).expect("alien table model");
    let [w, h, d] = m.size;
    let mut tops = 0;
    for z in 0..d {
        for x in 0..w {
            let top = (0..h).rev().find(|&y| m.get(x, y, z).is_some());
            for y in 0..h {
                let marked = m.emissive_at(x, y, z) == 3;
                assert_eq!(marked, Some(y) == top, "table top-only at ({x},{y},{z})");
            }
            if top.is_some() {
                tops += 1;
            }
        }
    }
    assert_eq!(code3_count(&m), tops, "one marked voxel per column");
}

#[test]
fn non_source_models_unmarked() {
    for id in ["f_table", "f_utility_pole", "f_dancing_pole"] {
        let sprite = load(id);
        if let Some(m) = model_for(id, &sprite) {
            assert!(
                code3_rows(&m).is_empty(),
                "{id} carries no dormant-source voxels"
            );
        }
    }
}

#[test]
fn terrain_source_surfaces_marked() {
    for id in ["t_lava", "t_floor_olight", "t_utility_light"] {
        let sprite = load(id);
        let (m, _kind, _surface) =
            terrain_model_for(id, &sprite, None).unwrap_or_else(|| panic!("{id} model"));
        let rows = code3_rows(&m);
        assert!(!rows.is_empty(), "{id} surface marked");
        assert!(
            rows.iter().all(|&y| y + 4 >= m.size[1]),
            "{id} only top surface marked: {rows:?} of {}",
            m.size[1]
        );
    }
    // Ichor (quality loop 2026-12-28): only a deterministic
    // noise subset of top columns is marked, so unmarked
    // columns keep the sprite's olive variation under the
    // spill instead of the whole surface recolouring to one
    // flat saturated yellow. Top-only, and both marked and
    // unmarked top columns must exist.
    let sprite = load("t_nm_ichor_sh");
    let (m, _kind, _surface) =
        terrain_model_for("t_nm_ichor_sh", &sprite, None).expect("ichor model");
    let [w, h, d] = m.size;
    let (mut tops, mut marked_tops) = (0usize, 0usize);
    for z in 0..d {
        for x in 0..w {
            let top = (0..h).rev().find(|&y| m.get(x, y, z).is_some());
            for y in 0..h {
                if m.emissive_at(x, y, z) == 3 {
                    assert_eq!(Some(y), top, "ichor mark top-only at ({x},{y},{z})");
                }
            }
            if let Some(y) = top {
                tops += 1;
                if m.emissive_at(x, y, z) == 3 {
                    marked_tops += 1;
                }
            }
        }
    }
    assert!(tops > 0, "ichor has top columns");
    assert!(
        marked_tops * 4 >= tops && marked_tops * 4 <= tops * 3,
        "ichor marked subset is a minority-to-majority share, not the whole surface: {marked_tops}/{tops}"
    );
    assert!(
        marked_tops < tops,
        "ichor surface keeps unmarked columns for variation"
    );

    // Ordinary floor: nothing.
    let sprite = load("t_floor");
    let (m, _, _) = terrain_model_for("t_floor", &sprite, None).expect("floor model");
    assert!(code3_rows(&m).is_empty(), "plain floor unmarked");
}
