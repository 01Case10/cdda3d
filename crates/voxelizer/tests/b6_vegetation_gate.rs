//! B6 vegetation/organic (2026-12-25): shape/readability
//! gate. Assertions fail on shell-box / tall-post models:
//! sprite-aspect proportions (fungal mat is low, trunk is
//! a fallen log, bamboo shoots are low), identity marks
//! front AND back, no full-tile slab for organic objects.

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

fn model(id: &str) -> props::PropModel {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let entry = ts.entries.get(id).unwrap_or_else(|| panic!("tileset has {id}"));
    let sprite = terrain_fg_image(&ts, entry)
        .or_else(|| composite_entry(&ts, entry))
        .expect("sprite");
    let (m, kind, _) = props::terrain_model_for(id, &sprite, None).expect("terrain model");
    assert_eq!(kind, props::TerrainModelKind::Standing, "{id}: kind");
    m
}

fn extent(m: &props::PropModel, y: u32) -> (u32, u32) {
    let (mut x0, mut x1, mut z0, mut z1) = (32i32, -1i32, 32i32, -1i32);
    for x in 0..m.size[0] {
        for z in 0..m.size[2] {
            if m.get(x, y, z).is_some() {
                x0 = x0.min(x as i32);
                x1 = x1.max(x as i32);
                z0 = z0.min(z as i32);
                z1 = z1.max(z as i32);
            }
        }
    }
    if x1 < 0 {
        (0, 0)
    } else {
        ((x1 - x0 + 1) as u32, (z1 - z0 + 1) as u32)
    }
}

fn fill(m: &props::PropModel) -> usize {
    let mut n = 0;
    for x in 0..m.size[0] {
        for y in 0..m.size[1] {
            for z in 0..m.size[2] {
                if m.get(x, y, z).is_some() {
                    n += 1;
                }
            }
        }
    }
    n
}

