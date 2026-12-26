//! B7 shelters/structures (2026-12-26): shape/readability
//! gate. Assertions fail on the shell-box / full-block
//! models these ids build today: downspout is a thin tall
//! pipe with a shoe, gutter/drop are low roof fittings,
//! rebar cages are open lattice, wells read stone+wood
//! (+bucket), rootcellar is a low hatch, monkey bars /
//! slide are open frames, shelters are lean-tos whose
//! filled variant alone carries straw.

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
fn b7_gutter_family_fittings() {
    // Downspout: tall thin cream pipe at the back
    // (mounting-wall side), shoe kicking out front low.
    let ds = model("t_gutter_downspout");
    assert!(ds.size[1] >= 56, "downspout roof-to-ground tall: {:?}", ds.size);
    let (ex, ez) = extent(&ds, 34);
    assert!(ex <= 12 && ez <= 14, "downspout thin pipe {ex}x{ez}");
    let cream = |c: [u8; 4]| c[0] > 170 && c[1] > 160 && c[2] > 120;
    assert!(any_color(&ds, cream, 20, 50, 0, 14), "cream pipe back");
    assert!(ds.get(16, 3, 20).is_some(), "shoe kicks out front at base");
    assert!(ds.get(2, 34, 16).is_none(), "pipe corner air");
    assert!(ds.get(16, 34, 24).is_none(), "no slab in front of pipe");

    // Gutter: low trough spanning the tile, recessed
    // channel between raised lips. Not a 48-high box.
    let g = model("t_gutter");
    assert!(g.size[1] <= 12, "gutter low trough: {:?}", g.size);
    let (ex, _) = extent(&g, 2);
    assert!(ex >= 28, "gutter spans tile run {ex}");
    assert!(g.get(16, 6, 16).is_none(), "channel recessed");
    assert!(g.get(16, 5, 7).is_some(), "back lip raised");
    assert!(g.get(16, 5, 24).is_some(), "front lip raised");

    // Gutter drop: low drain plate, dark outlet hole
    // recessed in the middle, rim around.
    let d = model("t_gutter_drop");
    assert!(d.size[1] <= 12, "gutter drop low plate: {:?}", d.size);
    let dark = |c: [u8; 4]| c[0] < 60 && c[1] < 60 && c[2] < 60;
    assert!(any_color(&d, dark, 0, 6, 12, 19), "dark outlet hole centre");
    assert!(d.get(16, 8, 16).is_none(), "hole open above");
    assert!(d.get(4, 3, 16).is_some(), "plate rim side");
    // The three fittings must not read as one another.
    assert_ne!(ds.size, g.size);
    assert!(fill(&d) > fill(&g), "drop plate solider than trough");
}

#[test]
fn b7_rebar_cages_open_lattice() {
    let cage = model("t_reb_cage");
    assert!((40..=60).contains(&cage.size[1]), "wall cage height {:?}", cage.size);
    assert!(cage.get(16, 24, 16).is_none(), "cage interior open");
    let ratio = fill(&cage) as f32 / (32.0 * cage.size[1] as f32 * 32.0);
    assert!(ratio < 0.22, "cage is lattice not block: {ratio}");
    // Rods on both faces (identity front and back).
    assert!(extent(&cage, 24).1 >= 16, "front+back rod rows");

    // Roof cages: lattice mat overhead, open underneath
    // on supports; small cage lower than the full one.
    let ov = model("t_ov_reb_cage");
    let sm = model("t_ov_smreb_cage");
    for (name, m) in [("ov", &ov), ("sm", &sm)] {
        assert!(m.get(16, 10, 16).is_none(), "{name} roof cage open underneath");
        assert!(extent(m, m.size[1] - 3).0 >= 26, "{name} lattice mat spans");
        let ratio = fill(m) as f32 / (32.0 * m.size[1] as f32 * 32.0);
        assert!(ratio < 0.25, "{name} lattice not block: {ratio}");
    }
    assert!(sm.size[1] < ov.size[1], "small cage lower {:?} vs {:?}", sm.size, ov.size);
}

