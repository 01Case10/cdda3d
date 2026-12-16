//! S4 gate, T2 — open the UI (plan §3.3 + test table T2).
//!
//! Stage 1 (failing-first): these tests use only the pre-S4
//! public surface (`World::apply_input`, `World::player_pos`,
//! proto types) and assert the S4 contract — they were written
//! before the UI existed and run against the S3 code, where
//! they fail (recorded in the S4 slice record): pre-S4, `i` is
//! an unbound key that consumes a no-op turn (a Delta comes
//! back, no UiFrame), and a movement key afterwards moves the
//! player, because there is no UiInput mode to consume it.
//!
//! Stage 2 (added with the implementation): the cell-grid text
//! honesty checks, the ui-share reader run against sim-written
//! frames, terrain-rect masking across Resize, mouse routing,
//! and the torn-frame reader race — those need the S4 API
//! (`World::ui_grid`, `World::ui_store`, `World::apply_resize`,
//! `World::apply_pick_result`) and live below the stage-1 tests.

use std::path::PathBuf;

use proto::{InputKind, InputT, MessageT, UiFrameT, UiMode};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}

/// The engine's Escape key code (ui-share `KEY_ESCAPE`): Esc is
/// not a Unicode scalar, it arrives as a Key input with this
/// platform-independent code.
const KEY_ESCAPE: i32 = 0x1001;

/// The engine's Tab key code (ui-share `KEY_TAB`).
const KEY_TAB: i32 = 0x1003;

fn esc_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_ESCAPE;
    input.pressed = true;
    input
}

fn tab_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_TAB;
    input.pressed = true;
    input
}

fn build(scene_name: &str) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    (world, reg)
}

fn ui_frames(msgs: &[MessageT]) -> Vec<&UiFrameT> {
    msgs.iter()
        .filter_map(|m| match m {
            MessageT::UiFrame(f) => Some(&**f),
            _ => None,
        })
        .collect()
}

fn has_delta(msgs: &[MessageT]) -> bool {
    msgs.iter().any(|m| matches!(m, MessageT::Delta(_)))
}

#[test]
fn t2_i_opens_inventory_uiframe() {
    let (mut world, reg) = build("street_block");
    let msgs = world.apply_input(&reg, &key_input('i'));
    let frames = ui_frames(&msgs);
    assert_eq!(
        frames.len(),
        1,
        "'i' must produce exactly one UiFrame, got {msgs:?}"
    );
    assert_eq!(
        frames[0].mode,
        UiMode::UiInput,
        "inventory frame must flip the mode to UiInput"
    );
    assert!(
        !has_delta(&msgs),
        "opening the UI is not a world turn: no Delta may be emitted"
    );
}

#[test]
fn t2_movement_key_in_uiinput_moves_cursor_not_player() {
    let (mut world, reg) = build("street_block");
    let start = world.player_pos().expect("street_block has a player");
    world.apply_input(&reg, &key_input('i'));
    // 'l' is east in MapInput. In UiInput it must be consumed by
    // the UI: a new UiFrame (cursor/frame change), no Delta, and
    // the player does not move.
    let msgs = world.apply_input(&reg, &key_input('l'));
    assert_eq!(
        world.player_pos(),
        Some(start),
        "player must not move while in UiInput"
    );
    assert!(
        !has_delta(&msgs),
        "a UI-consumed key must not emit a Delta: {msgs:?}"
    );
    assert_eq!(
        ui_frames(&msgs).len(),
        1,
        "a cursor move publishes exactly one UiFrame: {msgs:?}"
    );
}

fn mouse_input(x: i32, y: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::MouseButton;
    input.mouse_x = x;
    input.mouse_y = y;
    input.pressed = true;
    input
}

/// A RIGHT-button press (button 2, the engine's convention
/// — `ui_share::input::mouse_button_to_input`).
fn right_click_input(x: i32, y: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::MouseButton;
    input.mouse_x = x;
    input.mouse_y = y;
    input.button = 2;
    input.pressed = true;
    input
}

#[test]
fn t2_esc_returns_to_mapinput() {
    let (mut world, reg) = build("street_block");
    world.apply_input(&reg, &key_input('i'));
    let msgs = world.apply_input(&reg, &esc_input());
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "Esc must publish one UiFrame: {msgs:?}");
    assert_eq!(
        frames[0].mode,
        UiMode::MapInput,
        "Esc must flip the mode back to MapInput"
    );
    // And the world is live again: a movement key is a turn.
    let msgs = world.apply_input(&reg, &key_input('l'));
    assert!(has_delta(&msgs), "after Esc, movement is a world turn again");
}

// ---------------------------------------------------------------------
// Stage 2 (written with the S4 implementation): text honesty,
// the ui-share reader run against sim-written frames, terrain-
// rect masking across Resize, mouse routing + pick recording,
// and the torn-frame reader race.
// ---------------------------------------------------------------------

use proto::{PickResultT, Vec3iT};
use sim::ui::{Ui, UiState, UiView};
use ui_share::frame::validate_frame;
use ui_share::synthetic::synthetic_terrain_rect;
use ui_share::store::UiShmStore;

#[test]
fn t2_crafting_and_lookaround_roundtrip() {
    let (mut world, reg) = build("street_block");
    let start = world.player_pos().expect("player");

    // '&' opens Crafting (UiInput), Esc returns to Gameplay.
    let msgs = world.apply_input(&reg, &key_input('&'));
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "one UiFrame for '&': {msgs:?}");
    assert_eq!(frames[0].mode, UiMode::UiInput);
    assert_eq!(world.ui_state(), UiState::Crafting);
    assert!(!has_delta(&msgs));
    let msgs = world.apply_input(&reg, &esc_input());
    assert_eq!(ui_frames(&msgs)[0].mode, UiMode::MapInput);
    assert_eq!(world.ui_state(), UiState::Gameplay);

    // ';' opens LookAround with the cursor on the player; 'l'
    // moves the LOOK cursor east — the player does not move and
    // no turn is consumed.
    let msgs = world.apply_input(&reg, &key_input(';'));
    assert_eq!(ui_frames(&msgs)[0].mode, UiMode::UiInput);
    assert_eq!(world.ui_state(), UiState::LookAround);
    assert_eq!(world.ui.look_cursor(), start);
    let msgs = world.apply_input(&reg, &key_input('l'));
    assert_eq!(ui_frames(&msgs).len(), 1, "look move publishes: {msgs:?}");
    assert!(!has_delta(&msgs));
    assert_eq!(world.ui.look_cursor(), [start[0] + 1, start[1], start[2]]);
    assert_eq!(world.player_pos(), Some(start), "player must not move");

    // 'q' backs out too (§3.3).
    let msgs = world.apply_input(&reg, &key_input('q'));
    assert_eq!(ui_frames(&msgs)[0].mode, UiMode::MapInput);
    assert_eq!(world.ui_state(), UiState::Gameplay);
}

