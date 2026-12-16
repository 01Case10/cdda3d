//! Slice 5 — Modern selectors in Blitz: Pickup/Drop/
//! DropAdjacent are the FO4-style transfer screen (Joey
//! 2026-12-08: copy Fallout 4's interaction — two panels,
//! click to move, TAKE ALL, quantity prompt, no marks);
//! VerbSelect is a unified-inventory entry mode (M2).
//! Document asserted from live sim state, clicks
//! forwarded as the equivalent sim inputs.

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
fn esc_input() -> InputT {
    let mut input = key_input('\n');
    input.key_code = 0x1001;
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
fn blitz_transfer_document_from_live_state() {
    // FO4 transfer screen: MY INVENTORY left, GROUND right,
    // flat alphabetical lists, category arrows, TAKE ALL
    // footer. No search box, no marks, no confirm step.
    let (mut world, reg) = open_world("hg");
    assert_eq!(world.ui_state(), UiState::Pickup);
    let html = blitz_menu::selector_html(&mut world, &reg);
    for token in [
        "MY INVENTORY",
        "GROUND",
        "TAKE ALL",
        "TRANSFER",
        "EXIT",
        "hammer",
        "Glock carry pistol",
        "t-shirt",
        "Weight",
        "Volume",
    ] {
        assert!(html.contains(token), "{token} in transfer document");
    }
    for token in ["Search", "Mark all", "[ ]", "[-]", "Take (pick up)"] {
        assert!(!html.contains(token), "{token} must be gone from transfer");
    }
    // Flat alphabetical: 9x19mm before Glock before backpack
    // on the left panel (source order is Glock first).
    let ammo = html.find("9x19mm").expect("ammo row");
    let pack = html.find("backpack").expect("backpack row");
    let glock = html.find("Glock carry pistol").expect("glock row");
    assert!(ammo < pack && pack < glock, "left list is alphabetical");
}

#[test]
fn blitz_transfer_click_moves_items_both_ways() {
    // Click a ground item: it transfers immediately, the
    // screen stays open, one turn for one unit.
    let (mut world, reg) = open_world("hg");
    let turn = world.game_turn;
    let hit = click(&mut world, &reg, "#tr-row-right-0");
    assert!(hit.is_some(), "ground row click hits");
    assert_eq!(world.ui_state(), UiState::Pickup, "transfer screen stays open");
    assert_eq!(world.game_turn, turn + 1, "one unit, one turn");
    assert!(
        world.carried_items().iter().any(|&(_, n)| n == 1)
            && world.tile_stacks([7, 8, 0]).is_empty(),
        "hammer moved to inventory: {:?}",
        world.carried_items()
    );
    // Click an inventory item: it drops to the ground tile.
    // Left list alphabetical: row 3 is the Glock (9x19mm,
    // backpack, cracker, Glock).
    let hit = click(&mut world, &reg, "#tr-row-left-3");
    assert!(hit.is_some(), "inventory row click hits");
    assert_eq!(world.ui_state(), UiState::Pickup, "still open after drop");
    assert_eq!(world.game_turn, turn + 2, "drop costs its turn");
    assert_eq!(
        world.tile_items([7, 8, 0]).map(|t| t.1),
        Some(1),
        "glock now on the ground tile"
    );
    // Esc exits, no turn.
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), UiState::Gameplay, "Esc exits transfer");
    assert_eq!(world.game_turn, turn + 2, "exit costs no turn");
}