#[test]
fn b7_wells_and_rootcellar() {
    let cw = model("t_covered_well");
    assert!(cw.size[1] <= 34, "covered well low: {:?}", cw.size);
    let stone = |c: [u8; 4]| (c[0] as i32 - c[2] as i32).abs() < 28 && c[0] > 60 && c[0] < 175;
    let wood = |c: [u8; 4]| c[0] > 130 && c[1] > 80 && c[2] < 110;
    assert!(any_color(&cw, stone, 0, 12, 20, 31), "stone ring front");
    assert!(any_color(&cw, stone, 0, 12, 0, 11), "stone ring back");
    assert!(any_color(&cw, wood, cw.size[1] - 8, cw.size[1] - 1, 20, 31), "plank lid top");
    assert!(cw.get(1, 6, 1).is_none(), "round well corner air");

    // Wooden well: frame + crossbar + hanging bucket
    // over the stone base — taller than covered, and
    // the bucket is the variant read.
    let ww = model("t_wooden_well");
    assert!(ww.size[1] >= 42, "wooden well frame tall: {:?}", ww.size);
    assert!(ww.size[1] > cw.size[1] + 8, "frame well taller than covered");
    assert!(any_color(&ww, stone, 0, 12, 20, 31), "stone base front");
    let bucket = |c: [u8; 4]| (c[0] as i32 - c[2] as i32).abs() < 30 && c[0] > 110;
    assert!(any_color(&ww, bucket, 16, 34, 14, 26), "grey bucket hanging centre");
    assert!(ww.get(16, ww.size[1] - 3, 16).is_some(), "crossbar overhead centre");

    // Root cellar: low earthen hatch, slatted wood top.
    let rc = model("t_rootcellar");
    assert!(rc.size[1] <= 18, "rootcellar low hatch: {:?}", rc.size);
    assert!(any_color(&rc, wood, rc.size[1] - 6, rc.size[1] - 1, 8, 23), "slatted hatch top");
    let (ex, ez) = extent(&rc, 2);
    assert!(ex >= 24 && ez >= 24, "mound footprint {ex}x{ez}");
    assert!(rc.get(0, 2, 0).is_none(), "mound corner air");
}

#[test]
fn b7_monkey_bars_and_slide_frames() {
    let mb = model("t_monkey_bars");
    assert!(mb.size[1] >= 38, "monkey bars tall frame: {:?}", mb.size);
    assert!(mb.get(16, 20, 16).is_none(), "open under the bars");
    let ratio = fill(&mb) as f32 / (32.0 * mb.size[1] as f32 * 32.0);
    assert!(ratio < 0.16, "frame not block: {ratio}");
    // Overhead rungs span the tile; legs at corners.
    assert!(extent(&mb, mb.size[1] - 3).0 >= 24, "rungs span");
    assert!(mb.get(4, 10, 4).is_some() && mb.get(27, 10, 27).is_some(), "corner legs");

    // Slide: high platform/ladder at back, chute
    // running out low at front.
    let sl = model("t_slide");
    assert!(sl.get(16, 28, 7).is_some(), "slide high at back");
    assert!(sl.get(16, 28, 26).is_none(), "slide low at front (air high)");
    assert!(sl.get(16, 5, 26).is_some(), "chute runout front low");
    let ratio = fill(&sl) as f32 / (32.0 * sl.size[1] as f32 * 32.0);
    assert!(ratio < 0.30, "slide frame not block: {ratio}");
}

#[test]
fn b7_shelters_lean_to() {
    let green = |c: [u8; 4]| c[1] > c[0] + 18 && c[1] > c[2] && c[1] > 60;
    let straw = |c: [u8; 4]| c[0] > 190 && c[1] > 160 && c[2] < 140;
    let sh = model("t_improvised_shelter");
    assert!((34..=52).contains(&sh.size[1]), "shelter height {:?}", sh.size);
    assert!(any_color(&sh, green, sh.size[1] - 12, sh.size[1] - 1, 0, 31), "foliage roof");
    assert!(!any_color(&sh, straw, 0, 12, 16, 31), "unfilled: no straw pile");
    // Open front: air in the mouth, dark back inside.
    assert!(sh.get(16, 16, 27).is_none(), "shelter mouth open front");

    let filled = model("t_improvised_shelter_filled");
    assert!(any_color(&filled, straw, 0, 14, 14, 31), "filled: straw pile front");
    assert!(any_color(&filled, green, filled.size[1] - 12, filled.size[1] - 1, 0, 31), "filled foliage roof");

    let tarp = model("t_tarptent");
    let blue = |c: [u8; 4]| c[2] > c[0] + 40 && c[2] > 90;
    assert!(any_color(&tarp, blue, tarp.size[1] - 16, tarp.size[1] - 1, 0, 31), "blue tarp roof");
    assert!(any_color(&tarp, blue, 8, 24, 0, 12), "tarp back wall");
    assert!(tarp.get(16, 14, 28).is_none(), "tarp mouth open front");
    assert!(!any_color(&tarp, green, tarp.size[1] - 8, tarp.size[1] - 1, 0, 31), "tarp not foliage");
}