#[test]
fn t2_lookaround_panel_geometry() {
    // Geometry gate for the 2026-11-25 fix: CDDA 0.I-1's
    // game::look_around draws ONLY a sidebar-sized info panel
    // (w_info, panel_width wide at the right edge) over the
    // still-visible map. The sim's LookAround grid must match:
    // everything left of the gameplay sidebar column stays
    // transparent/clear, and all look text lives inside the
    // panel. (Pre-fix, render_look used the full-frame
    // panel_frame: clear(COL_BG) + a full-screen border, so
    // every one of these assertions fails.)
    use sim::ui::COL_CLEAR;
    let (mut world, reg) = build("street_block");
    world.apply_input(&reg, &key_input(';'));
    assert_eq!(world.ui_state(), UiState::LookAround);
    let layout = world.ui.layout();
    let sb = layout.sidebar_col;
    assert!(sb > 0 && sb < layout.cols, "sidebar col {sb} inside the grid");
    let grid = world.ui_grid();

    // Left of the panel: no text, no border, bg fully clear —
    // the engine composites the 3D terrain there.
    for y in 0..grid.rows {
        for x in 0..sb {
            let c = grid.cells[y * grid.cols + x];
            assert_eq!(
                c.ch, ' ',
                "cell ({x},{y}) left of the look panel must be empty, got {:?}",
                c.ch
            );
            assert_eq!(
                c.bg, COL_CLEAR,
                "cell ({x},{y}) left of the look panel must be transparent"
            );
        }
    }

    let rows = grid.row_strings();
    // Char column (not byte offset — the border glyphs are
    // multibyte) at which `needle` starts in `row`.
    let char_col = |row: &str, needle: &str| -> Option<usize> {
        row.find(needle).map(|b| row[..b].chars().count())
    };
    // The panel's top border row spells CDDA's centered title,
    // inside the panel bounds.
    let title = "< Look around >";
    let title_col = char_col(&rows[0], title).unwrap_or_else(|| {
        panic!("top row must spell {title:?}:\n{}", rows.join("\n"))
    });
    assert!(
        title_col >= sb,
        "title starts at col {title_col}, panel starts at {sb}"
    );
    let panel_mid = sb + (layout.cols - sb) / 2;
    let title_mid = title_col + title.len() / 2;
    assert!(
        title_mid.abs_diff(panel_mid) <= 1,
        "title must be centered on the panel: title mid {title_mid}, panel mid {panel_mid}"
    );

    // Tile-info lines (the panel's actual content in CDDA,
    // print_all_tile_info from row 1) appear inside the
    // panel only — row_strings are already proven text-free
    // left of sb above; here the content must exist at all.
    // Lane P5 re-derivation: the content is CDDA's line
    // shape now (bare names + labelled values), not the
    // pre-P5 "Terrain: X" format — the pin moves to the
    // concealment line every visible tile prints.
    assert!(
        rows.iter().any(|r| {
            char_col(r, "Concealment:").is_some_and(|c| c >= sb)
        }),
        "look panel must spell the tile info inside the panel:\n{}",
        rows.join("\n")
    );
    // CDDA has no "Cursor: (x, y, z)" heading (the cursor is
    // drawn on the map) and no invented full-width footer.
    assert!(
        !rows.iter().any(|r| r.contains("Cursor:")),
        "no invented Cursor heading line:\n{}",
        rows.join("\n")
    );
    assert!(
        !rows.iter().any(|r| r.contains("Movement keys move the cursor")),
        "no invented full-width footer line:\n{}",
        rows.join("\n")
    );
}

#[test]
fn t2_inventory_grid_spells_carried_items() {
    let (mut world, reg) = build("street_block");
    // The gameplay grid (initial publish) spells the sidebar.
    // Lane P2 re-derivation: CDDA's sidebar has no title line
    // (parity map S-title), so the old "Cataclysm: Sim"
    // assertion is replaced by the body-part grid the sidebar
    // now opens with.
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("TORSO")),
        "gameplay grid must spell the body-part sidebar:\n{}",
        rows.join("\n")
    );
    world.apply_input(&reg, &key_input('i'));
    // Text honesty at the cell-grid level: the rendered grid's
    // characters spell the scene's carried list — "rock × 3"
    // and "stick" (street_block [[carried]], plan §3.3).
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("rock") && r.contains("× 3")),
        "inventory grid must spell 'rock × 3':\n{}",
        rows.join("\n")
    );
    assert!(
        rows.iter().any(|r| r.contains("stick")),
        "inventory grid must spell 'stick':\n{}",
        rows.join("\n")
    );
}

#[test]
fn t2_dirty_rect_and_seq_progression() {
    let (mut world, reg) = build("street_block");
    let seq0 = world.ui_store().read_header().unwrap().seq;
    let msgs = world.apply_input(&reg, &key_input('i'));
    let open = ui_frames(&msgs)[0];
    assert_eq!(open.seq, seq0 + 1, "open publishes exactly one frame");
    // A cursor move republishes with a PARTIAL dirty rect (the
    // changed list rows), not a full frame.
    let msgs = world.apply_input(&reg, &key_input('j'));
    let cur = ui_frames(&msgs)[0];
    assert_eq!(cur.seq, open.seq + 1);
    let area = (cur.dirty_w as u64) * (cur.dirty_h as u64);
    let full = (cur.width as u64) * (cur.height as u64);
    assert!(
        area < full,
        "cursor-move dirty rect must be partial: {} of {} px",
        area,
        full
    );
    assert!(cur.dirty_w > 0 && cur.dirty_h > 0);
}

#[test]
fn t2_ui_share_reader_accepts_sim_frames() {
    let (mut world, reg) = build("street_block");
    // The initial frame (published at world build) reads back
    // through the real reader: seq + checksum verified inside
    // read_latest.
    let snap = world.ui_store().read_latest().expect("initial frame reads");
    assert_eq!(snap.seq, 1);
    assert_eq!((snap.width, snap.height), (1280, 720));
    assert_eq!(snap.pixels.len(), (snap.stride * snap.height) as usize);

    // Every frame the routing returns validates against the
    // store through ui-share's own validate_frame, and the
    // reader's latest snapshot agrees with the notification.
    for input in [key_input('i'), key_input('j'), esc_input(), key_input('&')] {
        let msgs = world.apply_input(&reg, &input);
        let frames = ui_frames(&msgs);
        assert_eq!(frames.len(), 1, "expected one UiFrame for {input:?}");
        let f = frames[0];
        validate_frame(world.ui_store(), f).expect("sim frame must validate");
        let snap = world.ui_store().read_latest().expect("frame reads back");
        assert_eq!(snap.seq, f.seq);
        assert_eq!(snap.buffer_index, f.buffer_index);
        assert_eq!(snap.dirty.x, f.dirty_x);
        assert_eq!(snap.dirty.w, f.dirty_w);
    }
}

#[test]
fn t2_terrain_rect_rule_and_resize() {
    let (mut world, reg) = build("street_block");
    // Gameplay: the UiFrame's terrain rect is the synthetic
    // layout rule at the default size.
    let f = world.refresh_ui(&reg).expect("gameplay frame");
    let t = synthetic_terrain_rect(1280, 720);
    assert_eq!(
        (f.terrain_rect_x, f.terrain_rect_y, f.terrain_rect_w, f.terrain_rect_h),
        (t.x, t.y, t.w, t.h),
        "terrain rect must follow the layout rule"
    );
    assert_eq!((f.width, f.height), (1280, 720));

    // Inventory carries NO terrain rect — the assertion is
    // the pre-P3 one, but Parity P3 replaces its reason.
    // The old reason ("the window snaps to TERMX x TERMY, a
    // full-screen takeover") is dead: P3 renders the window
    // inset in the grid (rows 10..34, cols 10..130, the P0
    // golden) over the still-drawn sidebar. The rect stays
    // absent because of what the rect MEANS in the protocol:
    // the engine masks it to alpha 0 and routes clicks
    // inside it to the world picker. The window is opaque
    // over the map — carrying the rect would erase the
    // window's overlap with the terrain area in the live
    // composite and send its clicks to picking. The world
    // shows around the window through the frame's own alpha
    // (the grid outside the window is COL_CLEAR and the UI
    // pass alpha-blends), not through a declared rect.
    let msgs = world.apply_input(&reg, &key_input('i'));
    let f = ui_frames(&msgs)[0];
    assert_eq!(f.terrain_rect_w, -1, "Inventory frame: no terrain rect");
    world.apply_input(&reg, &esc_input());

    // CORRECTION (2026-11-25, Joey's screenshot): LookAround is
    // also a UiInput state, but it must NOT follow the blanket
    // "UiInput => no terrain rect" rule this test used to
    // assert. In CDDA 0.I-1, game::look_around (game.cpp) opens
    // w_info as a sidebar-sized window (panel_width wide, at
    // TERMX - panel_width) over the still-drawn map, so the
    // engine must mask the SAME terrain rect as Gameplay or the
    // opaque look panel covers the whole 3D world.
    let msgs = world.apply_input(&reg, &key_input(';'));
    let f = ui_frames(&msgs)[0];
    assert_eq!(world.ui_state(), UiState::LookAround);
    let t = synthetic_terrain_rect(1280, 720);
    assert_eq!(
        (f.terrain_rect_x, f.terrain_rect_y, f.terrain_rect_w, f.terrain_rect_h),
        (t.x, t.y, t.w, t.h),
        "LookAround frame must carry the gameplay terrain rect (CDDA game::look_around)"
    );
    world.apply_input(&reg, &esc_input());

    // Resize: one UiFrame with the new geometry, full-frame
    // dirty, terrain rect recomputed by the same rule.
    let msgs = world.apply_resize(&reg, 800, 600);
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "resize publishes one UiFrame: {msgs:?}");
    let f = frames[0];
    assert_eq!((f.width, f.height), (800, 600));
    assert_eq!(f.stride, 800 * 4, "tight stride at the new size");
    assert_eq!(
        (f.dirty_x, f.dirty_y, f.dirty_w, f.dirty_h),
        (0, 0, 800, 600),
        "resize dirty rect is the full frame"
    );
    let t = synthetic_terrain_rect(800, 600);
    assert_eq!(
        (f.terrain_rect_x, f.terrain_rect_y, f.terrain_rect_w, f.terrain_rect_h),
        (t.x, t.y, t.w, t.h),
        "terrain rect recomputed by the rule after resize"
    );
    validate_frame(world.ui_store(), f).expect("resized frame validates");
    // Same-size resize is a no-op.
    assert!(world.apply_resize(&reg, 800, 600).is_empty());
}

