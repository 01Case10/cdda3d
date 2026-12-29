//! W1 wall-line prototype (2026-12-28, Joey All A D1-D10 +
//! mockup set v3): shape/readability gate. Assertions fail on
//! the shell boxes (walls, fill 0.234, 32x96x32) and sprite
//! extrusions (doors h84 / windows h64 full-depth slabs).
//! Locked parameters: panel 20/32 centred (z 6..=25), wall
//! height 64 above the floor slab (2 blocks; the mockup's
//! 3-block wall includes the slab block), window sill/head
//! at the sprite proportions of wall height (0.47/3 and
//! 2.34/3 of 64 = y10 / y50), glass width 0.88 tile,
//! open door leaf 90 deg into the room (+z, front/interior
//! face), pale jambs, knob at the free (east / swung-south)
//! edge, hinge west (sprite knob cols 26-28).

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

const WALL_IDS: [&str; 13] = [
    "t_wall", "t_wall_w", "t_wall_r", "t_wall_b", "t_wall_y", "t_wall_p",
    "t_wall_P", "t_wall_g", "t_wall_gray", "t_wall_black", "t_wall_brown",
    "t_wall_cyan", "t_wall_orange",
];
const OPENING_IDS: [&str; 8] = [
    "t_window_domestic", "t_window_no_curtains", "t_window_open",
    "t_window_boarded", "t_door_c", "t_door_o", "t_door_locked",
    "t_door_frame",
];

fn any_in(m: &props::PropModel, x0: u32, x1: u32, y0: u32, y1: u32, z0: u32, z1: u32) -> bool {
    (x0..=x1.min(m.size[0] - 1)).any(|x| {
        (y0..=y1.min(m.size[1] - 1))
            .any(|y| (z0..=z1.min(m.size[2] - 1)).any(|z| m.get(x, y, z).is_some()))
    })
}

