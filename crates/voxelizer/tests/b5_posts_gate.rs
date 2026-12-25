//! B5 posts-columns (2026-12-25): shape/readability gate.
//! Assertions chosen to FAIL on shell-box / silhouette
//! models and pass on shaped builders: sprite-aspect
//! proportions, identity marks on front AND back, no
//! full-tile slab at mid height for post objects.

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

fn model(id: &str) -> (props::PropModel, Option<props::TerrainSurface>) {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let entry = ts.entries.get(id).unwrap_or_else(|| panic!("tileset has {id}"));
    let sprite = terrain_fg_image(&ts, entry)
        .or_else(|| composite_entry(&ts, entry))
        .expect("sprite");
    let (m, kind, surface) =
        props::terrain_model_for(id, &sprite, None).expect("terrain model");
    assert_eq!(kind, props::TerrainModelKind::Standing, "{id}: kind");
    (m, surface)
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
fn b5_radio_tower_lattice() {
    let (m, _) = model("t_radio_tower");
    // Concrete base low, open lattice above: centre air
    // at mid-mast, red brace colour front and back.
    assert!(m.get(16, 3, 16).is_some(), "base solid");
    assert!(m.get(16, 30, 16).is_none(), "lattice centre open");
    let red = |c: [u8; 4]| c[0] > 120 && c[1] < 70 && c[2] < 70;
    assert!(any_color(&m, red, 10, 44, 22, 31), "red braces front");
    assert!(any_color(&m, red, 10, 44, 0, 9), "red braces back");
    let (ex, _) = extent(&m, 30);
    assert!(ex <= 26, "mast narrower than tile: {ex}");
}

#[test]
fn b5_supports_cylinders() {
    for (id, min_w, max_w) in [("t_support_l", 18, 26), ("t_support_s", 13, 20)] {
        let (m, _) = model(id);
        let (ex, ez) = extent(&m, 20);
        assert!(
            (min_w..=max_w).contains(&ex) && (min_w..=max_w).contains(&ez),
            "{id}: round support extent {ex}x{ez}"
        );
        assert!(m.get(0, 20, 0).is_none() && m.get(31, 20, 31).is_none(), "{id} corners air");
        assert!(m.get(16, 20, 16).is_some(), "{id} solid core");
        assert!(m.size[1] >= 40, "{id} tall: {:?}", m.size);
    }
}

#[test]
fn b5_obelisks_tapered_distinct() {
    for id in ["t_nl_obelisk_0", "t_nl_obelisk_1", "t_nl_obelisk_2", "t_nl_obelisk_3"] {
        let (m, _) = model(id);
        let (base, _) = extent(&m, 4);
        let (top, _) = extent(&m, m.size[1] - 4);
        assert!(base >= 18, "{id} base wide {base}");
        assert!(top < base, "{id} tapers {base}->{top}");
        assert!(m.get(0, 20, 0).is_none(), "{id} not slab");
    }
    // Variant identity: obelisk_3 red, obelisk_1 dark blue.
    let (m3, _) = model("t_nl_obelisk_3");
    assert!(any_color(&m3, |c| c[0] > 130 && c[1] < 90, 10, 35, 20, 31), "ob3 red front");
    assert!(any_color(&m3, |c| c[0] > 130 && c[1] < 90, 10, 35, 0, 11), "ob3 red back");
    let (m1, _) = model("t_nl_obelisk_1");
    assert!(any_color(&m1, |c| c[2] > c[0] + 10 && c[2] < 110, 10, 35, 20, 31), "ob1 blue front");
}

#[test]
fn b5_bollard_and_buffer() {
    let (m, _) = model("t_bollard");
    assert!(m.size[1] <= 24, "bollard short {:?}", m.size);
    let (ex, ez) = extent(&m, 8);
    assert!(ex <= 10 && ez <= 10, "bollard narrow {ex}x{ez}");
    assert!(m.get(16, 8, 16).is_some());
    let (b, _) = model("t_buffer_stop");
    // Timber beams wide in x, shallow in z at beam height;
    // rails run back at ground.
    let (ex, ez) = extent(&b, 26);
    assert!(ex >= 24 && ez <= 12, "buffer beam {ex}x{ez}");
    assert!(b.get(10, 1, 4).is_some() || b.get(22, 1, 4).is_some(), "rail to back");
    assert!(b.size[1] <= 36, "buffer not tower {:?}", b.size);
}

#[test]
fn b5_pedestals_and_halfway() {
    for id in ["t_pedestal_temple", "t_pedestal_wyrm"] {
        let (m, _) = model(id);
        let (ex, ez) = extent(&m, 8);
        assert!(ex <= 18 && ez <= 18, "{id} pedestal footprint {ex}x{ez}");
        let red = |c: [u8; 4]| c[0] > 90 && c[1] < 60 && c[2] < 60;
        assert!(any_color(&m, red, 14, 30, 20, 31), "{id} red inset front");
        assert!(any_color(&m, red, 14, 30, 0, 11), "{id} red inset back");
    }
    let (h, _) = model("t_column_halfway");
    // Rebar cage: centre open, orange bars around.
    assert!(h.get(16, 24, 16).is_none(), "cage centre open");
    let orange = |c: [u8; 4]| c[0] > 120 && c[1] > 60 && c[1] < 150 && c[2] < 80;
    assert!(any_color(&h, orange, 10, 44, 20, 31), "rebar front");
    assert!(any_color(&h, orange, 10, 44, 0, 11), "rebar back");
}

#[test]
fn b5_signal_lamps_emissive() {
    let (m, surface) = model("t_railroad_crossing_signal");
    assert_eq!(surface, Some(props::TerrainSurface::Emissive));
    let mut codes = 0;
    for x in 0..32 {
        for y in 0..m.size[1] {
            for z in 0..32 {
                if m.emissive_at(x, y, z) != 0 {
                    codes += 1;
                }
            }
        }
    }
    assert!(codes >= 8, "lamp lenses emissive: {codes}");
    // Crossbuck paint does not glow.
    for id in ["t_crossbuck_metal", "t_crossbuck_wood"] {
        let (_, s) = model(id);
        assert_eq!(s, None, "{id} no emissive");
    }
}

#[test]
fn b5_columns_plinth() {
    for id in ["t_column", "t_little_column"] {
        let (m, _) = model(id);
        let (ex, ez) = extent(&m, 1);
        assert!(ex >= 18 && ez >= 18, "{id} square plinth {ex}x{ez}");
        assert!(m.get(16, 20, 16).is_some(), "{id} shaft");
    }
}