#[test]
fn t2_mouse_routing_and_pick_recording() {
    let (mut world, reg) = build("street_block");
    // MapInput click: not a UI event, not a turn — the engine
    // owns terrain picking and answers with a PickResult
    // message; the sim produces nothing for the click itself.
    let msgs = world.apply_input(&reg, &mouse_input(100, 100));
    assert!(msgs.is_empty(), "MapInput click: no reply: {msgs:?}");
    assert!(world.last_pick().is_none());

    // The engine's PickResult is recorded verbatim and changes
    // nothing (no seq advance, no move).
    let mut pick = PickResultT::default();
    pick.request_id = 7;
    pick.hit = true;
    let mut pick_pos = Vec3iT::default();
    pick_pos.x = 5;
    pick_pos.y = 6;
    pick_pos.z = 0;
    pick.pos = Some(pick_pos);
    let seq_before = world.seq;
    let pos_before = world.player_pos();
    // (Signature gained `reg` + a reply with the menu-mouse
    // work: a pick in LookAround publishes a UiFrame, so it
    // needs the registry to build the frame's view. In
    // Gameplay the reply stays empty — recording only.)
    let reply = world.apply_pick_result(&reg, &pick);
    assert!(reply.is_empty(), "a Gameplay pick publishes nothing: {reply:?}");
    let recorded = world.last_pick().expect("pick recorded");
    assert_eq!(recorded.request_id, 7);
    assert!(recorded.hit);
    let rp = recorded.pos.as_ref().expect("pick pos present");
    assert_eq!((rp.x, rp.y, rp.z), (5, 6, 0));
    assert_eq!(world.seq, seq_before, "a pick is not a turn");
    assert_eq!(world.player_pos(), pos_before);

    // UiInput click on the second inventory row moves the
    // cursor there, publishes one UiFrame, and produces NO
    // pick (the recorded pick is untouched). RE-DERIVED for
    // Parity P3: the inventory is an inset window now, so
    // the old full-frame list geometry (`list_top_row + 1`)
    // lands outside it; the click target is read off the
    // rendered grid instead (the row that spells the second
    // carried stack, "stick" — street_block's carried list
    // is rock + stick, one Spare parts group in that order),
    // the same read-the-grid pattern Lane P6 used for the
    // main-menu click.
    world.apply_input(&reg, &key_input('i'));
    let layout = world.ui.layout();
    let rows = world.ui_grid().row_strings();
    let stick_row = rows
        .iter()
        .position(|r| r.contains("stick"))
        .expect("the rendered inventory spells the stick row");
    // Char column (not byte offset — border glyphs are
    // multi-byte in the row strings).
    let stick_byte = rows[stick_row].find("stick").expect("stick in its row");
    let stick_col = rows[stick_row][..stick_byte].chars().count();
    let x = (stick_col as u32 * layout.cell_w + 2) as i32;
    let y = (stick_row as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert_eq!(ui_frames(&msgs).len(), 1, "UI click publishes: {msgs:?}");
    assert!(!has_delta(&msgs));
    assert_eq!(world.ui.cursor(), 1, "click selects the second row");
    assert_eq!(
        world.last_pick().map(|p| p.request_id),
        Some(7),
        "a UI click must not produce a world pick"
    );
}

fn wheel_input(delta: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Wheel;
    input.wheel_delta = delta;
    input
}

/// Mouse-camera lane: a RIGHT click in a menu backs out
/// (upstream MOUSE_RIGHT = QUIT in most menus) and never
/// selects a row. `apply_click` is button-blind, so before
/// this fix a right-click on a list row SELECTED it (and the
/// menu stayed open).
#[test]
fn t2_right_click_in_a_menu_backs_out_and_selects_nothing() {
    let (mut world, reg) = build("street_block");
    // MapInput right-click: accepted + ignored, no reply.
    let msgs = world.apply_input(&reg, &right_click_input(100, 100));
    assert!(msgs.is_empty(), "MapInput right-click: no reply: {msgs:?}");

    // Open the inventory and find the stick row (the second
    // carried stack — the same read-the-grid pattern as the
    // left-click routing test above).
    world.apply_input(&reg, &key_input('i'));
    assert_eq!(world.ui.cursor(), 0);
    let layout = world.ui.layout();
    let rows = world.ui_grid().row_strings();
    let stick_row = rows
        .iter()
        .position(|r| r.contains("stick"))
        .expect("the rendered inventory spells the stick row");
    let stick_byte = rows[stick_row].find("stick").expect("stick in its row");
    let stick_col = rows[stick_row][..stick_byte].chars().count();
    let x = (stick_col as u32 * layout.cell_w + 2) as i32;
    let y = (stick_row as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &right_click_input(x, y));
    let frames = ui_frames(&msgs);
    assert_eq!(
        frames.len(),
        1,
        "right-click backs out: one UiFrame: {msgs:?}"
    );
    assert_eq!(
        frames[0].mode,
        UiMode::MapInput,
        "right-click backs out of the menu like Esc"
    );
    assert_eq!(world.ui.cursor(), 0, "right-click never selects a row");
    // And the world is live again: a movement key is a turn.
    let msgs = world.apply_input(&reg, &key_input('l'));
    assert!(
        has_delta(&msgs),
        "after right-click, movement is a world turn again"
    );
    // A right-click RELEASE is nothing (balanced button state
    // is the engine's job; the sim only acts on presses).
    let mut release = right_click_input(x, y);
    release.pressed = false;
    assert!(
        world.apply_input(&reg, &release).is_empty(),
        "right-click release: no reply"
    );
}

fn pick_result(request_id: u64, hit: bool, pos: [i32; 3]) -> PickResultT {
    let mut pick = PickResultT::default();
    pick.request_id = request_id;
    pick.hit = hit;
    let mut p = Vec3iT::default();
    p.x = pos[0];
    p.y = pos[1];
    p.z = pos[2];
    pick.pos = Some(p);
    pick
}

/// Menu-mouse (2026-11-30): the wheel scrolls the selection —
/// the sim's established convention is `apply_wheel(.., delta)`
/// -> `move_cursor(delta)`, so +1 moves the selection DOWN one
/// row and -1 moves it UP. (The engine's winit-side sign flip
/// that produces this convention is pinned in the engine's
/// `live_wheel_*` unit tests. Parity P4 added the pointer
/// coordinates to the call — the crafting screen routes the
/// wheel by pane — without changing this convention.)
#[test]
fn t2_wheel_scrolls_the_inventory_selection() {
    let (mut world, reg) = build("street_block");
    // MapInput: the wheel is not a UI event and not a turn.
    let msgs = world.apply_input(&reg, &wheel_input(1));
    assert!(msgs.is_empty(), "MapInput wheel: no reply: {msgs:?}");

    world.apply_input(&reg, &key_input('i'));
    assert_eq!(world.ui.cursor(), 0);
    // +1: selection down, exactly one UiFrame, no Delta.
    let msgs = world.apply_input(&reg, &wheel_input(1));
    assert_eq!(ui_frames(&msgs).len(), 1, "wheel publishes: {msgs:?}");
    assert!(!has_delta(&msgs), "a wheel scroll is not a world turn");
    assert_eq!(world.ui.cursor(), 1, "+1 scrolls the selection down");
    // street_block carries exactly 2 items: +1 again clamps at
    // the last row and publishes nothing.
    let msgs = world.apply_input(&reg, &wheel_input(1));
    assert!(msgs.is_empty(), "clamped wheel publishes nothing: {msgs:?}");
    assert_eq!(world.ui.cursor(), 1);
    // -1: selection back up.
    let msgs = world.apply_input(&reg, &wheel_input(-1));
    assert_eq!(ui_frames(&msgs).len(), 1, "wheel up publishes: {msgs:?}");
    assert_eq!(world.ui.cursor(), 0, "-1 scrolls the selection up");
}

/// Menu-mouse: the click hit-test must use the SAME row the
/// renderer draws. RE-DERIVED for Parity P4 (the pre-P4
/// version asserted the old two-pane geometry, list at
/// `list_top_row + 1` over the hardcoded 8-recipe list): the
/// P4 renderer draws the real corpus under category tabs —
/// list rows start at `CRAFT_LIST_TOP` (tab boxes, subtab
/// row and head-info row above them), and CDDA opens on the
/// wildcard FAVORITE tab (empty), so the test Tabs to the
/// WEAPON category before clicking.
#[test]
fn t2_click_crafting_rows_match_the_renderer() {
    let (mut world, reg) = build("street_block");
    world.apply_input(&reg, &key_input('&'));
    assert_eq!(world.ui_state(), UiState::Crafting);
    world.apply_input(&reg, &tab_input());
    let layout = world.ui.layout();
    // Inside the list's name field (column 4 < CRAFT_DETAIL_COL).
    let x = (4 * layout.cell_w + 2) as i32;
    // Row index 2 is DRAWN at grid row CRAFT_LIST_TOP + 2.
    let y = ((sim::ui::CRAFT_LIST_TOP + 2) as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert_eq!(ui_frames(&msgs).len(), 1, "crafting click publishes: {msgs:?}");
    assert_eq!(world.ui.cursor(), 2, "clicking drawn row 2 selects row 2");
    // The head-info row (CRAFT_LIST_TOP - 1) draws no recipe:
    // clicking it selects nothing and publishes nothing.
    let y = ((sim::ui::CRAFT_LIST_TOP - 1) as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert!(msgs.is_empty(), "head-row click publishes nothing: {msgs:?}");
    assert_eq!(world.ui.cursor(), 2, "head-row click changes no selection");
}

/// Menu-mouse: a click has a RIGHT bound too. Crafting's
/// detail pane (from `CRAFT_DETAIL_COL`) shows the selected
/// recipe — a click there at a list row's height selects
/// nothing. RE-DERIVED for Parity P4 geometry (was: the old
/// right pane at cols*2/3 over the 8-recipe list).
#[test]
fn t2_click_crafting_right_pane_selects_nothing() {
    let (mut world, reg) = build("street_block");
    world.apply_input(&reg, &key_input('&'));
    world.apply_input(&reg, &tab_input());
    let layout = world.ui.layout();
    // Deep in the detail pane, at drawn row 1's height.
    let x = ((sim::ui::CRAFT_DETAIL_COL + 8) as u32 * layout.cell_w) as i32;
    let y = ((sim::ui::CRAFT_LIST_TOP + 1) as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert!(msgs.is_empty(), "right-pane click publishes nothing: {msgs:?}");
    assert_eq!(world.ui.cursor(), 0, "right-pane click changes no selection");
}

/// Menu-mouse (Lane P6 re-derivation): clicking a main-menu
/// TAB selects it — the menu's geometry is CDDA's tab bar
/// (`menu_geom`), not the retired centred entry box. The
/// click target is read off the rendered grid itself, so
/// the test pins behaviour, not the layout arithmetic.
#[test]
fn t2_click_main_menu_tab_selects_it() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("street_block")).expect("scene loads");
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    assert_eq!(world.ui_state(), UiState::MainMenu);
    world.refresh_ui(&reg).expect("menu frame");
    let layout = world.ui.layout();
    let rows = world.ui_grid().row_strings();
    let (ty, tx) = rows
        .iter()
        .enumerate()
        .find_map(|(y, r)| r.find("[World]").map(|x| (y, x)))
        .expect("tab bar renders [World]");
    let x = (tx as u32 * layout.cell_w + 2) as i32;
    let y = (ty as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert_eq!(ui_frames(&msgs).len(), 1, "tab click publishes: {msgs:?}");
    assert_eq!(world.ui.cursor(), 3, "clicking the [World] tab selects tab 3");
}

/// Menu-mouse, LookAround: a PickResult hit (the engine ran
/// the ray against the live world for a terrain click) moves
/// the LOOK cursor to the picked tile and publishes exactly
/// one UiFrame — the click-to-inspect half of `;`. A miss, or
/// a pick outside LookAround, only records.
#[test]
fn t2_pick_result_moves_the_look_cursor() {
    let (mut world, reg) = build("street_block");
    let start = world.player_pos().expect("player");
    world.apply_input(&reg, &key_input(';'));
    assert_eq!(world.ui_state(), UiState::LookAround);
    assert_eq!(world.ui.look_cursor(), start);

    let target = [start[0] + 2, start[1] + 1, start[2]];
    let msgs = world.apply_pick_result(&reg, &pick_result(11, true, target));
    assert_eq!(ui_frames(&msgs).len(), 1, "look pick publishes: {msgs:?}");
    assert!(!has_delta(&msgs), "a look pick is not a world turn");
    assert_eq!(world.ui.look_cursor(), target, "look cursor lands on the pick");
    assert_eq!(world.player_pos(), Some(start), "the player does not move");
    assert_eq!(
        world.last_pick().map(|p| p.request_id),
        Some(11),
        "the pick is still recorded"
    );

    // A miss records but moves nothing and publishes nothing.
    let msgs = world.apply_pick_result(&reg, &pick_result(12, false, target));
    assert!(msgs.is_empty(), "a missed pick publishes nothing: {msgs:?}");
    assert_eq!(world.ui.look_cursor(), target);
    assert_eq!(world.last_pick().map(|p| p.request_id), Some(12));

    // Re-picking the same tile is a no-op (no redundant frame).
    let msgs = world.apply_pick_result(&reg, &pick_result(13, true, target));
    assert!(msgs.is_empty(), "same-tile pick publishes nothing: {msgs:?}");
}

#[test]
fn t2_main_menu_entry_via_ui_start() {
    // The MainMenu entry decision (plan §3.3 amendment): a
    // scene `ui_start` key (or the server's --ui-start flag) —
    // never Esc from gameplay.
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("street_block")).expect("scene loads");
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    assert_eq!(world.ui_state(), UiState::MainMenu);
    let f = world.refresh_ui(&reg).expect("menu frame");
    assert_eq!(f.mode, UiMode::UiInput, "menu is a UiInput state");
    let rows = world.ui_grid().row_strings();
    // Lane P6: the title is CDDA's ASCII art (block glyphs,
    // no literal "CATACLYSM" — the art IS the title); the
    // pins are the tab bar, the version line, and the tip.
    assert!(
        rows.iter().any(|r| r.contains("[MOTD]")),
        "menu grid shows the tab bar:\n{}",
        rows.join("\n")
    );
    assert!(rows.iter().any(|r| r.contains("[New Game]")));
    assert!(rows.iter().any(|r| r.contains("Tip of the day:")));
    // The version line sits under the MOTD pane on the
    // default tab (CDDA's pane likewise covers it); it
    // shows on a pane-less tab — switch to New Game by its
    // hotkey and check it there, with the sub-menu open.
    world.apply_input(&reg, &key_input('n'));
    let rows = world.ui_grid().row_strings();
    assert!(rows.iter().any(|r| r.contains("Version: 0.I-1")));
    assert!(rows.iter().any(|r| r.contains("Custom Character")));
    world.apply_input(&reg, &key_input('m'));
    // Esc in the menu is a no-op (no game behind it yet).
    let msgs = world.apply_input(&reg, &esc_input());
    assert!(msgs.is_empty(), "Esc in MainMenu publishes nothing: {msgs:?}");
    assert_eq!(world.ui_state(), UiState::MainMenu);
}

#[test]
fn t2_torn_frame_race() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    // The real topology: the writer owns a file store; the
    // reader opens the SAME file through a second handle.
    let path = std::env::temp_dir().join(format!("sim-ui-race-{}.shm", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut ui = Ui::new_file(path.clone(), 640, 480).expect("writer store");
    ui.open(UiState::Inventory, Some([0, 0, 0]));
    let reader = UiShmStore::open_file(&path).expect("reader handle");

    const PUBLISHES: u64 = 300;
    let done = Arc::new(AtomicBool::new(false));
    let done_w = done.clone();
    let writer = std::thread::spawn(move || {
        for n in 0..PUBLISHES {
            let view = UiView {
                // M2b: no Equipment view in this fixture.
                equipment: None,
                // M3: no treatment rows in this fixture.
                medical_treatments: Vec::new(),
                repair_offer: None,
                scene_name: "race".to_string(),
                player_pos: Some([0, 0, 0]),
                player_hp: Some(255),
                clock: format!("frame {n}"),
                weather: "clear".to_string(),
                carried: vec![("rock".to_string(), 3), ("stick".to_string(), 1)],
                messages: Vec::new(),
                motd: None,
                credits: None,
                title_art: Vec::new(),
                tip: None,
                look_lines: Vec::new(),
                look_desc: Default::default(),
                ground_items: Vec::new(),
                // Parity P3 rich rows: empty here — the
                // fixture's carried names are plain strings
                // with no def data behind them, and the race
                // being tested is the store's, not the
                // renderer's.
                ground_rows: Vec::new(),
                carried_rows: Vec::new(),
                // Lane M2 view fields: inert values — the
                // fixture's states (Inventory) read only the
                // wield/worn names (empty here), and the verb
                // / action / wait lists only in their own
                // states.
                wielded_name: None,
                worn_names: Vec::new(),
                verb_rows: Vec::new(),
                action_entries: Vec::new(),
                wait_entries: Vec::new(),
                target: None,
                item_categories: Vec::new(),
                // Lane P2 sidebar fields: inert values — this
                // fixture drives the Inventory state, which
                // never reads them.
                place_name: "race".to_string(),
                body_parts: Some([100; 6]),
                stats: Default::default(),
                speed: 100,
                move_balance: 100,
                in_vehicle: false,
                carried_weight_g: 0,
                weight_capacity_g: 45_000,
                lighting: "very dark",
                minimap: Vec::new(),
                craft_have: Default::default(),
                craft_qualities: Default::default(),
                craft_too_dark: false,
                craft_skills: Default::default(),
                // Slice 4 Character data: inert here.
                character: Default::default(),
                // Vehicle editing slice 1: inert here.
                veh_edit: None,
                // Slice 1 ListItems rows: inert here.
                nearby_items: Vec::new(),
                nearby_monsters: Vec::new(),
                repair_rows: Vec::new(),
                repair_tool_name: String::new(),
                repair_skill_line: String::new(),
                // Slice 3 volume/adv/contents: inert here.
                volume_used_ml: 0,
                volume_capacity_ml: 0,
                adv_panes: Default::default(),
                contents: None,
                overmap: None,
                missions: Vec::new(),
                mission_objective: None,
                factions: Vec::new(),
                diary: None,
                bionics: Vec::new(),
                bionic_fuel: Vec::new(),
                mutations: Vec::new(),
                worn_rows: Vec::new(),
                part_rows: Vec::new(),
                // Slice 7 construction/zones: inert here.
                construction: Default::default(),
                zones: Vec::new(),
                zone_footprint: None,
                adjacent_rows: Vec::new(),
                zone_types: Vec::new(),
                // Slice 8 managers: inert here.
                managers: Default::default(),
                // Slice 10 chargen: inert here.
                chargen: Default::default(),
                player_name: String::new(),
                player_profession: String::new(),
                worlds: Vec::new(),
                // Slice 11 chat/dialogue fields: inert.
                chat_entries: Vec::new(),
                chat_select: Vec::new(),
                dialogue: None,
                trade: None,
                npc_menu: None,
                // Slice 12 debug/editmap fields: inert.
                debug_mode: false,
                debug_filters: Vec::new(),
                pick_rows: Vec::new(),
                editmap: None,
            };
            ui.publish(&view).expect("publish");
            if n % 3 == 0 {
                // Alternate content so frames genuinely differ.
                ui.apply_ui_key(b'j' as i32, &view, ([0, 0, 0], [24, 24, 0]));
            }
        }
        done_w.store(true, Ordering::SeqCst);
        ui
    });

    // Reader: every successful read_latest is checksum-verified
    // by the reader itself; seqs must strictly increase; the
    // final published seq must be observed.
    let mut last_seq = 0u64;
    let mut reads = 0u64;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match reader.read_latest() {
            Ok(snap) => {
                reads += 1;
                assert!(
                    snap.seq >= last_seq,
                    "seq must never go backwards across reads: {} after {}",
                    snap.seq,
                    last_seq
                );
                assert_eq!(snap.pixels.len(), (snap.stride * snap.height) as usize);
                last_seq = snap.seq;
                if snap.seq >= PUBLISHES {
                    break;
                }
            }
            Err(_) => {
                // A rejected read is the checksum discipline
                // working (mid-publish), never a torn frame
                // handed to the caller.
            }
        }
        assert!(Instant::now() < deadline, "reader never saw the final seq");
        if done.load(Ordering::SeqCst) && last_seq == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let ui = writer.join().expect("writer thread");
    assert!(reads > 0, "reader must observe frames");
    assert_eq!(last_seq, PUBLISHES, "final read is the last publish");
    // Quiescent store: the final notification validates.
    let snap = ui.store().read_latest().expect("final read");
    let note = ui_share::frame::frame_notification(
        &snap,
        UiMode::UiInput,
        None,
        None,
    );
    validate_frame(ui.store(), &note).expect("final frame validates");
    let _ = std::fs::remove_file(&path);
}

// ---------------------------------------------------------------------
// Lane M1 (missing menus, 2026-11-30): MessageLog (`P`), Examine
// (`e` + direction), Pickup (`g`) / Drop (`d`) / DropAdjacent
// (`D`) selector menus. Written failing-first against the
// pre-M1 code: there `P` is an unbound no-op turn (a Delta, no
// UiFrame), `e` is an unbound no-op turn, and `g`/`d` execute
// instantly with a Delta and no menu at all.
// ---------------------------------------------------------------------

const KEY_ENTER: i32 = 0x1002;
const KEY_UP_CODE: i32 = 0x1012;

fn enter_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_ENTER;
    input.pressed = true;
    input
}

fn key_code_input(code: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = code;
    input.pressed = true;
    input
}

fn delta_of(msgs: &[MessageT]) -> &proto::DeltaT {
    msgs.iter()
        .find_map(|m| match m {
            MessageT::Delta(d) => Some(&**d),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected a Delta in {msgs:?}"))
}

#[test]
fn m1_message_log_opens_scrolls_and_is_not_a_turn() {
    let (mut world, reg) = build("street_block");
    // 60 lines: more than one page at the default size (the
    // page is rows-2 = 43), so scrolling genuinely pages.
    for n in 0..60 {
        world.log(format!("log line {n}"));
    }
    let turn0 = world.game_turn;
    // 'P' (0.I-1 keybindings: "messages" = 'P') opens the log:
    // exactly one UiFrame, UiInput, NO Delta, clock unchanged.
    let msgs = world.apply_input(&reg, &key_input('P'));
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "'P' must publish one UiFrame: {msgs:?}");
    assert_eq!(frames[0].mode, UiMode::UiInput);
    assert!(!has_delta(&msgs), "opening the log is not a turn");
    assert_eq!(world.game_turn, turn0, "opening the log spends no turn");
    assert_eq!(world.ui_state(), UiState::MessageLog);
    // Full-frame takeover (messages.cpp dialog: full height,
    // width between the side panels) — no terrain rect.
    assert_eq!(frames[0].terrain_rect_w, -1, "MessageLog frame: no terrain rect");
    // The grid spells the world's ACTUAL messages, latest page
    // first view: the newest line is visible on open.
    let rows = world.ui_grid().row_strings();
    // Lane P6: CDDA's dialog is untitled — its identity is
    // the filter footer on the bottom border row.
    assert!(
        rows.iter().any(|r| r.contains("to filter")),
        "log grid must show the filter footer:\n{}",
        rows.join("\n")
    );
    assert!(
        rows.iter().any(|r| r.contains("log line 59")),
        "newest message visible on open:\n{}",
        rows.join("\n")
    );
    assert!(
        !rows.iter().any(|r| r.contains("log line 0")),
        "oldest message is scrolled off the first page:\n{}",
        rows.join("\n")
    );
    // Scroll up (arrow code): a new frame showing older lines,
    // still no turn.
    let msgs = world.apply_input(&reg, &key_code_input(KEY_UP_CODE));
    assert_eq!(ui_frames(&msgs).len(), 1, "scroll publishes one UiFrame");
    assert!(!has_delta(&msgs));
    assert_eq!(world.game_turn, turn0);
    // PgUp scrolls a page: the oldest line becomes visible.
    let msgs = world.apply_input(&reg, &key_code_input(0x1016));
    assert_eq!(ui_frames(&msgs).len(), 1);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("log line 0")),
        "after paging up the oldest message is visible:\n{}",
        rows.join("\n")
    );
    // Wheel scrolls too (menu-mouse parity): +1 = toward newer.
    let msgs = world.apply_input(&reg, &wheel_input(1));
    assert_eq!(ui_frames(&msgs).len(), 1, "wheel scroll publishes: {msgs:?}");
    // Esc returns to Gameplay.
    let msgs = world.apply_input(&reg, &esc_input());
    assert_eq!(ui_frames(&msgs)[0].mode, UiMode::MapInput);
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn0, "the whole log visit spent no turn");
}