#[test]
fn blitz_transfer_amount_option_popup_and_take_all() {
    // Joey 2026-12-09: an explicit, visible "Take amount…"
    // option for a stack opens a popup amount chooser.
    // Plain click/Enter is the fast path: whole stack at
    // once, no prompt.
    let (mut world, reg) = open_world("hhhhg");
    let turn = world.game_turn;
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Take amount"), "amount option visible for stack: {html}");
    assert!(html.contains("TAKE AMOUNT"), "footer amount option: {html}");
    assert!(!html.contains("id=\"tr-prompt\""), "popup not open yet: {html}");
    // Open the popup via the explicit option; no turn.
    let hit = click(&mut world, &reg, "#tr-amount-option");
    assert_eq!(hit, Some(SelectorHit::AmountOption));
    assert_eq!(world.game_turn, turn, "popup opening costs no turn");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Take amount: rock"), "popup title: {html}");
    assert!(html.contains("5 / 5"), "whole stack default: {html}");
    // Quick choice Half (floor: 2 of 5), then [+] to 3.
    click(&mut world, &reg, "#tr-prompt-half");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("2 / 5"), "half quick choice: {html}");
    click(&mut world, &reg, "#tr-prompt-plus");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("3 / 5"), "stepper raised to 3: {html}");
    assert!(html.contains("Take 3"), "confirm label names amount: {html}");
    // Cancel moves nothing, costs no turn, selection intact.
    click(&mut world, &reg, "#tr-prompt-cancel");
    assert_eq!(world.game_turn, turn, "cancel costs no turn");
    assert_eq!(world.tile_items([4, 8, 0]).map(|t| t.1), Some(5), "cancel moves nothing");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(!html.contains("id=\"tr-prompt\""), "popup closed after cancel: {html}");
    assert!(html.contains("Take amount"), "selection intact after cancel: {html}");
    // Reopen, type the amount with digits, confirm: exactly
    // 3 move, 3 turns, 2 remain.
    click(&mut world, &reg, "#tr-amount-option");
    world.apply_input(&reg, &key_input('3'));
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("3 / 5"), "typed amount: {html}");
    let hit = click(&mut world, &reg, "#tr-prompt-confirm");
    assert!(hit.is_some());
    assert_eq!(world.ui_state(), UiState::Pickup, "stays open after transfer");
    assert_eq!(world.game_turn, turn + 3, "a turn per unit");
    assert_eq!(world.tile_items([4, 8, 0]).map(|t| t.1), Some(2), "pile 5 -> 2");
    // TAKE ALL takes the rest of the pile.
    let hit = click(&mut world, &reg, "#tr-take-all");
    assert!(hit.is_some(), "take-all button hits");
    assert!(world.tile_stacks([4, 8, 0]).is_empty(), "pile emptied by take all");
    assert_eq!(world.game_turn, turn + 5, "take-all 2 units, 2 more turns");
    assert!(
        world.carried_items().iter().any(|&(_, n)| n == 8),
        "carried rock x3 -> x8: {:?}",
        world.carried_items()
    );
    // Plain click on a stack moves the WHOLE stack at once
    // (fast path, no popup): drop the carried rock x8 back.
    let turn = world.game_turn;
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("rock (8)"), "carried rock stack listed: {html}");
    // Left list alphabetical; find the rock row ordinal from
    // the document order (9x19mm, backpack, cracker, Glock,
    // hammer-less here, rock, screwdriver, t-shirt, book).
    let mut dropped = false;
    for ordinal in 0..12 {
        let sel = format!("#tr-row-left-{ordinal}");
        let html = blitz_menu::selector_html(&mut world, &reg);
        if !html.contains(&format!("id=\"tr-row-left-{ordinal}\"")) { break; }
        // Only click the rock row: check via a fresh doc is
        // overkill — the alphabetical position is fixed by
        // the parity-lab set (rock is 5th carried row).
        if ordinal == 4 {
            click(&mut world, &reg, &sel);
            dropped = true;
            break;
        }
    }
    assert!(dropped, "rock row clicked");
    assert_eq!(world.game_turn, turn + 8, "whole stack x8 dropped, turn per unit");
    assert_eq!(world.tile_items([4, 8, 0]).map(|t| t.1), Some(8), "whole stack on ground");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(!html.contains("id=\"tr-prompt\""), "plain transfer opens no popup: {html}");
}

#[test]
fn blitz_transfer_amount_capture_staging_opens_popup() {
    // Regression (2026-12-15): the "transfer-amount"
    // capture staging sent key inputs "a--", but 'a' as
    // the amount key was removed 2026-12-09 as an invented
    // binding (keyboard = CDDA only; amount is a mouse
    // button), so the popup never opened and the capture
    // was byte-identical to plain transfer. The staging
    // helper must open the popup through the mouse path
    // and lower the amount to 3 of 5.
    let (mut world, reg) =
        blitz_menu::open_transfer_amount_world(&defs_path(), &scene_path("parity_lab"))
            .expect("transfer-amount staging builds");
    assert_eq!(world.ui_state(), UiState::Pickup);
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("id=\"tr-prompt\""), "amount popup open: {html}");
    assert!(html.contains("Take amount: rock"), "popup title: {html}");
    assert!(html.contains("3 / 5"), "amount lowered to 3 of 5: {html}");
}

