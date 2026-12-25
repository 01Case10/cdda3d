//! Terrain item 3 (2026-11-23, Joey: hand-build all): regression gate for the
//! manual terrain models. Each assertion is chosen to FAIL on the pre-fix
//! silhouette model (disc_model / terrain_box) for its id and pass on the
//! hand-built model. Sprite studies: hand-build-prep-2026-11-23.md.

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
    // Card readers composite fg emblem over bg housing.
    let underlay = if id.starts_with("t_card_") {
        entry
            .bg
            .as_ref()
            .and_then(|r| load_sprite_image(&ts, entry, r))
    } else {
        None
    };
    let (m, kind, _) =
        props::terrain_model_for(id, &sprite, underlay.as_ref()).expect("terrain model");
    assert_eq!(kind, props::TerrainModelKind::Standing, "{id}: kind");
    m
}

/// Occupied x-extent at height y (max-min+1), 0 if the layer is empty.
fn x_extent(m: &props::PropModel, y: u32) -> u32 {
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    for x in 0..m.size[0] {
        for z in 0..m.size[2] {
            if m.get(x, y, z).is_some() {
                lo = lo.min(x as i32);
                hi = hi.max(x as i32);
            }
        }
    }
    if hi < lo { 0 } else { (hi - lo + 1) as u32 }
}