/// Lane P5 (decision D3=A) re-derivation of the M1 examine
/// test: the M1 panel model (arm prompt → sidebar panel) is
/// retired; examine is CDDA's target-set model now. Case 1:
/// exactly one valid target adjacent (street_block's table,
/// examine_action "workbench") — `e` acts immediately, no
/// prompt, no panel: one MapInput UiFrame carrying the
/// generic outcome line in the message tail, no turn.
#[test]
fn p5_examine_autoselects_sole_adjacent_target() {
    let (mut world, reg) = build("street_block");
    let start = world.player_pos().expect("player");
    let turn0 = world.game_turn;
    let msgs = world.apply_input(&reg, &key_input('e'));
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "auto-examine publishes one UiFrame: {msgs:?}");
    assert_eq!(frames[0].mode, UiMode::MapInput, "examine stays in MapInput (no panel state)");
    assert!(!has_delta(&msgs), "examining is not a turn");
    assert_eq!(world.game_turn, turn0);
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.player_pos(), Some(start), "the player does not move");
    // The frame is a Gameplay frame: it carries the gameplay
    // terrain rect, like every MapInput frame.
    let t = synthetic_terrain_rect(1280, 720);
    assert_eq!(
        (frames[0].terrain_rect_x, frames[0].terrain_rect_w),
        (t.x, t.w),
        "examine frame must carry the gameplay terrain rect"
    );
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("That is a table.")),
        "the generic outcome names the table (iexamine::none's line):\n{}",
        rows.join("\n")
    );
    assert!(
        !rows.iter().any(|r| r.contains("< Examine >")),
        "no examine panel exists anymore:\n{}",
        rows.join("\n")
    );
}

