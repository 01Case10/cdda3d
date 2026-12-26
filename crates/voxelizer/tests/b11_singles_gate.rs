//! B11 singles (2026-12-26): shape/readability gate.
//! Assertions fail on the pre-B11 models: switches were
//! h21 shell boxes, railroad ramps Ground slabs, broken/
//! half stairs h96 full blocks, skylight/catwalk h48
//! shell boxes. Sprite study:
//! terrain-b11-singles-2026-12-26/sprite-study-b11.png.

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

fn col_h(m: &props::PropModel, x: u32, z: u32) -> u32 {
    (0..m.size[1])
        .rev()
        .find(|&y| m.get(x, y, z).is_some())
        .map_or(0, |y| y + 1)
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
fn b11_switches_are_low_rosettes_with_colour_cores() {
    // Sprite: small dark toothed rosette (~12px) with a
    // coloured core; colour IS the variant identity.
    let cores: [(&str, fn([u8; 4]) -> bool); 4] = [
        ("t_switch_even", |c| c[0] > 110 && (c[0] as i32 - c[2] as i32).abs() < 25),
        ("t_switch_gb", |c| c[1] > 90 && c[2] > 90 && c[0] + 30 < c[1]),
        ("t_switch_rb", |c| c[0] > 80 && c[2] > 80 && c[1] + 20 < c[0]),
        ("t_switch_rg", |c| c[0] > 140 && c[1] > 100 && c[2] + 40 < c[1]),
    ];
    for (id, core) in cores {
        let m = model(id);
        assert!(m.size[1] <= 12, "{id}: low mechanism, h={}", m.size[1]);
        assert!(col_h(&m, 0, 0) == 0 && col_h(&m, 31, 31) == 0, "{id}: not full tile");
        assert!(col_h(&m, 16, 16) >= 6, "{id}: raised core");
        assert!(
            any_color(&m, core, 4, 11, 10, 21),
            "{id}: coloured core identity"
        );
        assert!(
            any_color(&m, |c| c[0] < 75 && c[1] < 75 && c[2] < 75, 0, 5, 6, 25),
            "{id}: dark toothed ring"
        );
    }
}

#[test]
fn b11_railroad_ramps_are_rail_wedges() {
    for id in ["t_railroad_ramp_up_low", "t_railroad_ramp_down_low"] {
        let m = model(id);
        assert!((28..=40).contains(&m.size[1]), "{id}: low wedge h={}", m.size[1]);
        // Profile rises to the north end (z small).
        assert!(col_h(&m, 16, 2) > col_h(&m, 16, 29) + 16, "{id}: slope");
    }
    for id in ["t_railroad_ramp_up_high", "t_railroad_ramp_down_high"] {
        let m = model(id);
        assert!(m.size[1] >= 56, "{id}: high wedge h={}", m.size[1]);
        assert!(col_h(&m, 16, 2) > col_h(&m, 16, 29) + 16, "{id}: slope");
        // Embankment, not a full-width block at height.
        assert!(col_h(&m, 1, 2) < 20, "{id}: tapered sides");
    }
    // Grass embankment cap: north top of up_high,
    // south foot of down_low (sprite green arcs).
    let green = |c: [u8; 4]| c[1] > 90 && c[1] > c[0] + 30;
    let m = model("t_railroad_ramp_up_high");
    assert!(any_color(&m, green, 40, 63, 0, 7), "up_high grass cap north");
    let m = model("t_railroad_ramp_down_low");
    assert!(any_color(&m, green, 0, 12, 24, 31), "down_low grass foot south");
    // Steel rails ride the slope.
    let m = model("t_railroad_ramp_up_low");
    assert!(
        any_color(&m, |c| c[0] > 150 && c[1] > 150 && c[2] > 150, 8, 39, 4, 27),
        "bright rail steel"
    );
}

#[test]
fn b11_broken_and_half_stairs_read_vs_intact() {
    let broken = model("t_wood_stairs_up_broken");
    let half = model("t_wood_stairs_up_half");
    for (id, m) in [("broken", &broken), ("half", &half)] {
        // Slab-top seating: top aligns under the upper
        // slab, not the intact h96 level-base model.
        assert!(m.size[1] <= 64, "{id}: h={}", m.size[1]);
        // Ascent north read on the stringer (half's
        // centre is open frame by design).
        assert!(col_h(m, 5, 3) > col_h(m, 5, 28) + 12, "{id}: ascent north");
    }
    // Broken: pale splintered wood, a missing tread
    // (empty centre column in some tread band).
    assert!(
        any_color(&broken, |c| c[0] > 170 && c[1] > 150, 10, 63, 0, 31),
        "broken pale wood"
    );
    let gap = (0..6).any(|k| col_h(&broken, 16, k * 5 + 2) < 12);
    assert!(gap, "broken: missing tread gap");
    // Half: golden frame, upper steps frame-only
    // (open centre at mid height in the north band).
    assert!(
        any_color(&half, |c| c[0] > 150 && c[1] > 90 && c[2] + 50 < c[0], 10, 63, 0, 31),
        "half golden frame"
    );
    assert!(half.get(16, 30, 2).is_none(), "half: open frame centre");
    assert!(col_h(&half, 5, 2) > 40, "half: stringer reaches up");
}

#[test]
fn b11_skylight_is_open_frame_and_catwalk_is_plate() {
    let sky = model("t_skylight_frame");
    assert!(sky.size[1] <= 8, "skylight low frame h={}", sky.size[1]);
    assert!(col_h(&sky, 16, 16) == 0, "skylight centre open");
    for (x, z) in [(16, 1), (16, 30), (1, 16), (30, 16)] {
        assert!(col_h(&sky, x, z) >= 3, "skylight frame at {x},{z}");
    }
    assert!(
        any_color(&sky, |c| c[0] > 120 && c[1] > 130, 0, 7, 0, 31),
        "skylight pale frame"
    );

    let cat = model("t_nl_catwalk");
    assert!(cat.size[1] <= 8, "catwalk plate h={}", cat.size[1]);
    assert!(col_h(&cat, 16, 16) >= 3, "catwalk plate solid centre");
    assert!(col_h(&cat, 1, 1) >= 3 && col_h(&cat, 30, 30) >= 3, "catwalk full tile");
    assert!(
        any_color(&cat, |c| c[2] >= c[0] && c[0] > 55 && c[1] < c[0], 0, 7, 0, 31),
        "catwalk purple-grey mottle"
    );
    assert!(
        any_color(&cat, |c| c[0] < 55 && c[1] < 55, 2, 7, 0, 31),
        "catwalk dark grating grooves"
    );
}