#[test]
fn blitz_transfer_amount_option_absent_for_single_and_drop_side() {
    // Single item selected: no amount option.
    let (mut world, reg) = open_world("hg");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(!html.contains("Take amount"), "no amount option for single: {html}");
    assert!(!html.contains("TAKE AMOUNT"), "no footer amount for single: {html}");
    // Drop side: carried rock x3 selected on the left panel
    // offers "Drop amount…"; popup drops exactly 2.
    let (mut world, reg) = open_world("d");
    assert_eq!(world.ui_state(), UiState::Drop);
    // Left list alphabetical: 9x19mm, backpack, cracker,
    // Glock, rock — click category focus to inventory then
    // move cursor to rock via keys (h focus, jjjj).
    for c in "hjjjj".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Drop amount"), "drop amount option: {html}");
    let turn = world.game_turn;
    let hit = click(&mut world, &reg, "#tr-amount-option");
    assert_eq!(hit, Some(SelectorHit::AmountOption));
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Drop amount: rock"), "drop popup title: {html}");
    assert!(html.contains("3 / 3"), "whole carried stack default: {html}");
    click(&mut world, &reg, "#tr-prompt-minus");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Drop 2"), "confirm label: {html}");
    click(&mut world, &reg, "#tr-prompt-confirm");
    assert_eq!(world.game_turn, turn + 2, "drop 2 costs 2 turns");
    assert_eq!(world.tile_items([8, 8, 0]).map(|t| t.1), Some(2), "2 rocks dropped");
    assert!(
        world.carried_items().iter().any(|&(_, n)| n == 1),
        "1 rock remains carried: {:?}",
        world.carried_items()
    );
}

#[test]
fn blitz_transfer_amount_over_capacity_refuses_popup_stays() {
    // Chosen amount that does not fit: refuse with message,
    // nothing moves, no turn, popup stays open so the
    // amount can come down.
    let (mut world, reg) = open_world("hhhhg");
    let view = world.ui_view(&reg);
    let rock_unit = view.ground_rows.iter().find(|r| r.name == "rock").unwrap().weight_g;
    let capacity = view.weight_capacity_g;
    let filler = world.tile_stacks([4, 8, 0])[0].0; // rock: weight filler
    while capacity - world.carried_weight_g(&reg) >= 3 * rock_unit {
        world.carried_add(filler);
    }
    assert!(capacity - world.carried_weight_g(&reg) >= 2 * rock_unit, "room for 2 rocks");
    let turn = world.game_turn;
    click(&mut world, &reg, "#tr-amount-option");
    // Default whole stack (5) does not fit.
    click(&mut world, &reg, "#tr-prompt-confirm");
    assert_eq!(world.game_turn, turn, "refusal costs no turn");
    assert_eq!(world.tile_items([4, 8, 0]).map(|t| t.1), Some(5), "refusal moves nothing");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("id=\"tr-prompt\""), "popup stays open after refusal: {html}");
    assert!(
        world.messages.iter().any(|m| m.text.contains("too big to carry")),
        "refusal named: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Lower to 2 (fits) and confirm.
    click(&mut world, &reg, "#tr-prompt-half");
    click(&mut world, &reg, "#tr-prompt-confirm");
    assert_eq!(world.game_turn, turn + 2, "2 rocks taken, 2 turns");
    assert_eq!(world.tile_items([4, 8, 0]).map(|t| t.1), Some(3), "pile 5 -> 3");
}

