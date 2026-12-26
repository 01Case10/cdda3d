//! B4 machines/cabinets (2026-12-25): shape/readability
//! gate. Assertions fail on shell-box/silhouette models:
//! sprite-aspect proportions, identity marks front AND
//! back, depicted lit screens emissive, damaged != intact.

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

fn emissive_count(m: &props::PropModel) -> usize {
    m.emissive.iter().filter(|&&c| c != 0).count()
}

#[test]
fn b4_conveyor_roller_bed() {
    let (m, _) = model("t_conveyor");
    // Low bed, open underneath between legs, full width.
    assert!(m.size[1] <= 28, "conveyor low: {:?}", m.size);
    assert!(m.get(16, 4, 16).is_none(), "open under bed");
    let (ex, _) = extent(&m, 18);
    assert!(ex >= 28, "bed spans tile: {ex}");
    // Olive frame + pale rollers.
    assert!(any_color(&m, |c| c[1] > 90 && c[0] > 90 && c[2] < 90, 12, 24, 0, 8), "olive rail back");
    assert!(any_color(&m, |c| c[0] > 150 && c[1] > 170, 12, 24, 10, 21), "pale rollers");
}

#[test]
fn b4_sai_cabinets_rack_and_damage() {
    let (m, _) = model("t_sai_box");
    let (ex, ez) = extent(&m, 24);
    assert!((14..=22).contains(&ex) && (12..=20).contains(&ez), "sai narrow cabinet {ex}x{ez}");
    assert!(m.size[1] >= 42, "sai tall {:?}", m.size);
    // Coloured rack modules front; vent/seam identity back (dark marks).
    assert!(any_color(&m, |c| c[0] > 140 && c[1] < 90 && c[2] < 90, 8, 40, 20, 31), "red modules front");
    assert!(any_color(&m, |c| c[0] < 80 && c[1] < 80 && c[2] < 80, 8, 40, 0, 11), "back vents");
    let (d, _) = model("t_sai_box_damaged");
    assert_ne!(m.voxels, d.voxels, "damaged differs from intact");
    assert!(any_color(&d, |c| c[0] < 45 && c[1] < 45 && c[2] < 45, 8, 44, 20, 31), "scorch front");
}

#[test]
fn b4_transformers_squat_tanks() {
    let (p, _) = model("t_potential_trans");
    let (c, _) = model("t_current_trans");
    for (id, m) in [("potential", &p), ("current", &c)] {
        let (ex, _) = extent(m, 10);
        assert!(ex >= 26, "{id} wide tank {ex}");
        // Pale lid slab near top, front and back.
        assert!(any_color(m, |c| c[0] > 170 && c[1] > 150 && c[2] > 130, m.size[1] - 6, m.size[1] - 1, 20, 31), "{id} lid front");
        assert!(any_color(m, |c| c[0] > 170 && c[1] > 150 && c[2] > 130, m.size[1] - 6, m.size[1] - 1, 0, 11), "{id} lid back");
        assert!(m.get(0, 10, 0).is_none(), "{id} corners air");
    }
    assert!(c.size[1] > p.size[1], "current taller than potential (sprite bbox)");
}

#[test]
fn b4_gas_pump_red_globe() {
    let (m, _) = model("t_gas_pump");
    let (ex, _) = extent(&m, 18);
    assert!((8..=16).contains(&ex), "pump narrow {ex}");
    let red = |c: [u8; 4]| c[0] > 130 && c[1] < 80 && c[2] < 80;
    assert!(any_color(&m, red, 4, 32, 18, 31), "red body front");
    assert!(any_color(&m, red, 4, 32, 0, 13), "red body back");
    // White globe on top.
    assert!(any_color(&m, |c| c[0] > 200 && c[1] > 200 && c[2] > 200, m.size[1] - 8, m.size[1] - 1, 10, 21), "globe");
    assert!(m.get(16, 18, 16).is_some(), "solid core");
}

#[test]
fn b4_slot_and_ticket_screens_glow() {
    for id in ["t_slot_machine", "t_ticket_vendor", "t_ticket_machine"] {
        let (m, surface) = model(id);
        assert_eq!(surface, Some(props::TerrainSurface::Emissive), "{id} emissive surface");
        assert!(emissive_count(&m) >= 8, "{id} lit screen voxels {}", emissive_count(&m));
        let (ex, _) = extent(&m, 20);
        assert!((12..=22).contains(&ex), "{id} cabinet width {ex}");
        assert!(any_color(&m, |c| c[0] < 80 && c[1] < 80 && c[2] < 80, 6, 40, 0, 11), "{id} back vents/seams");
    }
    // Vendor vs machine distinct palettes (grey TICKET vs blue/white).
    let (v, _) = model("t_ticket_vendor");
    let (t, _) = model("t_ticket_machine");
    assert!(any_color(&t, |c| c[2] > 150 && c[0] < 110, 24, 43, 18, 31), "machine blue panel");
    assert!(!any_color(&v, |c| c[2] > 150 && c[0] < 110, 24, 43, 18, 31), "vendor not blue");
}

#[test]
fn b4_arrester_and_breakers_insulators() {
    let (a, _) = model("t_lgtn_arrest");
    let (ex, _) = extent(&a, 24);
    assert!(ex <= 12, "arrester thin {ex}");
    assert!(a.size[1] >= 42, "arrester tall {:?}", a.size);
    assert!(a.get(0, 24, 0).is_none() && a.get(16, 24, 16).is_some(), "arrester core+air");
    let (l, _) = model("t_oil_circ_brkr_l");
    let (ex, ez) = extent(&l, 16);
    assert!((18..=28).contains(&ex) && (18..=28).contains(&ez), "large breaker tank {ex}x{ez}");
    assert!(l.get(0, 16, 0).is_none(), "tank round corners");
    // Twin horn bushings above tank: solid off-centre near top.
    assert!(l.get(9, l.size[1] - 4, 16).is_some() || l.get(23, l.size[1] - 4, 16).is_some(), "horn bushing");
    let (s, _) = model("t_oil_circ_brkr_s");
    let (ex, _) = extent(&s, 28);
    assert!(ex <= 14, "small breaker column thin {ex}");
    assert!(s.size[1] >= 42, "small breaker tall {:?}", s.size);
}

#[test]
fn b4_pump_and_vat_identity_backs() {
    let (p, _) = model("t_water_pump");
    assert!(any_color(&p, |c| c[1] > 80 && c[0] < 90, 10, 33, 0, 15), "pump green back half");
    let (v, _) = model("t_vat");
    let red = |c: [u8; 4]| c[0] > 130 && c[1] < 70 && c[2] < 70;
    assert!(any_color(&v, red, 4, 40, 20, 31), "vat red front");
    assert!(any_color(&v, red, 4, 40, 0, 11), "vat red identity back");
    assert!(v.get(0, 20, 0).is_none(), "vat round");
}