/// Lane P5: the extended description — `e` inside look
/// mode opens CDDA's tabbed full-screen page on the
/// cursor tile; the default tab follows the upstream
/// constructor (creature, else furniture, else vehicle,
/// else terrain); tab keys switch; Esc returns to
/// LookAround with the cursor unmoved. Plus fast scroll:
/// `f` in look mode makes cursor steps ×5.
#[test]
fn p5_extended_description_tabs_and_fast_scroll() {
    let (mut world, reg) = build("parity_lab");
    // Walk to (5,5), open look, cursor onto the table (5,4).
    for c in "hhhkkk".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &key_input(';'));
    world.apply_input(&reg, &key_input('k'));
    assert_eq!(world.ui_state(), UiState::LookAround);
    assert_eq!(world.ui.look_cursor(), [5, 4, 0]);
    // 'e' opens the description: the table tile has
    // furniture and no creature, so the Furniture tab is
    // the default.
    let msgs = world.apply_input(&reg, &key_input('e'));
    assert_eq!(ui_frames(&msgs).len(), 1);
    assert_eq!(world.ui_state(), UiState::ExtendedDesc);
    assert_eq!(world.ui.desc_tab(), sim::ui::DescTab::Furniture);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows[0].contains("[c] Creature") && rows[0].contains("[t] Terrain"),
        "the tab bar rides row 0:\n{}",
        rows.join("\n")
    );
    assert!(
        rows.iter().any(|r| r.contains("That is a table.")),
        "the furniture tab names the table:\n{}",
        rows.join("\n")
    );
    assert!(
        rows.iter().any(|r| r.contains("Concealment: 50%")),
        "the furniture tab carries the def's coverage:\n{}",
        rows.join("\n")
    );
    assert!(
        rows.iter().any(|r| r.contains("Deconstructing the table would yield:")),
        "the furniture tab lists deconstruct yields:\n{}",
        rows.join("\n")
    );
    // 't' switches to the terrain tab (the floor under the
    // table).
    world.apply_input(&reg, &key_input('t'));
    assert_eq!(world.ui.desc_tab(), sim::ui::DescTab::Terrain);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("That is a floor.")),
        "the terrain tab names the floor:\n{}",
        rows.join("\n")
    );
    assert!(
        rows.iter().any(|r| r.contains("Bashing the floor would yield:")),
        "the terrain tab lists bash yields:\n{}",
        rows.join("\n")
    );
    // Esc returns to LookAround, cursor unmoved; fast
    // scroll then steps the cursor ×5 (clamped at the
    // scene's north edge here).
    let msgs = world.apply_input(&reg, &esc_input());
    assert_eq!(ui_frames(&msgs)[0].mode, UiMode::UiInput);
    assert_eq!(world.ui_state(), UiState::LookAround);
    assert_eq!(world.ui.look_cursor(), [5, 4, 0], "the cursor survives the description");
    world.apply_input(&reg, &key_input('f'));
    world.apply_input(&reg, &key_input('k'));
    assert_eq!(world.ui.look_cursor(), [5, 0, 0], "fast scroll steps ×5, clamped at the edge");
    // Esc closes look mode entirely.
    let msgs = world.apply_input(&reg, &esc_input());
    assert_eq!(ui_frames(&msgs)[0].mode, UiMode::MapInput);
    assert_eq!(world.ui_state(), UiState::Gameplay);
}