fn count_in(m: &props::PropModel, x0: u32, x1: u32, y0: u32, y1: u32, z0: u32, z1: u32) -> usize {
    let mut n = 0;
    for x in x0..=x1.min(m.size[0] - 1) {
        for y in y0..=y1.min(m.size[1] - 1) {
            for z in z0..=z1.min(m.size[2] - 1) {
                if m.get(x, y, z).is_some() {
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn w1_kinds_and_panel_convention() {
    for id in WALL_IDS {
        let (m, kind) = model(id);
        assert_eq!(kind, props::TerrainModelKind::Fence, "{id}: mask-composed kind");
        assert_eq!(m.size, [32, 64, 32], "{id}: 64 above slab, not shell h96");
        // West half reaching the perpendicular band's far face
        // (x 0..=25) so corner/T unions fill the corner square
        // without protruding; never the full tile.
        assert!(any_in(&m, 24, 25, 30, 40, 10, 20), "{id}: half reaches x25");
        assert!(!any_in(&m, 26, 31, 0, 63, 0, 31), "{id}: half stops at x25");
        // Panel 20/32 centred: z 6..=25, reveals both sides.
        assert!(!any_in(&m, 0, 25, 0, 63, 0, 5), "{id}: north reveal empty");
        assert!(!any_in(&m, 0, 25, 0, 63, 26, 31), "{id}: south reveal empty");
        assert!(any_in(&m, 0, 25, 30, 40, 6, 6), "{id}: north face present");
        assert!(any_in(&m, 0, 25, 30, 40, 25, 25), "{id}: south face present");
        // Solid cross-section (no hollow shell): centre filled.
        assert!(m.get(12, 32, 15).is_some(), "{id}: solid core");
    }
    for id in OPENING_IDS {
        let (m, kind) = model(id);
        assert_eq!(kind, props::TerrainModelKind::Standing, "{id}: full-tile kind");
        assert_eq!(m.size, [32, 64, 32], "{id}: storey height above slab");
    }
}

#[test]
fn w1_wall_colour_identity() {
    // Coloured walls keep their hue identity (desaturated at
    // sprite entry); plain wall is pale plaster.
    let (red, _) = model("t_wall_r");
    let c = red.get(12, 32, 25).expect("red face").0;
    assert!(c[0] > c[2] + 20, "t_wall_r face reads red/pink: {c:?}");
    let (blue, _) = model("t_wall_b");
    let c = blue.get(12, 32, 25).expect("blue face").0;
    assert!(c[2] > c[0] + 10, "t_wall_b face reads blue: {c:?}");
    let (plain, _) = model("t_wall");
    let c = plain.get(12, 32, 25).expect("plain face").0;
    assert!(c[0] > 180 && c[1] > 170, "t_wall pale plaster: {c:?}");
    let (black, _) = model("t_wall_black");
    let c = black.get(12, 32, 25).expect("black face").0;
    assert!(c[0] < 110, "t_wall_black dark: {c:?}");
}

#[test]
fn w1_door_states_read() {
    // Closed: leaf fills the opening in the panel plane,
    // knob proud at the east (free) edge, hinge west.
    let (closed, _) = model("t_door_c");
    assert!(count_in(&closed, 6, 25, 4, 52, 18, 24) > 3000, "closed leaf fills opening");
    assert!(any_in(&closed, 24, 28, 26, 32, 24, 26), "knob at east free edge, proud");
    assert!(!any_in(&closed, 8, 20, 4, 52, 26, 31), "closed leaf not swung into room");
    // Header + pale jambs: jamb columns pale, never door-brown.
    let jamb = closed.get(2, 30, 15).expect("west jamb").0;
    assert!(jamb[0] > 190 && jamb[1] > 180, "pale jamb: {jamb:?}");
    assert!(any_in(&closed, 0, 31, 58, 63, 6, 25), "header over leaf");

    // Locked: same leaf + readable lock hardware at the knob.
    let (locked, _) = model("t_door_locked");
    assert!(count_in(&locked, 6, 25, 4, 52, 18, 24) > 3000, "locked leaf fills opening");
    let lock_voxels = (22..=29u32)
        .flat_map(|x| (20..=34u32).flat_map(move |y| (23..=27u32).map(move |z| (x, y, z))))
        .filter(|&(x, y, z)| {
            locked.get(x, y, z).map_or(false, |c| {
                // brass / yellow-green padlock tone, not leaf brown
                c.0[1] > 110 && c.0[0] > 110 && c.0[2] < 110
            })
        })
        .count();
    assert!(lock_voxels >= 12, "locked hardware readable: {lock_voxels} voxels");

    // Open: opening EMPTY in the panel plane, leaf swung 90
    // deg into the room at the west hinge, knob at the free
    // (south) end. Never flat on the wall (Joey rejected:
    // reads closed door + frame).
    let (open, _) = model("t_door_o");
    assert!(
        count_in(&open, 11, 25, 4, 52, 6, 25) < 200,
        "open doorway empty in panel plane: {}",
        count_in(&open, 11, 25, 4, 52, 6, 25)
    );
    assert!(count_in(&open, 2, 7, 4, 52, 26, 31) > 300, "leaf fin into room at hinge");
    assert!(any_in(&open, 2, 8, 26, 32, 28, 31), "knob at free south end");
    let jamb = open.get(29, 30, 15).expect("east jamb").0;
    assert!(jamb[0] > 190 && jamb[1] > 180, "open pale jamb: {jamb:?}");

    // Frame: empty opening, pale jambs, header, no leaf/fin.
    let (frame, _) = model("t_door_frame");
    assert!(count_in(&frame, 8, 23, 2, 52, 6, 25) == 0, "frame opening empty");
    // No swung leaf: the fin volume (x 5..=8 proud of the
    // interior face) is empty; architrave trim at the
    // jambs (x 2..=4 / 27..=29, z 26..=27) is frame, not leaf.
    assert!(count_in(&frame, 5, 8, 2, 52, 28, 31) == 0, "frame has no swung leaf");
    let jamb = frame.get(2, 30, 15).expect("frame jamb").0;
    assert!(jamb[0] > 190 && jamb[1] > 180, "frame pale jamb (not brown fill): {jamb:?}");
    assert!(any_in(&frame, 0, 31, 58, 63, 6, 25), "frame header");
}

#[test]
fn w1_window_states_read() {
    for id in ["t_window_domestic", "t_window_no_curtains", "t_window_open", "t_window_boarded"] {
        let (m, _) = model(id);
        // Sill wall below y10, header above y50, panel depth.
        assert!(count_in(&m, 4, 27, 0, 8, 6, 25) > 1000, "{id}: sill wall");
        assert!(count_in(&m, 4, 27, 52, 63, 6, 25) > 1000, "{id}: header wall");
        assert!(!any_in(&m, 0, 31, 0, 63, 0, 1), "{id}: no full-depth extrusion north");
    }
    // Domestic: glass inset toward exterior + curtains on the
    // interior face (+z) at both sides.
    let (dom, _) = model("t_window_domestic");
    assert!(count_in(&dom, 8, 23, 14, 46, 8, 12) > 200, "domestic glass inset");
    assert!(count_in(&dom, 2, 7, 14, 46, 23, 26) > 100, "west curtain interior");
    assert!(count_in(&dom, 24, 29, 14, 46, 23, 26) > 100, "east curtain interior");
    // No curtains: glass, no interior drape columns.
    let (nc, _) = model("t_window_no_curtains");
    assert!(count_in(&nc, 8, 23, 14, 46, 8, 12) > 200, "no-curtains glass");
    assert!(count_in(&nc, 2, 7, 14, 46, 24, 26) < 40, "no west curtain");
    // Open: lower opening clear (see-through), raised sash above.
    let (op, _) = model("t_window_open");
    assert!(count_in(&op, 8, 23, 12, 26, 6, 25) < 60, "open lower sash clear");
    assert!(count_in(&op, 8, 23, 36, 48, 8, 12) > 100, "open raised sash glass");
    // Boarded: planks proud of the EXTERIOR face (-z), gaps
    // between boards, glass behind.
    let (bd, _) = model("t_window_boarded");
    assert!(count_in(&bd, 4, 27, 12, 48, 3, 5) > 300, "boards proud exterior");
    assert!(count_in(&bd, 4, 27, 12, 48, 26, 28) < 40, "boards not on interior face");
}