#[test]
fn blitz_transfer_category_cycle_and_capacity_refusal() {
    // Category arrows cycle the focused panel's filter.
    let (mut world, reg) = open_world("d");
    assert_eq!(world.ui_state(), UiState::Drop);
    let turn = world.game_turn;
    let hit = click(&mut world, &reg, "#tr-cat-left-next");
    assert!(hit.is_some(), "category arrow hits: {hit:?}");
    let html = blitz_menu::selector_html(&mut world, &reg);
    assert!(html.contains("Weapons"), "category cycled to Weapons: {html}");
    assert!(html.contains("Glock carry pistol"), "weapon shown");
    assert!(!html.contains("screwdriver"), "non-weapon filtered out");
    assert_eq!(world.game_turn, turn, "category cycling costs no turn");
    // Capacity refusal: fill the pack, click the hammer —
    // it stays on the ground, no turn, screen stays open.
    let (mut world, reg) = open_world("h");
    let capacity = world.ui_view(&reg).weight_capacity_g;
    let glock = world.carried_items()[0].0;
    while world.carried_weight_g(&reg) + 500 <= capacity {
        world.carried_add(glock);
    }
    world.apply_input(&reg, &key_input('g'));
    let turn = world.game_turn;
    let carried = world.carried_items().to_vec();
    click(&mut world, &reg, "#tr-row-right-0");
    assert_eq!(world.ui_state(), UiState::Pickup, "refusal stays open");
    assert_eq!(world.game_turn, turn, "refusal costs no turn");
    assert_eq!(world.carried_items(), carried.as_slice(), "refusal takes nothing");
    assert_eq!(world.tile_items([7, 8, 0]).map(|t| t.1), Some(1), "hammer stays");
}

#[test]
fn blitz_transfer_take_all_partial_fit_names_leftovers() {
    // TAKE ALL with room for only part of the pile: what
    // fits moves (partial stack included), the rest stays
    // and is named — no silent loss. Turn cost is the
    // largest quantity taken from one stack.
    let (mut world, reg) = open_world("hhhhg");
    assert_eq!(world.ui_state(), UiState::Pickup);
    let view = world.ui_view(&reg);
    let rock = view
        .ground_rows
        .iter()
        .find(|r| r.name == "rock")
        .expect("rock pile on the ground side");
    assert_eq!(rock.count, 5);
    let rock_unit = rock.weight_g;
    let capacity = view.weight_capacity_g;
    let filler = world.tile_stacks([4, 8, 0])[0].0; // rock: weight filler
    while capacity - world.carried_weight_g(&reg) >= 3 * rock_unit {
        world.carried_add(filler);
    }
    let remaining = capacity - world.carried_weight_g(&reg);
    assert!(
        remaining >= 2 * rock_unit,
        "room for exactly 2 of 5 rocks (remaining {remaining} g, rock {rock_unit} g)"
    );
    let rock_id = world.tile_stacks([4, 8, 0])[0].0;
    let carried_rocks = |w: &World| {
        w.carried_items()
            .iter()
            .find(|(id, _)| *id == rock_id)
            .map(|(_, n)| *n)
            .unwrap_or(0)
    };
    let rocks_before = carried_rocks(&world);
    let turn = world.game_turn;
    let hit = click(&mut world, &reg, "#tr-take-all");
    assert!(hit.is_some(), "take-all footer hits");
    assert_eq!(world.ui_state(), UiState::Pickup, "screen stays open");
    assert_eq!(carried_rocks(&world), rocks_before + 2, "2 of 5 rocks taken");
    assert_eq!(
        world.tile_stacks([4, 8, 0]),
        vec![(rock_id, 3)],
        "3 rocks left behind"
    );
    assert_eq!(world.game_turn, turn + 2, "turns = largest quantity taken");
    assert!(
        world
            .messages
            .iter()
            .any(|m| m.text.contains("Left behind") && m.text.contains("rock")),
        "leftover named in the log: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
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
    // M2 unified detail verbs: applicable only; verb
    // click executes (no separate ItemAction state).
    let (mut world, reg) = open_world("ijjjjjj");
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), UiState::Inventory);
    assert!(world.ui.uni_verbs_focused());
    let html = blitz_menu::inventory_html(&mut world, &reg);
    assert!(html.contains("t-shirt"), "detail item named");
    assert!(html.contains("Wear"), "wear verb listed");
    assert!(!html.contains("id=\"verb-read\""), "inapplicable verb not listed");
    let (x, y) = center(&html, "#verb-wear");
    let mut doc = blitz_menu::build_inventory_document(&mut world, &reg, W, H);
    let hit = blitz_menu::forward_inventory_click(&mut world, &reg, &mut doc, x, y, 0);
    assert_eq!(
        hit,
        Some(blitz_menu::InventoryHit::Verb(ItemVerb::Wear))
    );
    assert_eq!(world.ui_state(), UiState::Gameplay, "wear executed and closed");
}