/// Lane P5, case 2: no valid target adjacent (beside
/// parity_lab's locker — plain furniture carries no
/// examine_action) — `e` answers with CDDA's "nothing
/// nearby" message and nothing else.
#[test]
fn p5_examine_no_target_message() {
    let (mut world, reg) = build("parity_lab");
    // Beside the locker at (10,3): (8,8) -> (10,4).
    for c in "kkkkll".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    assert_eq!(world.player_pos(), Some([10, 4, 0]));
    let turn0 = world.game_turn;
    let msgs = world.apply_input(&reg, &key_input('e'));
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "the message publishes one UiFrame: {msgs:?}");
    assert_eq!(frames[0].mode, UiMode::MapInput);
    assert!(!has_delta(&msgs), "examining is not a turn");
    assert_eq!(world.game_turn, turn0);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter()
            .any(|r| r.contains("There is nothing that can be examined nearby.")),
        "CDDA's no-target message:\n{}",
        rows.join("\n")
    );
}

/// Lane P5, case 3: several valid targets (at the west
/// edge of parity_lab's pond — the water tiles carry
/// examine_action "water_source") — `e` arms the direction
/// prompt; a direction with no valid target ends it
/// silently (CDDA returns nullopt); a valid direction
/// examines. No path spends a turn.
#[test]
fn p5_examine_prompt_invalid_direction_then_valid() {
    let (mut world, reg) = build("parity_lab");
    // Route to the pond's west edge (16,4): south through
    // the (opened) door, east along y=11, north up the
    // x=16 column. (The pond itself is x17..19 × y4..5.)
    for c in "j".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &key_input('o'));
    // Three souths: the first applies the pending Open to
    // the door, the second steps onto the door tile, the
    // third steps off it (east of the door tile is wall).
    for c in "jjj".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    for _ in 0..8 {
        world.apply_input(&reg, &key_input('l'));
    }
    for _ in 0..7 {
        world.apply_input(&reg, &key_input('k'));
    }
    assert_eq!(world.player_pos(), Some([16, 4, 0]), "at the pond's west edge");
    // Premises (so a future scene/RNG change fails HERE,
    // loudly, not mysteriously below): the water tile east
    // is a valid target; the grass tile south is not.
    let targets = world.examine_targets(&reg);
    assert!(targets.len() >= 2, "several targets arm the prompt: {targets:?}");
    assert!(targets.contains(&[17, 4, 0]), "the water tile is a target: {targets:?}");
    assert!(!targets.contains(&[16, 5, 0]), "the grass tile is not: {targets:?}");
    let turn0 = world.game_turn;
    // 'e' arms the prompt: no reply, no turn.
    let msgs = world.apply_input(&reg, &key_input('e'));
    assert!(msgs.is_empty(), "arming the prompt replies nothing: {msgs:?}");
    assert_eq!(world.game_turn, turn0);
    // South is plain grass — no valid target: the prompt
    // ends silently (no frame, no message, no turn).
    let msgs = world.apply_input(&reg, &key_input('j'));
    assert!(msgs.is_empty(), "an invalid direction is silent: {msgs:?}");
    assert_eq!(world.game_turn, turn0);
    // Re-arm and examine east: the water tile (17,4).
    let msgs = world.apply_input(&reg, &key_input('e'));
    assert!(msgs.is_empty(), "re-arming replies nothing: {msgs:?}");
    let msgs = world.apply_input(&reg, &key_input('l'));
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "examining publishes one UiFrame: {msgs:?}");
    assert_eq!(frames[0].mode, UiMode::MapInput);
    assert!(!has_delta(&msgs), "examining is not a turn");
    assert_eq!(world.game_turn, turn0);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("That is a shallow water.")),
        "the water tile's generic outcome:\n{}",
        rows.join("\n")
    );
}