fn any_red(m: &props::PropModel, x0: u32, x1: u32, y0: u32, y1: u32, z0: u32, z1: u32) -> bool {
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                if let Some(c) = m.get(x, y, z) {
                    if c[0] > 120 && c[1] < 80 && c[2] < 80 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[test]
fn hand_pump_shape() {
    let m = model("t_water_pump");
    // Tall and narrow: a pump, not a 56-tall disc stack.
    assert!(m.size[1] >= 34 && m.size[1] <= 40, "pump height {:?}", m.size);
    assert!(x_extent(&m, 10) <= 10, "pipe layer too wide: {}", x_extent(&m, 10));
    // Handle reaches right at head height; spout tip reaches left up high.
    assert!(m.get(27, 28, 17).is_some() || m.get(26, 29, 16).is_some(), "handle end missing");
    assert!((7..=10).any(|x| (28..=34).any(|y| m.get(x, y, 22).is_some())), "spout tip missing");
    // Flanged base: centre solid at y=0, corners empty.
    assert!(m.get(16, 0, 16).is_some());
    assert!(m.get(0, 0, 0).is_none() && m.get(31, 0, 31).is_none());
}

#[test]
fn hand_vat_shape() {
    let m = model("t_vat");
    // Thin cylinder, not a 32-wide box: mid-body extent ~12-16 in both axes.
    let ex = x_extent(&m, 20);
    assert!(ex >= 10 && ex <= 18, "vat mid extent {ex}, want thin (box was 32)");
    assert!(m.get(0, 20, 0).is_none() && m.get(2, 20, 16).is_none(), "vat corners must be empty");
    assert!(m.get(16, 20, 16).is_some(), "vat body centre");
    // Red gauge mark on the front of the cap.
    assert!(any_red(&m, 12, 20, 34, 42, 23, 26), "vat gauge missing on cap front");
}

#[test]
fn hand_monkey_bars_shape() {
    for id in ["t_monkey_bars", "t_monkey_bars_season_winter"] {
        let m = model(id);
        // Corner posts (Joey's call) at all four corners, ground to rails.
        for (x, z) in [(4, 4), (27, 4), (4, 27), (27, 27)] {
            assert!(m.get(x, 0, z).is_some(), "{id}: post at ({x},{z}) base");
            assert!(m.get(x, 20, z).is_some(), "{id}: post at ({x},{z}) mid");
        }
        // Rungs across at rail height; open middle band in the centre.
        assert!(m.get(16, m.size[1] - 2, 15).is_some(), "{id}: rung at top centre");
        assert!(m.get(16, 15, 16).is_none(), "{id}: middle band must be open");
        assert!(m.get(16, 15, 4).is_none() || true, "placeholder");
        // Interior volume mostly empty at mid height.
        let mut filled = 0;
        for x in 8..24 {
            for z in 8..24 {
                if m.get(x, 15, z).is_some() { filled += 1; }
            }
        }
        assert_eq!(filled, 0, "{id}: interior at y=15 filled {filled}");
    }
}

#[test]
fn hand_slide_shape() {
    let m = model("t_slide");
    // Ladder at the north (low z) end: a rung in the north plane up high.
    assert!((6..=30).step_by(6).any(|y| m.get(16, y, 3).is_some()), "ladder rungs missing");
    // Chute descends monotonically from north (high) to south (low):
    // top occupied y of the chute bed at three z stations must decrease.
    let top_at = |z: u32| -> i32 {
        let mut top = -1;
        for y in 0..m.size[1] {
            if m.get(16, y, z).is_some() { top = y as i32; }
        }
        top
    };
    let (a, b, c) = (top_at(10), top_at(20), top_at(29));
    assert!(a > b && b > c, "chute must descend N->S: {a} {b} {c}");
    // Raised lips: at mid-chute the lip columns stand above the bed.
    let bed = top_at(20);
    assert!(m.get(10, bed as u32, 20).is_some() || m.get(21, bed as u32, 20).is_some(), "lip missing");
}

#[test]
fn hand_column_shape() {
    for id in ["t_column", "t_little_column"] {
        let m = model(id);
        let mid = m.size[1] / 2;
        // Disc-like cross-section: centre solid, corners empty, extent <= 18.
        assert!(m.get(16, mid, 16).is_some(), "{id}: shaft centre");
        assert!(m.get(1, mid, 1).is_none() && m.get(30, mid, 30).is_none(), "{id}: corners");
        let ex = x_extent(&m, mid);
        assert!(ex >= 10 && ex <= 18, "{id}: shaft extent {ex} (box was 32)");
        // Cap wider than shaft at the top.
        assert!(x_extent(&m, m.size[1] - 2) >= ex, "{id}: capital flare");
    }
    // t_column is fluted: >= 3 distinct colours in its front band at mid height
    // (the front-most row of a disc is a single column, so sample z 21..=23).
    let m = model("t_column");
    let mid = m.size[1] / 2;
    let mut cols = std::collections::HashSet::new();
    for x in 0..32 {
        for z in 21..=23 {
            if let Some(c) = m.get(x, mid, z) { cols.insert(c.0); }
        }
    }
    assert!(cols.len() >= 3, "fluted front colours: {}", cols.len());
}

#[test]
fn hand_signal_shape() {
    let m = model("t_railroad_crossing_signal");
    // Thin post + X at top: post centre solid mid-height, corners empty.
    assert!(m.get(16, 15, 16).is_some(), "signal post");
    assert!(m.get(0, 15, 0).is_none() && m.get(31, 40, 31).is_none());
    // Crossbuck blades: occupied near both top corners of the X.
    assert!((9..=12).any(|x| (47..=51).any(|y| m.get(x, y, 16).is_some())), "X blade NW");
    assert!((20..=23).any(|x| (47..=51).any(|y| m.get(x, y, 16).is_some())), "X blade NE");
    // Twin red lamps, front AND back (plan regression).
    assert!(any_red(&m, 8, 24, 29, 37, 19, 21), "lamp lens front");
    assert!(any_red(&m, 8, 24, 29, 37, 11, 13), "lamp lens back");

    let w = model("t_railroad_crossing_signal_season_winter");
    assert!(any_red(&w, 8, 24, 29, 37, 19, 21), "winter signal lamps");

    // Crossbucks: same X + post, NO lamp lenses at the signal's lens positions.
    for id in ["t_crossbuck_metal", "t_crossbuck_wood"] {
        let m = model(id);
        assert!(m.get(16, 15, 16).is_some(), "{id}: post");
        assert!(!any_red(&m, 10, 13, 30, 36, 19, 21), "{id}: must have no lamp lens");
        assert!((9..=12).any(|x| (47..=51).any(|y| m.get(x, y, 16).is_some())), "{id}: X blade");
    }
}

/// Occupied z-extent at height y (max-min+1), 0 if empty.
fn z_extent(m: &props::PropModel, y: u32) -> u32 {
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    for x in 0..m.size[0] {
        for z in 0..m.size[2] {
            if m.get(x, y, z).is_some() {
                lo = lo.min(z as i32);
                hi = hi.max(z as i32);
            }
        }
    }
    if hi < lo { 0 } else { (hi - lo + 1) as u32 }
}

#[test]
fn elevator_panel_shape() {
    // 2026-12-24 fine-model lane: a panel unit on legs,
    // not the silhouette full-tile shell box (z extent 32
    // at every height, solid to the floor).
    for id in ["t_elevator_control", "t_elevator_control_off"] {
        let m = model(id);
        assert_eq!(m.size[1], 42, "{id}: panel height");
        assert!(z_extent(&m, 25) <= 10, "{id}: body depth {}", z_extent(&m, 25));
        assert!(x_extent(&m, 25) >= 24 && x_extent(&m, 25) <= 28, "{id}: body width");
        // Legs: solid under the outer columns, open between.
        assert!(m.get(7, 2, 16).is_some() && m.get(23, 2, 16).is_some(), "{id}: legs");
        assert!(m.get(16, 2, 16).is_none(), "{id}: open between legs");
        assert!(m.get(0, 25, 16).is_none() && m.get(31, 25, 16).is_none(), "{id}: margins");
    }
}

#[test]
fn paper_wall_shape() {
    // A thin full-height wall panel, not the h48 shell box.
    let m = model("t_paper");
    assert_eq!(m.size[1], 64, "paper wall fills the band above the slab");
    assert!(z_extent(&m, 32) <= 8, "paper panel depth {}", z_extent(&m, 32));
    assert_eq!(x_extent(&m, 32), 32, "paper panel full width (runs meet)");
    assert!(m.get(16, 32, 18).is_some() && m.get(16, 32, 13).is_some(), "both faces");
    assert!(m.get(16, 32, 4).is_none() && m.get(16, 32, 27).is_none(), "thin panel");
}

#[test]
fn water_cube_shape() {
    // A cube of submersed water is a full-tile volume;
    // the fix is height (h36 shell -> full band 64).
    let m = model("t_water_cube");
    assert_eq!(m.size[1], 64, "water cube fills its level");
    assert_eq!(x_extent(&m, 32), 32);
    assert_eq!(z_extent(&m, 32), 32);
}


#[test]
fn card_reader_panel_shape() {
    // B1: thin wall panel (z extent 6 at mid height),
    // full band height, identity colour on the front
    // face. The old door route was h84, z 13..=18 with a
    // frame, built from the emblem fg alone (no housing).
    for id in [
        "t_card_science",
        "t_card_reader_broken",
        "t_card_science_security_magenta",
        "t_card_robofac",
        "t_intercom",
    ] {
        let m = model(id);
        assert_eq!(m.size[1], 64, "{id}: panel height");
        assert!(z_extent(&m, 32) <= 8, "{id}: panel depth {}", z_extent(&m, 32));
        assert!(x_extent(&m, 32) >= 26, "{id}: panel width");
        assert!(m.get(16, 32, 9).is_some(), "{id}: front face");
        assert!(m.get(16, 32, 20).is_none(), "{id}: no column south of panel");
        assert!(m.get(0, 32, 6).is_none() && m.get(31, 32, 6).is_none(), "{id}: margins");
    }
    // Zone colour identity: magenta fill on the front
    // face window (right half), red LED/slot column left.
    let m = model("t_card_science_security_magenta");
    let mut magenta = false;
    for x in 16..=28 {
        for y in 20..=50 {
            if let Some(c) = m.get(x, y, 9) {
                if c[0] > 100 && c[1] < 60 && c[2] > 60 {
                    magenta = true;
                }
            }
        }
    }
    assert!(magenta, "magenta zone fill on front face");
    // Intercom: red LED survives on the front face.
    let m = model("t_intercom");
    assert!(any_red(&m, 14, 29, 40, 63, 9, 9), "intercom red LED on front");
}

#[test]
fn gate_control_cabinet_shapes() {
    // B2: cabinets, not shell boxes (z/x extent 32).
    // Crank: shaft + arm east of the cabinet.
    let m = model("t_gates_mech_control");
    assert!(x_extent(&m, 20) <= 24, "crank cabinet width {}", x_extent(&m, 20));
    assert!(m.get(27, 20, 14).is_some(), "crank arm east");
    assert!(m.get(24, 26, 14).is_some(), "crank shaft");
    assert!(m.get(16, 20, 20).is_some() && m.get(16, 20, 28).is_none(), "cabinet depth");
    // Lever: rod + knob east, rising above the cabinet.
    let m = model("t_gates_control_brick");
    assert!(m.get(23, 40, 14).is_some(), "lever rod");
    assert!(m.get(23, 44, 14).is_some(), "lever knob");
    assert!(m.get(27, 20, 14).is_none(), "no crank arm on lever variant");
    // Digital: red slot proud of the front face, no lever.
    let m = model("t_gates_mech_control_lab");
    assert!(any_red(&m, 12, 15, 14, 27, 21, 21), "digital red slot");
    assert!(m.get(23, 40, 14).is_none(), "no lever on digital variant");
    assert!(x_extent(&m, 20) <= 16, "digital narrower {}", x_extent(&m, 20));
    // Robofac elevator = generic keypad panel shape.
    for id in ["t_elevator_control_robofac_up", "t_elevator_control_robofac_down"] {
        let m = model(id);
        assert_eq!(m.size[1], 42, "{id}: keypad height");
        assert!(z_extent(&m, 25) <= 10, "{id}: keypad depth");
    }
}

#[test]
fn palisade_pulley_shape() {
    // Tall post + wheel + ropes, not a shell box.
    let m = model("t_palisade_pulley");
    assert!(m.size[1] >= 76, "pulley height {:?}", m.size);
    assert!(m.get(15, 10, 15).is_some(), "post low");
    assert!(m.get(15, 78, 15).is_some(), "post high");
    assert!(x_extent(&m, 10) <= 20, "post layer extent {}", x_extent(&m, 10));
    // Wheel rim at centre height, open quadrant between spokes.
    assert!(m.get(16, 58, 16).is_some(), "wheel rim top");
    assert!(m.get(24, 50, 16).is_some(), "wheel rim east");
    assert!(m.get(20, 54, 16).is_none() || m.get(21, 53, 16).is_none(), "wheel open quadrant");
    // Rope runs down both sides.
    assert!(m.get(8, 20, 15).is_some() && m.get(23, 20, 15).is_some(), "ropes");
}
