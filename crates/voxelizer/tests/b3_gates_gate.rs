//! B3 gates/barriers (2026-12-26): shape/readability gate.
//! Assertions fail on the shell boxes / door-route models:
//! run members are Fence-kind WEST HALVES (x <= 16, panel
//! plane z 15..=16) the engine composes by connection mask;
//! open gates + backboard are Standing full tiles whose
//! STATE reads from geometry (gap / raised leaf / rolled-up
//! header), D8. Heights match the run family each tile sits
//! in (privacy fence h28, palisade h48, wall opening h84).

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

fn model(id: &str) -> (props::PropModel, props::TerrainModelKind) {
    let ts = tileset::load_decomposed(&ultica_dir()).expect("UltiCa loads");
    let entry = ts.entries.get(id).unwrap_or_else(|| panic!("tileset has {id}"));
    let sprite = terrain_fg_image(&ts, entry)
        .or_else(|| composite_entry(&ts, entry))
        .expect("sprite");
    let (m, kind, _) = props::terrain_model_for(id, &sprite, None).expect("terrain model");
    (m, kind)
}

const FENCE_IDS: [&str; 9] = [
    "t_privacy_fencegate_c",
    "t_bars",
    "t_palisade_gate",
    "t_guardrail",
    "t_guardrail_bg_dp",
    "t_guardrail_hw_air",
    "t_junk_palisade",
    "t_retractable_gate_l",
    "t_retractable_gate_c",
];
const STANDING_IDS: [&str; 5] = [
    "t_privacy_fencegate_o",
    "t_palisade_gate_o",
    "t_retractable_gate_o",
    "t_backboard",
    "t_backboard_in",
];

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

fn any_in(
    m: &props::PropModel,
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
    z0: u32,
    z1: u32,
) -> bool {
    (x0..=x1.min(m.size[0] - 1)).any(|x| {
        (y0..=y1.min(m.size[1] - 1))
            .any(|y| (z0..=z1.min(m.size[2] - 1)).any(|z| m.get(x, y, z).is_some()))
    })
}

fn any_color(
    m: &props::PropModel,
    pred: impl Fn([u8; 4]) -> bool,
    z0: u32,
    z1: u32,
) -> bool {
    (0..m.size[0]).any(|x| {
        (0..m.size[1]).any(|y| {
            (z0..=z1.min(m.size[2] - 1)).any(|z| m.get(x, y, z).map_or(false, |c| pred(c.0)))
        })
    })
}

#[test]
fn b3_kinds_and_half_convention() {
    for id in FENCE_IDS {
        let (m, kind) = model(id);
        assert_eq!(kind, props::TerrainModelKind::Fence, "{id}: run member kind");
        // West half only: engine rotates per connection.
        assert!(
            !any_in(&m, 17, 31, 0, 200, 0, 31),
            "{id}: half model must not reach x>16"
        );
        // Panel plane centred (z 13..=18 at most: posts may
        // be proud, never a full-depth shell box).
        assert!(
            !any_in(&m, 0, 16, 0, 200, 0, 11) && !any_in(&m, 0, 16, 0, 200, 20, 31),
            "{id}: panel must stay near centre plane"
        );
    }
    for id in STANDING_IDS {
        let (_, kind) = model(id);
        assert_eq!(kind, props::TerrainModelKind::Standing, "{id}: full-tile kind");
    }
}

#[test]
fn b3_heights_match_run_family() {
    let h = |id: &str| model(id).0.size[1];
    assert_eq!(h("t_privacy_fencegate_c"), 28, "privacy gate = privacy fence h28");
    assert_eq!(h("t_privacy_fencegate_o"), 28);
    assert_eq!(h("t_palisade_gate"), 48, "palisade gate = palisade h48");
    assert!(h("t_palisade_gate_o") >= 56, "raised leaf above posts");
    assert_eq!(h("t_bars"), 84, "bars fill a wall opening");
    assert_eq!(h("t_retractable_gate_c"), 84);
    assert_eq!(h("t_retractable_gate_l"), 84);
    assert_eq!(h("t_retractable_gate_o"), 84, "header at closed height");
    assert_eq!(h("t_junk_palisade"), 48, "halfway scrap family");
    assert!(h("t_guardrail") <= 26, "SHORT guardrail");
    assert!(h("t_backboard") >= 64, "hoop board high");
}

#[test]
fn b3_bars_see_through_with_header() {
    let (m, _) = model("t_bars");
    // Header beam solid across the half at top.
    assert!(any_in(&m, 2, 14, 78, 83, 15, 16), "header");
    // Gaps between vertical bars at mid height: some
    // interior column empty, neighbouring column solid.
    let col = |x: u32| any_in(&m, x, x, 30, 50, 14, 17);
    assert!((2..15).any(|x| !col(x)), "bars must have see-through gaps");
    assert!((2..15).any(|x| col(x)), "bars present");
    // Not a shell: fill far below box fill.
    assert!(fill(&m) < 32 * 84 * 2, "bars fill {} too solid", fill(&m));
}