#[test]
fn m1_pickup_menu_lists_stack_and_confirm_moves_one_unit() {
    let (mut world, reg) = build("destructible_street");
    // Walk to the rock pile at (3,3) (the T8 route).
    world.apply_input(&reg, &key_input('h'));
    world.apply_input(&reg, &key_input('h'));
    world.apply_input(&reg, &key_input('k'));
    assert_eq!(world.player_pos(), Some([3, 3, 0]));
    assert_eq!(
        world.tile_items([3, 3, 0]).map(|(id, n)| (sim::World::item_display_name(&reg, id), n)),
        Some(("rock".to_string(), 3))
    );
    let turn0 = world.game_turn;
    // 'g' opens the selector: one UiFrame, no Delta, no turn;
    // the grid lists the tile's stack honestly (name × count).
    let msgs = world.apply_input(&reg, &key_input('g'));
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "'g' must open a menu, not execute: {msgs:?}");
    assert_eq!(frames[0].mode, UiMode::UiInput);
    assert!(!has_delta(&msgs), "opening the pickup menu is not a turn");
    assert_eq!(world.game_turn, turn0);
    assert_eq!(world.ui_state(), UiState::Pickup);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("rock") && r.contains("× 3")),
        "pickup menu lists the tile stack:\n{}",
        rows.join("\n")
    );
    // Cancel (Esc): nothing moves, no turn.
    let msgs = world.apply_input(&reg, &esc_input());
    assert_eq!(ui_frames(&msgs)[0].mode, UiMode::MapInput);
    assert_eq!(world.tile_items([3, 3, 0]).map(|t| t.1), Some(3));
    assert!(world.carried_items().is_empty());
    assert_eq!(world.game_turn, turn0, "cancelling spends no turn");
    // Re-open and confirm with Enter: the EXISTING S6 rule
    // runs (one unit), exactly one turn is consumed, the menu
    // closes (a MapInput UiFrame rides the flush), and the
    // Delta carries the pile's TileChange.
    world.apply_input(&reg, &key_input('g'));
    let msgs = world.apply_input(&reg, &enter_input());
    let d = delta_of(&msgs);
    let tc = d
        .tile_changes
        .as_ref()
        .expect("delta carries tile changes")
        .iter()
        .find(|c| c.pos.as_ref().is_some_and(|p| (p.x, p.y, p.z) == (3, 3, 0)))
        .expect("pickup emits a TileChange for the pile");
    assert_eq!(tc.item_count, 2, "one unit left the pile");
    assert!(
        ui_frames(&msgs).iter().any(|f| f.mode == UiMode::MapInput),
        "confirm closes the menu (MapInput frame): {msgs:?}"
    );
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn0 + 1, "confirm consumes exactly one turn");
    assert_eq!(
        world.tile_items([3, 3, 0]).map(|t| t.1),
        Some(2),
        "the Snapshot-visible pile shrank"
    );
    assert_eq!(world.carried_items().len(), 1, "the unit joined the carried list");
    assert_eq!(world.carried_items()[0].1, 1);
    // Scenario-level: a fresh Snapshot says the same thing.
    let snap = world.build_snapshot(&reg, 99, 1);
    let block = snap
        .blocks
        .as_ref()
        .unwrap()
        .iter()
        .find(|b| b.origin.as_ref().is_some_and(|o| (o.x, o.y, o.z) == (0, 0, 0)))
        .expect("origin block");
    let idx = 3 * 12 + 3;
    assert_eq!(block.item_count.as_ref().unwrap()[idx], 2, "snapshot pile count");
}