fn any_color(
    m: &props::PropModel,
    pred: impl Fn([u8; 4]) -> bool,
    y0: u32,
    y1: u32,
    z0: u32,
    z1: u32,
) -> bool {
    for x in 0..m.size[0] {
        for y in y0..=y1.min(m.size[1] - 1) {
            for z in z0..=z1 {
                if let Some(c) = m.get(x, y, z) {
                    if pred(c.0) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[test]
fn b6_fungus_mat_low_mound_dome() {
    let mat = model("t_fungus");
    assert!(mat.size[1] <= 14, "fungal mat low: {:?}", mat.size);
    let (ex, ez) = extent(&mat, 3);
    assert!(ex >= 24 && ez >= 24, "mat covers tile {ex}x{ez}");
    let pale = |c: [u8; 4]| c[0] > 120 && c[1] > 140 && c[2] > 140;
    assert!(any_color(&mat, pale, 0, 10, 20, 31), "pale mycelium front");
    assert!(any_color(&mat, pale, 0, 10, 0, 11), "pale mycelium back");

    let mound = model("t_fungus_mound");
    assert!((20..=38).contains(&mound.size[1]), "mound dome height {:?}", mound.size);
    let (base, _) = extent(&mound, 3);
    let (top, _) = extent(&mound, mound.size[1] - 4);
    assert!(base >= 26 && top < base - 6, "dome tapers {base}->{top}");
    assert!(mound.get(0, 14, 0).is_none(), "dome corner air");
    assert!(mound.get(16, 14, 16).is_some(), "dome solid core");
}

#[test]
fn b6_trunk_fallen_log_stump() {
    let log = model("t_trunk");
    assert!(log.size[1] <= 20, "fallen log low: {:?}", log.size);
    let (ex, ez) = extent(&log, 7);
    assert!(ez >= 28 && ex <= 18, "log axis z extent {ex}x{ez}");
    assert!(log.get(16, 7, 16).is_some(), "log solid core");
    assert!(log.get(2, 7, 16).is_none(), "log side air");

    let stump = model("t_stump");
    assert!((16..=30).contains(&stump.size[1]), "stump height {:?}", stump.size);
    let (ex, ez) = extent(&stump, 12);
    assert!(ex <= 26 && ez <= 26, "stump not slab {ex}x{ez}");
    assert!(stump.get(0, 12, 0).is_none(), "stump corner air");
    assert!(stump.get(16, 12, 16).is_some(), "stump solid core");
    // Pale cut top.
    let pale = |c: [u8; 4]| c[0] > 140 && c[1] > 130 && c[2] < 130;
    assert!(
        any_color(&stump, pale, stump.size[1] - 3, stump.size[1] - 1, 8, 23),
        "stump pale top"
    );
}

#[test]
fn b6_apiary_hive_box() {
    for id in ["t_apiary", "t_apiary_empty"] {
        let m = model(id);
        assert!((30..=46).contains(&m.size[1]), "{id} hive height {:?}", m.size);
        let (ex, ez) = extent(&m, 16);
        assert!((22..=30).contains(&ex), "{id} width {ex}");
        assert!((16..=26).contains(&ez), "{id} depth {ez} not full tile");
        let orange = |c: [u8; 4]| c[0] > 170 && (80..170).contains(&c[1]) && c[2] < 80;
        assert!(any_color(&m, orange, 8, 30, 24, 31), "{id} orange front");
        assert!(any_color(&m, orange, 8, 30, 0, 7), "{id} orange back");
        let dark = |c: [u8; 4]| c[0] < 60 && c[1] < 60 && c[2] < 60;
        assert!(any_color(&m, dark, 6, 30, 23, 27), "{id} dark slot/entrance front");
    }
}

#[test]
fn b6_claymound_triffid_mounds() {
    for id in ["t_claymound", "t_claymound_underground"] {
        let m = model(id);
        assert!((14..=30).contains(&m.size[1]), "{id} mound height {:?}", m.size);
        let (base, _) = extent(&m, 3);
        let (top, _) = extent(&m, m.size[1] - 4);
        assert!(base >= 24 && top < base - 4, "{id} tapers {base}->{top}");
        assert!(m.get(0, 10, 0).is_none(), "{id} corner air");
        assert!(m.get(16, 8, 16).is_some(), "{id} solid core");
    }
    let m = model("t_triffid_leaves");
    assert!((24..=42).contains(&m.size[1]), "triffid leaf mound height {:?}", m.size);
    let (top, _) = extent(&m, m.size[1] - 4);
    assert!(top < 30, "leaf mound rounds off {top}");
    assert!(m.get(0, 20, 0).is_none(), "leaf mound corner air");
    let green = |c: [u8; 4]| c[1] > 90 && c[1] > c[0] + 20;
    assert!(any_color(&m, green, 10, 36, 22, 31), "green leaves front");
    assert!(any_color(&m, green, 10, 36, 0, 9), "green leaves back");
}

#[test]
fn b6_bamboo_shoots_low_tall_culms() {
    for id in ["t_bamboo", "t_bamboo_long", "t_bamboo_harvested"] {
        let m = model(id);
        assert!(m.size[1] <= 24, "{id} shoots low: {:?}", m.size);
        let green = |c: [u8; 4]| c[1] > 80 && c[1] >= c[0];
        assert!(any_color(&m, green, 2, 20, 16, 31), "{id} green shoots front");
        assert!(any_color(&m, green, 2, 20, 0, 15), "{id} green shoots back");
    }
    // Harvested is sparser than young shoots.
    assert!(
        fill(&model("t_bamboo_harvested")) < fill(&model("t_bamboo")),
        "harvested sparser than bamboo: {} vs {}", fill(&model("t_bamboo_harvested")), fill(&model("t_bamboo"))
    );
    for id in ["t_bamboo_tall", "t_bamboo_dead"] {
        let m = model(id);
        assert!(m.size[1] >= 36, "{id} tall culms {:?}", m.size);
        // Multiple culms: front row at mid height has air gaps.
        let mut gaps = 0;
        for x in 4..28 {
            if (0..32).all(|z| m.get(x, 24, z).is_none()) {
                gaps += 1;
            }
        }
        assert!(gaps >= 6, "{id} culm gaps {gaps}");
    }
}

#[test]
fn b6_young_trees() {
    let m = model("t_tree_young");
    assert!((48..=74).contains(&m.size[1]), "young tree height {:?}", m.size);
    assert!(m.get(16, 6, 16).is_some(), "trunk core low");
    let (canopy, _) = extent(&m, m.size[1] - 16);
    assert!(canopy >= 18, "canopy wide {canopy}");
    assert!(m.get(0, m.size[1] - 16, 0).is_none(), "canopy corner air");

    let f = model("t_tree_fungal_young");
    assert!(f.size[1] >= 44, "fungal spire tall {:?}", f.size);
    let (ex, _) = extent(&f, 28);
    assert!(ex <= 22, "fungal spire narrow {ex}");
    let pale = |c: [u8; 4]| c[0] > 130 && c[1] > 150 && c[2] > 150;
    assert!(any_color(&f, pale, 20, 48, 16, 31), "pale spire front");
}
