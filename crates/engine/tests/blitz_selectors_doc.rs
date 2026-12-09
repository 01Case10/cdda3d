//! Slice 5 — Modern selectors in Blitz (mockup 06):
//! Pickup/Drop/DropAdjacent/VerbSelect/ItemAction,
//! mouse-first. Document asserted from live sim state,
//! clicks forwarded as the equivalent sim inputs.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu::{self, SelectorHit};
use proto::{InputKind, InputT};
use sim::ui::{ItemVerb, MenuStyle, UiState};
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
fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}
fn open_world(keys: &str) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for c in keys.chars() {
        world.apply_input(&reg, &key_input(c));
    }
    (world, reg)
}
fn center(html: &str, selector: &str) -> (f32, f32) {
    let harness = Harness::from_html_with(
        html,
        HarnessOptions { width: W, height: H, ..Default::default() },
    );
    harness.center_of(selector)
}
fn click(world: &mut World, reg: &DefRegistry, selector: &str) -> Option<SelectorHit> {
    let html = blitz_menu::selector_html(world, reg);
    let (x, y) = center(&html, selector);
    let mut doc = blitz_menu::build_selector_document(world, reg, W, H);
    blitz_menu::forward_selector_click(world, reg, &mut doc, x, y, 0)
}

#[test]
fn blitz_pickup_document_from_live_state() {
    let (mut world, reg) = open_world("hg");
    assert_eq!(world.ui_state(), UiState::Pickup);
    let html = blitz_menu::selector_html(&mut world, &reg);
    for token in [
        "Pick up",
        "Search",
        "1 match",
        "Mark all",
        "Quantity: [ 1 / 1 ]",
        "Capacity:",
        "[-]",
        "Tools",
        "[ ]",
        "hammer",
        "hammer - actions",
        "Take (pick up)",
    ] {
        assert!(html.contains(token), "{token} in pickup document");
    }
    // No invlet letters next to items in Modern.
    assert!(!html.contains("a - hammer"), "no invlet in Modern pickup");
}

#[test]
fn blitz_pickup_click_mark_markall_collapse_search() {
    // Drop selector: several categories to collapse.
    let (mut world, reg) = open_world("d");
    assert_eq!(world.ui_state(), UiState::Drop);
    let turn = world.game_turn;
    // Row click selects and toggles the mark.
    let hit = click(&mut world, &reg, "#sel-row-0");
    assert_eq!(hit, Some(SelectorHit::Row(0)));
    assert_eq!(world.ui.marked_count(), 1, "click marks");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("[x]"), "marked checkbox renders");
    // Click again unmarks.
    click(&mut world, &reg, "#sel-row-0");
    assert_eq!(world.ui.marked_count(), 0, "click unmarks");
    // Mark all (PIC-04).
    let hit = click(&mut world, &reg, "#sel-mark-all");
    assert_eq!(hit, Some(SelectorHit::MarkAll));
    assert_eq!(world.ui.marked_count(), 8, "mark-all marks every stack");
    // Collapse a section via its heading.
    let hit = click(&mut world, &reg, "#sel-heading-guns");
    assert_eq!(hit, Some(SelectorHit::SectionToggle("guns".to_string())));
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("[+]"), "collapsed glyph");
    assert!(!html.contains("Glock carry pistol"), "collapsed rows hidden");
    // Expand again.
    click(&mut world, &reg, "#sel-heading-guns");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Glock carry pistol"), "expanded rows back");
    // Search click opens the filter; typing filters live.
    let hit = click(&mut world, &reg, "#sel-search");
    assert_eq!(hit, Some(SelectorHit::Search));
    for c in "rock".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("1 match"), "search match count: {html}");
    assert!(html.contains("rock"), "match shown");
    assert!(!html.contains("Glock carry pistol"), "non-match filtered out");
    assert_eq!(world.game_turn, turn, "navigation/search costs no turn");
}

#[test]
fn blitz_pickup_quantity_and_confirm_executes() {
    let (mut world, reg) = open_world("hhhhg");
    let turn = world.game_turn;
    // Quantity + button raises the prompt and marks.
    let hit = click(&mut world, &reg, "#sel-qty-plus");
    assert_eq!(hit, Some(SelectorHit::QtyPlus));
    click(&mut world, &reg, "#sel-qty-plus");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Quantity: [ 3 / 5 ]"), "quantity prompt: {html}");
    assert!(html.contains("(take 3)"), "row shows take count");
    // Quantity - lowers it.
    let hit = click(&mut world, &reg, "#sel-qty-minus");
    assert_eq!(hit, Some(SelectorHit::QtyMinus));
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Quantity: [ 2 / 5 ]"), "quantity lowered");
    // Confirm button executes once: 2 units, 2 turns.
    let hit = click(&mut world, &reg, "#sel-confirm");
    assert_eq!(hit, Some(SelectorHit::Confirm));
    assert_eq!(world.ui_state(), UiState::Gameplay, "confirm closes");
    assert_eq!(world.game_turn, turn + 2, "a turn per unit");
    assert!(
        world.carried_items().iter().any(|&(_, n)| n == 5),
        "carried rock x3 -> x5: {:?}",
        world.carried_items()
    );
    assert_eq!(world.tile_items([4, 8, 0]).map(|t| t.1), Some(3), "pile 5 -> 3");
}

#[test]
fn blitz_verb_select_and_item_action_clicks() {
    // VerbSelect (Eat): only eligible items, click selects,
    // confirm executes the verb.
    let (mut world, reg) = open_world("E");
    assert_eq!(world.ui_state(), UiState::VerbSelect);
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("cracker"), "eligible item listed");
    assert!(!html.contains("Glock carry pistol"), "ineligible items not listed");
    let turn = world.game_turn;
    let hit = click(&mut world, &reg, "#sel-confirm");
    assert_eq!(hit, Some(SelectorHit::Confirm));
    assert_eq!(world.game_turn, turn + 1, "eat costs its turn");
    // ItemAction: applicable verbs only; verb click executes.
    let (mut world, reg) = open_world("ijjjjjj");
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), UiState::ItemAction);
    let html = blitz_menu::item_action_html(&mut world, &reg);
    assert!(html.contains("t-shirt - actions"), "item-action title");
    assert!(html.contains("Wear (W)"), "wear verb listed");
    assert!(!html.contains("Read"), "inapplicable verb not listed");
    let (x, y) = center(&html, "#sel-verb-wear");
    let mut doc = blitz_menu::build_item_action_document(&mut world, &reg, W, H);
    let hit = blitz_menu::forward_selector_click(&mut world, &reg, &mut doc, x, y, 0);
    assert_eq!(hit, Some(SelectorHit::Verb(ItemVerb::Wear)));
    assert_eq!(world.ui_state(), UiState::Gameplay, "wear executed and closed");
}