#[test]
fn m1_drop_menu_and_adjacent_drop_execute() {
    let (mut world, reg) = build("street_block");
    let start = world.player_pos().expect("player");
    let turn0 = world.game_turn;
    // 'd' opens the drop selector over the carried list.
    let msgs = world.apply_input(&reg, &key_input('d'));
    let frames = ui_frames(&msgs);
    assert_eq!(frames.len(), 1, "'d' must open a menu, not execute: {msgs:?}");
    assert!(!has_delta(&msgs));
    assert_eq!(world.game_turn, turn0);
    assert_eq!(world.ui_state(), UiState::Drop);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("rock")) && rows.iter().any(|r| r.contains("stick")),
        "drop menu lists the carried stacks:\n{}",
        rows.join("\n")
    );
    // Cursor to the stick (row 1), confirm: the stick lands on
    // the player's tile, one turn, menu closed.
    world.apply_input(&reg, &key_input('j'));
    let msgs = world.apply_input(&reg, &enter_input());
    let d = delta_of(&msgs);
    assert!(
        d.tile_changes.as_ref().unwrap().iter().any(|c| {
            c.pos.as_ref().is_some_and(|p| (p.x, p.y, p.z) == (start[0], start[1], start[2]))
                && c.item_count == 1
        }),
        "drop emits the tile change: {d:?}"
    );
    assert_eq!(world.game_turn, turn0 + 1, "confirm consumes exactly one turn");
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.carried_items().len(), 1, "only the rocks remain carried");
    assert_eq!(
        world.tile_items(start).map(|(id, n)| (sim::World::item_display_name(&reg, id), n)),
        Some(("stick".to_string(), 1))
    );
    // 'D' = drop to adjacent: selector, confirm, THEN a
    // direction prompt; the drop lands on the adjacent tile.
    let turn1 = world.game_turn;
    let msgs = world.apply_input(&reg, &key_input('D'));
    assert_eq!(ui_frames(&msgs).len(), 1, "'D' opens the selector: {msgs:?}");
    assert_eq!(world.ui_state(), UiState::DropAdjacent);
    let msgs = world.apply_input(&reg, &enter_input());
    assert!(
        !has_delta(&msgs),
        "confirming an adjacent drop only arms the prompt: {msgs:?}"
    );
    assert_eq!(world.game_turn, turn1, "no turn until the direction lands");
    assert_eq!(world.ui_state(), UiState::Gameplay);
    let msgs = world.apply_input(&reg, &key_input('l'));
    let _ = delta_of(&msgs);
    assert_eq!(world.game_turn, turn1 + 1, "the directed drop consumes one turn");
    assert_eq!(
        world
            .tile_items([start[0] + 1, start[1], start[2]])
            .map(|(id, n)| (sim::World::item_display_name(&reg, id), n)),
        Some(("rock".to_string(), 1)),
        "the rock landed east of the player"
    );
    assert_eq!(world.player_pos(), Some(start), "dropping is not moving");
}

/// Parity P3 behaviour pins: invlet letters select their
/// row, and the `/` filter narrows the display while marks
/// and confirmation stay attached to the right SOURCE stack
/// (the grouping/filtering cannot misattach them — the
/// failure mode the source-keyed marks exist to prevent).
#[test]
fn p3_invlet_selects_and_filter_keeps_source_identity() {
    let (mut world, reg) = build("parity_lab");
    // Inventory: the display is category-grouped (Guns,
    // Ammo, Tools, Food, Manuals, Spare parts, Clothing),
    // so the rock stack — LAST in carried order — is
    // display row 5 with invlet 'f'. Typing 'f' selects it.
    world.apply_input(&reg, &key_input('i'));
    assert_eq!(world.ui.cursor(), 0);
    world.apply_input(&reg, &key_input('f'));
    assert_eq!(world.ui.cursor(), 5, "invlet 'f' selects the rock row");
    // The movement aliases keep their meaning: 'j' moves
    // down instead of selecting the 'j' invlet row.
    world.apply_input(&reg, &key_input('j'));
    assert_eq!(world.ui.cursor(), 6, "'j' is cursor movement, not an invlet");
    world.apply_input(&reg, &esc_input());

    // Drop with a filter: '/' + "rock" + Enter narrows the
    // display to the rock stack alone; confirming drops
    // exactly one rock (its source stack), nothing else.
    let start = world.player_pos().expect("player");
    world.apply_input(&reg, &key_input('d'));
    world.apply_input(&reg, &key_input('/'));
    for c in "rock".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input()); // commit the filter
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("rock")),
        "filtered drop lists the rock:\n{}",
        rows.join("\n")
    );
    assert!(
        !rows.iter().any(|r| r.contains("Glock")),
        "the filter hides the other stacks:\n{}",
        rows.join("\n")
    );
    world.apply_input(&reg, &enter_input()); // confirm the drop
    let carried: Vec<(String, u16)> = world
        .carried_items()
        .iter()
        .map(|&(id, n)| (World::item_display_name(&reg, id), n))
        .collect();
    assert!(
        carried.contains(&("rock".to_string(), 2)),
        "one rock left the carried stack of 3: {carried:?}"
    );
    assert_eq!(carried.len(), 8, "no other stack was touched");
    let ground: Vec<(String, u16)> = world
        .tile_stacks(start)
        .iter()
        .map(|&(id, n)| (World::item_display_name(&reg, id), n))
        .collect();
    assert_eq!(
        ground,
        vec![("rock".to_string(), 1)],
        "the dropped rock is the player tile's only stack"
    );
}

#[test]
fn m1_new_states_parse_for_ui_start() {
    for name in ["messages", "message-log", "log", "pickup", "drop", "drop_adjacent"] {
        assert!(UiState::parse(name).is_some(), "ui_start name {name:?} must parse");
    }
    assert_eq!(UiState::parse("messages"), Some(UiState::MessageLog));
    // Lane P5: "examine" no longer names a state (examine is
    // a MapInput action under D3=A); the extended
    // description is the new look-side state.
    assert_eq!(UiState::parse("examine"), None);
    assert_eq!(UiState::parse("extended_desc"), Some(UiState::ExtendedDesc));
    assert_eq!(UiState::parse("pickup"), Some(UiState::Pickup));
    assert_eq!(UiState::parse("drop"), Some(UiState::Drop));
    // A scene can also START in the pickup menu.
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("street_block")).expect("scene loads");
    scene.ui_start = Some("messages".to_string());
    let world = World::from_scene(&reg, &scene).expect("world builds");
    assert_eq!(world.ui_state(), UiState::MessageLog);
}

#[test]
fn t2_lookaround_publishes_look_cursor() {
    // Look-cursor gate (2026-11-30): the UiFrame must carry the
    // look cursor tile, the way the terrain rect already rides
    // it — the engine cannot draw CDDA's on-terrain cursor
    // without it. ';' publishes active + the player tile; a
    // look move publishes the NEW tile on the next frame; Esc
    // publishes active=false.
    let (mut world, reg) = build("street_block");
    let start = world.player_pos().expect("player");

    // Gameplay: no cursor.
    let f = world.refresh_ui(&reg).expect("gameplay frame");
    assert!(!f.look_cursor_active, "gameplay frame carries no look cursor");

    // ';' opens LookAround on the player tile.
    let msgs = world.apply_input(&reg, &key_input(';'));
    let f = ui_frames(&msgs)[0];
    assert!(f.look_cursor_active, "look frame must activate the cursor");
    assert_eq!(
        (f.look_cursor_x, f.look_cursor_y, f.look_cursor_z),
        (start[0], start[1], start[2]),
        "cursor starts on the player tile"
    );

    // 'l' moves the look cursor east; the NEXT frame carries it.
    let msgs = world.apply_input(&reg, &key_input('l'));
    let f = ui_frames(&msgs)[0];
    assert!(f.look_cursor_active);
    assert_eq!(
        (f.look_cursor_x, f.look_cursor_y, f.look_cursor_z),
        (start[0] + 1, start[1], start[2]),
        "look move publishes the new cursor tile"
    );

    // validate_frame surfaces the same cursor to the engine.
    let v = validate_frame(world.ui_store(), f).expect("look frame validates");
    assert_eq!(v.look_cursor, Some([start[0] + 1, start[1], start[2]]));

    // Esc closes look: the frame deactivates the cursor.
    let msgs = world.apply_input(&reg, &esc_input());
    let f = ui_frames(&msgs)[0];
    assert!(!f.look_cursor_active, "Esc frame must deactivate the cursor");
    let v = validate_frame(world.ui_store(), f).expect("close frame validates");
    assert_eq!(v.look_cursor, None);
}