#[test]
fn b3_guardrail_low_beam_on_posts() {
    let (m, _) = model("t_guardrail");
    // Beam band present, open below it except posts.
    assert!(any_in(&m, 2, 14, 14, 22, 15, 17), "W-beam");
    let below: usize = (2..15)
        .filter(|&x| any_in(&m, x, x, 0, 8, 13, 18))
        .count();
    assert!(below <= 5, "open under rail except posts, got {below} columns");
    assert!(any_in(&m, 14, 16, 0, 8, 14, 17), "centre post to ground");
}

#[test]
fn b3_retractable_states_read() {
    let (closed, _) = model("t_retractable_gate_c");
    let (locked, _) = model("t_retractable_gate_l");
    let (open, _) = model("t_retractable_gate_o");
    // Closed/locked: slat curtain fills centre at mid height.
    assert!(any_in(&closed, 8, 24, 30, 50, 15, 16), "closed curtain");
    assert!(any_in(&locked, 8, 24, 30, 50, 15, 16), "locked curtain");
    // Locked carries the sprite's yellow lock/hazard marks
    // front AND back; closed carries none (D8 identity).
    let yellow = |c: [u8; 4]| c[0] > 150 && c[1] > 130 && c[2] < 110;
    assert!(any_color(&locked, yellow, 17, 19), "locked yellow front");
    assert!(any_color(&locked, yellow, 12, 14), "locked yellow back");
    assert!(!any_color(&closed, yellow, 0, 31), "closed has no yellow");
    // Open: rolled up — centre empty below header, header
    // roll present at top, side guides remain.
    assert!(!any_in(&open, 6, 25, 4, 60, 13, 18), "open gap below header");
    assert!(any_in(&open, 6, 25, 72, 83, 13, 18), "open header roll");
    assert!(any_in(&open, 0, 2, 4, 60, 13, 18), "open guide post");
}

#[test]
fn b3_privacy_open_gap_and_folded_leaf() {
    let (open, _) = model("t_privacy_fencegate_o");
    let (closed, _) = model("t_privacy_fencegate_c");
    // Closed half is solid planks at mid height.
    assert!(any_in(&closed, 4, 12, 8, 20, 15, 16), "closed planks");
    // Open: walk-through gap at centre, posts both edges,
    // leaf folded perpendicular on the hinge side (z reach
    // well past the panel plane at low x).
    assert!(!any_in(&open, 10, 21, 2, 24, 13, 18), "open centre gap");
    assert!(any_in(&open, 0, 3, 2, 24, 13, 18), "hinge post");
    assert!(any_in(&open, 28, 31, 2, 24, 13, 18), "latch post");
    assert!(any_in(&open, 0, 4, 2, 24, 24, 31), "folded leaf reaches +z");
}

#[test]
fn b3_palisade_open_raised_leaf() {
    let (open, _) = model("t_palisade_gate_o");
    let (closed, _) = model("t_palisade_gate");
    // Closed: leaf planks centre, pointed posts at edge.
    assert!(any_in(&closed, 6, 14, 8, 34, 14, 17), "closed leaf");
    assert!(any_in(&closed, 0, 3, 40, 47, 13, 18), "post point");
    // Open: portcullis raised — gap under leaf, leaf high.
    assert!(!any_in(&open, 8, 23, 2, 22, 13, 18), "open gap under leaf");
    assert!(any_in(&open, 8, 23, 44, 58, 13, 18), "raised leaf");
    assert!(any_in(&open, 0, 3, 2, 44, 13, 18), "posts remain");
}

#[test]
fn b3_backboard_is_hoop_not_fence() {
    let (m, _) = model("t_backboard");
    // Pole centre to ground; board wide at top; red border
    // identity front and back; rim proud of board front.
    assert!(any_in(&m, 14, 17, 0, 30, 13, 18), "pole");
    assert!(any_in(&m, 2, 6, 54, 70, 13, 18), "board left wing");
    assert!(any_in(&m, 25, 29, 54, 70, 13, 18), "board right wing");
    let red = |c: [u8; 4]| c[0] > 150 && c[1] < 90 && c[2] < 90;
    assert!(any_color(&m, red, 17, 19), "red border front");
    assert!(any_color(&m, red, 12, 14), "red border back");
    assert!(any_in(&m, 13, 18, 46, 54, 22, 28), "rim ring proud +z");
    // Indoor variant builds the same hoop from same art.
    let (mi, _) = model("t_backboard_in");
    assert_eq!(mi.size, m.size);
    assert!(any_color(&mi, red, 17, 19), "indoor red front");
}

#[test]
fn b3_junk_panel_thin_and_solid() {
    let (m, _) = model("t_junk_palisade");
    // Scrap sheet: solid across half at mid height, thin.
    for x in 3..14 {
        assert!(any_in(&m, x, x, 20, 30, 14, 17), "junk sheet column {x}");
    }
    // Half panel ~1.8k vs shell box ~11.5k (0.234 fill).
    assert!(fill(&m) < 2000, "junk fill {} shell-like", fill(&m));
}
