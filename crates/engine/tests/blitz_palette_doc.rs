//! Slice 5 — command palette in Blitz (mockup 04):
//! F4 opens (PAL-00; F4 has no CDDA action bound in any
//! context — Joey 2026-12-09, slice 5's Ctrl+K removed),
//! search filters real actions, Enter/click executes
//! through the same key paths, Esc/F4 closes. Classic
//! F4 does nothing; Ctrl+K is plain `k` in both styles.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu::{self, PaletteHit};
use proto::{InputKind, InputT};
use sim::ui::{MenuStyle, UiState};
use sim::{DefRegistry, Scene, World};

const W: u32 = 1280;
const H: u32 = 720;

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}
fn enter_input() -> InputT {
    let mut input = key_input('\n');
    input.key_code = 0x1002;
    input
}
fn esc_input() -> InputT {
    let mut input = key_input('\n');
    input.key_code = 0x1001;
    input
}
fn ctrl_k_input() -> InputT {
    let mut input = key_input('k');
    input.modifiers = 2; // ctrl
    input
}
fn f4_input() -> InputT {
    let mut input = key_input('\n');
    input.key_code = 0x1101 + 3; // KEY_F1 + 3
    input
}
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

#[test]
fn blitz_palette_opens_filters_and_esc_closes() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    let turn = world.game_turn;
    world.apply_input(&reg, &f4_input());
    assert_eq!(world.ui_state(), UiState::Palette, "F4 opens the palette");
    let html = blitz_menu::palette_html(&world);
    for token in ["type what you want to do", "Eat", "Examine", "Wear", "Wait", "Inventory"] {
        assert!(html.contains(token), "{token} in palette document");
    }
    // Typing filters (mockup 04's "eat" query).
    for c in "eat".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let html = blitz_menu::palette_html(&world);
    assert!(html.contains("&gt; eat"), "query line: {html}");
    assert!(html.contains("Eat"), "Eat entry survives the filter");
    assert!(!html.contains("Inventory"), "non-matching entries filtered out");
    // Recipe entries appear for a recipe query and open
    // Crafting rather than crafting blind.
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), UiState::Gameplay, "Esc closes");
    assert_eq!(world.game_turn, turn, "palette navigation costs no turn");
    world.apply_input(&reg, &f4_input());
    for c in "pebble".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let html = blitz_menu::palette_html(&world);
    assert!(html.contains("Craft pebble"), "recipe entry indexed: {html}");
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), UiState::Crafting, "recipe entry opens Crafting");
    assert_eq!(world.game_turn, turn, "opening crafting costs no turn");
}

#[test]
fn blitz_palette_enter_and_click_execute_same_as_key() {
    // Enter executes Eat: same selector, execution, cost
    // as pressing 'E' then Enter directly.
    let (mut direct, reg) = open_world(MenuStyle::Modern);
    direct.apply_input(&reg, &key_input('E'));
    direct.apply_input(&reg, &enter_input());
    let (mut world, reg) = open_world(MenuStyle::Modern);
    world.apply_input(&reg, &f4_input());
    for c in "eat".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), UiState::VerbSelect, "Eat opens Consume selector");
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.carried_items(), direct.carried_items(), "palette eat == direct eat");
    assert_eq!(world.game_turn, direct.game_turn, "same turn cost");
    // Click executes too (Inventory entry opens Inventory).
    let (mut world, reg) = open_world(MenuStyle::Modern);
    world.apply_input(&reg, &f4_input());
    for c in "inventory".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let html = blitz_menu::palette_html(&world);
    let harness = Harness::from_html_with(
        &html,
        HarnessOptions { width: W, height: H, ..Default::default() },
    );
    let (x, y) = harness.center_of("#pal-row-0");
    let mut doc = blitz_menu::build_palette_document(&world, W, H);
    let hit = blitz_menu::forward_palette_click(&mut world, &reg, &mut doc, x, y, 0);
    assert_eq!(hit, Some(PaletteHit::Row(0)));
    assert_eq!(world.ui_state(), UiState::Inventory, "click executed Inventory entry");
}

#[test]
fn blitz_palette_classic_ctrl_k_unchanged() {
    // Classic F4: unbound in CDDA, so nothing happens.
    let (mut world, reg) = open_world(MenuStyle::Classic);
    let pos = world.player_pos();
    let turn = world.game_turn;
    world.apply_input(&reg, &f4_input());
    assert_ne!(world.ui_state(), UiState::Palette, "no palette in Classic");
    assert_eq!(world.player_pos(), pos, "Classic F4 does not move");
    assert_eq!(world.game_turn, turn, "Classic F4 costs no turn");
    // Ctrl+K is the plain 'k' move in both styles now.
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = open_world(style);
        let pos = world.player_pos();
        world.apply_input(&reg, &ctrl_k_input());
        assert_ne!(world.ui_state(), UiState::Palette, "{style:?} Ctrl+K opens nothing");
        assert_ne!(world.player_pos(), pos, "{style:?} Ctrl+K moves north as 'k'");
    }
}
