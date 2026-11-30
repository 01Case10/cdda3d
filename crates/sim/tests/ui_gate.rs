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

fn esc_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_ESCAPE;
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
    // pre_print_all_tile_info from row 1) appear inside the
    // panel only — row_strings are already proven text-free
    // left of sb above; here the content must exist at all.
    assert!(
        rows.iter().any(|r| {
            char_col(r, "Terrain:").is_some_and(|c| c >= sb)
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
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("Cataclysm: Sim")),
        "gameplay grid must spell the sidebar title:\n{}",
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

    // Inventory (a UiInput state) carries no terrain rect (-1
    // per the frame_notification convention): in CDDA 0.I-1 the
    // inventory selector's window snaps to TERMX x TERMY
    // (inventory_ui.cpp prepare_layout/resize_window), so it
    // takes over the screen and there is no terrain to show.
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
    // pick (the recorded pick is untouched).
    world.apply_input(&reg, &key_input('i'));
    let layout = world.ui.layout();
    let x = (layout.list_left_col as u32 * layout.cell_w + 2) as i32;
    let y = ((layout.list_top_row + 1) as u32 * layout.cell_h + 2) as i32;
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
/// the sim's established convention is `apply_wheel(delta)` ->
/// `move_cursor(delta)`, so +1 moves the selection DOWN one
/// row and -1 moves it UP. (The engine's winit-side sign flip
/// that produces this convention is pinned in the engine's
/// `live_wheel_*` unit tests.)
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
/// renderer draws. `render_crafting` starts its list at
/// `list_top_row + 1` (its left pane has a border row the
/// inventory lacks); the pre-fix `apply_click` used
/// `list_top_row` for every state, so every crafting click
/// selected the row BELOW the one clicked, and a click on the
/// pane's border row selected the first recipe.
#[test]
fn t2_click_crafting_rows_match_the_renderer() {
    let (mut world, reg) = build("street_block");
    world.apply_input(&reg, &key_input('&'));
    assert_eq!(world.ui_state(), UiState::Crafting);
    let layout = world.ui.layout();
    let x = (layout.list_left_col as u32 * layout.cell_w + 2) as i32;
    // Row index 2 is DRAWN at grid row list_top_row + 1 + 2.
    let y = ((layout.list_top_row + 1 + 2) as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert_eq!(ui_frames(&msgs).len(), 1, "crafting click publishes: {msgs:?}");
    assert_eq!(world.ui.cursor(), 2, "clicking drawn row 2 selects row 2");
    // The pane border row (list_top_row) draws no recipe:
    // clicking it selects nothing and publishes nothing.
    let y = (layout.list_top_row as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert!(msgs.is_empty(), "border-row click publishes nothing: {msgs:?}");
    assert_eq!(world.ui.cursor(), 2, "border-row click changes no selection");
}

/// Menu-mouse: a click has a RIGHT bound too. Crafting's right
/// pane shows the selected recipe's details — the pre-fix
/// hit-test had no x bound at all, so a click on the detail
/// pane at a list row's height selected that row.
#[test]
fn t2_click_crafting_right_pane_selects_nothing() {
    let (mut world, reg) = build("street_block");
    world.apply_input(&reg, &key_input('&'));
    let layout = world.ui.layout();
    // Deep in the right (detail) pane, at drawn row 1's height.
    let x = (layout.cols as u32 * 2 / 3 * layout.cell_w) as i32;
    let y = ((layout.list_top_row + 1 + 1) as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert!(msgs.is_empty(), "right-pane click publishes nothing: {msgs:?}");
    assert_eq!(world.ui.cursor(), 0, "right-pane click changes no selection");
}

/// Menu-mouse: clicking a main-menu entry selects it (the
/// menu's list geometry comes from `menu_box`, not the
/// full-frame list rows).
#[test]
fn t2_click_main_menu_entry_selects_it() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("street_block")).expect("scene loads");
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    assert_eq!(world.ui_state(), UiState::MainMenu);
    let layout = world.ui.layout();
    // menu_box (ui.rs): bw = cols/2, bh = rows/2, origin
    // centered; entries start at (bx + 2, by + 4).
    let bw = (layout.cols / 2).max(10).min(layout.cols);
    let bh = (layout.rows / 2).max(10).min(layout.rows);
    let bx = (layout.cols - bw) / 2;
    let by = (layout.rows - bh) / 2;
    let x = ((bx + 2) as u32 * layout.cell_w + 2) as i32;
    let y = ((by + 4 + 2) as u32 * layout.cell_h + 2) as i32;
    let msgs = world.apply_input(&reg, &mouse_input(x, y));
    assert_eq!(ui_frames(&msgs).len(), 1, "menu click publishes: {msgs:?}");
    assert_eq!(world.ui.cursor(), 2, "clicking entry 2 selects entry 2");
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
    assert!(
        rows.iter().any(|r| r.contains("CATACLYSM")),
        "menu grid spells the title:\n{}",
        rows.join("\n")
    );
    assert!(rows.iter().any(|r| r.contains("New Game")));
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
                scene_name: "race".to_string(),
                player_pos: Some([0, 0, 0]),
                player_hp: Some(255),
                clock: format!("frame {n}"),
                weather: "clear".to_string(),
                carried: vec![("rock".to_string(), 3), ("stick".to_string(), 1)],
                messages: Vec::new(),
                look_lines: Vec::new(),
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
