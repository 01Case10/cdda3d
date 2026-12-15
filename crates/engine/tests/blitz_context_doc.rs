//! Slice 9 — right-click contextual dropdown in Blitz.
//! Document renders from live sim state (the valid-actions
//! query's entries, tile-name header); clicking an entry
//! executes through the same sim path as its key/menu
//! equivalent; click elsewhere / Esc closes, no turn.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu;
use proto::{InputKind, InputT, PickResultT, Vec3iT};
use sim::ui::{MenuStyle, UiState};
use sim::{DefRegistry, Scene, World};

const W: u32 = 1280;
const H: u32 = 720;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}
fn open_world(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}

/// The live right-click flow: button-2 press (anchor in UI
/// coords) then the engine's terrain PickResult (the tile).
fn right_click_tile(world: &mut World, reg: &DefRegistry, tile: [i32; 3]) {
    let mut input = InputT::default();
    input.kind = InputKind::MouseButton;
    input.mouse_x = 500;
    input.mouse_y = 320;
    input.button = 2;
    input.pressed = true;
    world.apply_input(reg, &input);
    let mut pick = PickResultT::default();
    pick.request_id = 7;
    pick.hit = true;
    pick.pos = Some(Vec3iT { x: tile[0], y: tile[1], z: tile[2] });
    world.apply_pick_result(reg, &pick);
}

fn click_selector(
    world: &mut World,
    reg: &DefRegistry,
    html: &str,
    selector: &str,
    doc: &mut blitz_html::HtmlDocument,
) -> Option<usize> {
    let harness = Harness::from_html_with(
        html,
        HarnessOptions { width: W, height: H, ..Default::default() },
    );
    let (x, y) = harness.center_of(selector);
    blitz_menu::forward_context_click(world, reg, doc, x, y, 0)
}

#[test]
fn blitz_context_dropdown_entries_and_pickup_click() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    let turn = world.game_turn;
    // Hammer pile adjacent west.
    right_click_tile(&mut world, &reg, [7, 8, 0]);
    assert_eq!(world.ui_state(), UiState::ContextMenu, "dropdown opens");
    assert_eq!(world.game_turn, turn, "opening costs no turn");
    let html = blitz_menu::context_html(&world, &reg);
    for token in ["Look", "Pick up", "Drop", "Throw at"] {
        assert!(html.contains(token), "{token} in dropdown document: {html}");
    }
    assert!(html.contains("Bash"), "floor bash_result offers Bash: {html}");
    assert!(!html.contains("Fire at"), "no gun wielded, no Fire at: {html}");
    // Click Pick up (entry 1): transfer preset to the tile.
    let mut doc = blitz_menu::build_context_document(&world, &reg, W, H);
    let hit = click_selector(&mut world, &reg, &html, "#ctx-1", &mut doc);
    assert_eq!(hit, Some(1), "Pick up entry clicked");
    assert_eq!(world.ui_state(), UiState::DropAdjacent, "transfer opens");
    assert_eq!(world.ui.transfer_target(), Some([7, 8, 0]), "preset to clicked tile");
    assert_eq!(world.game_turn, turn, "opening the selector costs no turn");
}

#[test]
fn blitz_context_dropdown_look_and_click_elsewhere() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    let turn = world.game_turn;
    right_click_tile(&mut world, &reg, [8, 10, 0]); // closed door, 2 south
    assert_eq!(world.ui_state(), UiState::ContextMenu);
    let html = blitz_menu::context_html(&world, &reg);
    assert!(html.contains("door"), "tile-name header names the door: {html}");
    // Click elsewhere closes, no turn.
    let mut doc = blitz_menu::build_context_document(&world, &reg, W, H);
    let hit = blitz_menu::forward_context_click(&mut world, &reg, &mut doc, 30.0, 30.0, 0);
    assert_eq!(hit, None, "click elsewhere hits no entry");
    assert_eq!(world.ui_state(), UiState::Gameplay, "click elsewhere closes");
    assert_eq!(world.game_turn, turn, "closing costs no turn");
    // Reopen, click Look (entry 0): cursor lands on the tile.
    right_click_tile(&mut world, &reg, [8, 10, 0]);
    let html = blitz_menu::context_html(&world, &reg);
    let mut doc = blitz_menu::build_context_document(&world, &reg, W, H);
    let hit = click_selector(&mut world, &reg, &html, "#ctx-0", &mut doc);
    assert_eq!(hit, Some(0));
    assert_eq!(world.ui_state(), UiState::LookAround);
    assert_eq!(world.ui.look_cursor(), [8, 10, 0]);
    assert_eq!(world.game_turn, turn, "look costs no turn");
}

#[test]
fn blitz_context_dropdown_classic_right_click_unchanged() {
    let (mut world, reg) = open_world(MenuStyle::Classic);
    let turn = world.game_turn;
    right_click_tile(&mut world, &reg, [7, 8, 0]);
    assert_eq!(world.ui_state(), UiState::Gameplay, "Classic: no dropdown");
    assert_eq!(world.game_turn, turn, "Classic right-click costs no turn");
}
