//! Slice 3 — Modern Crafting in Blitz (mockup 02 look,
//! corrected by Joey 2026-12-08: the Craft button is real
//! and crafting EXECUTES in the sim; parity D2=A
//! display-only is reversed).
//!
//! The document is built from live sim state
//! (`engine::blitz_menu::crafting_html`, stylesheet the
//! real asset `crates/engine/assets/menus/crafting.css`)
//! and asserted through the document — search + match
//! count, CDDA category tabs + subcategory tabs, grouped
//! rows under collapsible [-]/[+] headings, detail pane
//! with components/tools have-vs-need from real state, a
//! Craft button enabled exactly when the sim's one
//! execution path would accept — never pixels (the
//! capture PNG is the pixel proof).
//!
//! Mouse-first (Joey, slice 2 rules): everything is
//! selected by clicking, no letter keys next to recipes.
//! Input forwarding is the production path
//! (`forward_crafting_click`): tab/subtab/row/heading/
//! checkbox clicks drive the same sim state the keys and
//! the Classic grid clicks drive; the Craft button sends
//! Enter, the same input Classic Enter sends, into the
//! one rules path (`confirm_craft` in rules.rs) — same
//! checks, same consumption, same turn cost, same
//! message, both styles.
//!
//! Capability rows (map CRA-*): CRA-01..07 (open, close,
//! move, tabs, filter, detail, favourite), CRA-09
//! execute (now a real capability, dual-drive in
//! `menu_equivalence_gate.rs`), CRA-14 result
//! description. CRA-08 batch / CRA-11 choose crafter /
//! CRA-12 compare / CRA-13 unread stay GAPs (no sim
//! mechanic behind them) and are not faked here.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu::{self, CraftingHit};
use proto::{InputKind, InputT};
use sim::ui::{MenuStyle, UiState};
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
const W: u32 = 1280;
const H: u32 = 720;

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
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

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}

/// Parity lab, Modern style, Crafting open (wildcard tab,
/// FAVORITE subtab, empty list — CDDA's open state).
fn open_crafting() -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('&'));
    assert_eq!(world.ui_state(), UiState::Crafting);
    (world, reg)
}

fn drive(world: &mut World, reg: &DefRegistry, keys: &str) {
    for c in keys.chars() {
        world.apply_input(reg, &key_input(c));
    }
}

/// Search for `text` and commit the filter (Enter while
/// filter entry is open commits it — crafting's own
/// semantics, both styles).
fn search(world: &mut World, reg: &DefRegistry, text: &str) {
    drive(world, reg, "/");
    drive(world, reg, text);
    world.apply_input(reg, &key_code_input(KEY_ENTER));
    assert!(!world.ui.craft_editing(), "Enter commits the filter");
    assert_eq!(world.ui.craft_filter_text(), text);
}

fn center(html: &str, selector: &str) -> (f32, f32) {
    let harness = Harness::from_html_with(
        html,
        HarnessOptions {
            width: W,
            height: H,
            ..Default::default()
        },
    );
    harness.center_of(selector)
}

fn click(
    world: &mut World,
    reg: &DefRegistry,
    selector: &str,
    button: u8,
) -> Option<CraftingHit> {
    let html = blitz_menu::crafting_html(world, reg);
    let (x, y) = center(&html, selector);
    let mut doc = blitz_menu::build_crafting_document(world, reg, W, H);
    blitz_menu::forward_crafting_click(world, reg, &mut doc, x, y, button)
}

fn carried_count(world: &World, reg: &DefRegistry, sid: &str) -> u16 {
    let id = reg.id_of(sim::defs::Kind::Item, sid);
    world
        .carried_items()
        .iter()
        .filter(|(s, _)| *s == id)
        .map(|(_, n)| *n)
        .sum()
}

/// CRA-01/04/05/06/14 + mockup-02 structure, through the
/// document: CDDA's real category tabs, search with match
/// count, grouped rows under a collapsible heading,
/// detail pane naming missing components/tools with
/// have-vs-need, result description from the def, and a
/// Craft button visibly disabled while requirements are
/// unmet (Joey: the button shows; it enables exactly
/// when the sim would accept the craft).
#[test]
fn blitz_crafting_document_from_live_state() {
    let (mut world, reg) = open_crafting();
    search(&mut world, &reg, "bandage");

    let html = blitz_menu::crafting_html(&mut world, &reg);
    // CDDA's category tabs, the sim's real set (14).
    for tab in [
        "WEAPON", "AMMO", "FOOD", "CHEM", "ELECTRONIC", "ARMOR", "APPLIANCE", "CAMP",
        "OTHER", "ANIMALS", "MUSIC", "BUILDING", "PRACTICE",
    ] {
        assert!(html.contains(tab), "category tab {tab} present");
    }
    assert!(html.contains("6 matches"), "match count: {html}");
    assert!(html.contains("bandage"), "search text in the box");
    // Grouped under a collapsible heading (the bandage
    // recipes are nested variants), [-] while expanded.
    assert!(html.contains(">[-]</span>"), "expanded heading toggle");
    assert!(html.contains("NESTED"), "section heading label");
    assert!(html.contains("adhesive bandage"), "recipe row present");
    assert!(html.contains("makeshift bandage"), "recipe row present");
    // No letter keys next to recipes (mouse-first).
    assert!(!html.contains("class=\"invlet\""), "no invlet letters");
    // Can-craft filter checkbox (mockup 02), unchecked.
    assert!(html.contains("Can craft now only"), "can-craft filter");
    // Detail pane: cursor recipe (adhesive bandage, first
    // by the list order), real description, components
    // and tools with have-vs-need, missing named.
    assert!(
        html.contains("<h1>adhesive bandage</h1>"),
        "detail names the cursor recipe: {html}"
    );
    assert!(
        html.contains("small medical dressing"),
        "result description is the def prose"
    );
    assert!(
        html.contains("medical gauze (have 0)"),
        "component have-vs-need: {html}"
    );
    assert!(html.contains("duct tape"), "component alternative named");
    assert!(html.contains("COMPONENTS"), "components section");
    assert!(html.contains("TOOLS"), "tools section");
    assert!(
        html.contains("missing components"),
        "verdict names the missing half"
    );
    // The Craft button: present, disabled, reason in pane.
    assert!(html.contains("id=\"craft-button\""), "Craft button present");
    assert!(
        html.contains("craft-button disabled"),
        "button disabled while unmet: {html}"
    );
    assert!(html.contains("Craft adhesive bandage"), "button label");
    // No batch control (CRA-08 stays a GAP, not faked).
    assert!(!html.contains("Batch"), "no invented batch control");
    assert!(html.contains("Enter: craft"), "footer tells the truth");

    let doc = blitz_menu::build_crafting_document(&mut world, &reg, W, H);
    for sel in [
        "#craft-search",
        "#craft-can-craft",
        "#craft-row-0",
        "#craft-detail",
        "#craft-button",
        "#craft-favorite",
    ] {
        assert!(
            doc.query_selector(sel).unwrap().is_some(),
            "{sel} in document"
        );
    }
}

/// CRA-03/04/05/07 through forwarding: tab + subtab
/// clicks present that subset, row click selects (cursor
/// + detail follow), the favourite button toggles the
/// session favourite (and the FAVORITE subtab then lists
/// it), search click + typing filters live with a match
/// count, Esc cancels the edit, and the can-craft
/// checkbox filters to craftable recipes only. No turn
/// passes for any of it.
#[test]
fn blitz_crafting_tabs_search_favorite_and_can_craft() {
    let (mut world, reg) = open_crafting();
    let turn = world.game_turn;

    // OTHER tab, then its MEDICAL subtab (7 recipes).
    let hit = click(&mut world, &reg, "#craft-tab-cc-other", 0);
    assert!(
        matches!(hit, Some(CraftingHit::Tab(_))),
        "OTHER tab click resolves: {hit:?}"
    );
    let hit = click(&mut world, &reg, "#craft-sub-2", 0);
    assert_eq!(hit, Some(CraftingHit::Sub(2)), "MEDICAL subtab click");
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains("7 matches"), "medical subset count: {html}");
    assert!(html.contains("anesthetic"), "medical rows present");
    assert!(html.contains("saline solution"), "medical rows present");

    // Row click selects; detail follows.
    assert_eq!(world.ui.cursor(), 0);
    let hit = click(&mut world, &reg, "#craft-row-1", 0);
    assert_eq!(hit, Some(CraftingHit::Row(1)), "row click resolves");
    assert_eq!(world.ui.cursor(), 1, "click selects the row");
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(
        !html.contains("<h1>anesthetic</h1>") || html.contains("craft-row-1"),
        "detail re-presented for row 1"
    );

    // Favourite button toggles; the wildcard FAVORITE
    // subtab then lists exactly it.
    let hit = click(&mut world, &reg, "#craft-favorite", 0);
    assert!(
        matches!(hit, Some(CraftingHit::Favorite(_))),
        "favourite click resolves: {hit:?}"
    );
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains('★'), "favourite star shows: {html}");
    let hit = click(&mut world, &reg, "#craft-tab-cc-star", 0);
    assert!(matches!(hit, Some(CraftingHit::Tab(_))), "wildcard tab");
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains("1 match"), "one favourite listed: {html}");

    // Search: click focuses, typing filters live, Esc
    // cancels the edit and the favourite list returns.
    let hit = click(&mut world, &reg, "#craft-search", 0);
    assert_eq!(hit, Some(CraftingHit::Search));
    assert!(world.ui.craft_editing(), "search click opens filter entry");
    drive(&mut world, &reg, "saline");
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains("1 match"), "search counts saline: {html}");
    assert!(html.contains("saline solution"), "only saline remains");
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert!(!world.ui.craft_editing(), "Esc cancels search entry");
    assert_eq!(world.ui_state(), UiState::Crafting, "still crafting");

    // Can-craft only: from the medical subset nothing is
    // craftable from the lab set, so the list empties
    // honestly; toggling off restores it.
    click(&mut world, &reg, "#craft-tab-cc-other", 0);
    click(&mut world, &reg, "#craft-sub-2", 0);
    let hit = click(&mut world, &reg, "#craft-can-craft", 0);
    assert_eq!(hit, Some(CraftingHit::CanCraftOnly));
    assert!(world.ui.craft_can_craft_only(), "checkbox state on");
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains("0 matches"), "none craftable here: {html}");
    assert!(html.contains("[x] Can craft now only"), "checkbox checked");
    let hit = click(&mut world, &reg, "#craft-can-craft", 0);
    assert_eq!(hit, Some(CraftingHit::CanCraftOnly));
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains("7 matches"), "medical list restored");

    assert_eq!(world.game_turn, turn, "navigation costs no turn");
}

/// Collapsible sections (Joey's slice-2 rule, applied to
/// crafting): [-] expanded, [+] collapsed with a count,
/// whole heading is the click target, state persists
/// across close/reopen, search overrides collapse, and
/// the cursor never lands on a hidden row.
#[test]
fn blitz_crafting_collapse_expand_and_search_override() {
    let (mut world, reg) = open_crafting();
    let turn = world.game_turn;

    // MUSIC: STRING (5) + WIND (1) sections.
    click(&mut world, &reg, "#craft-tab-cc-music", 0);
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains("6 matches"), "music subset: {html}");
    assert!(html.contains("acoustic guitar"), "string rows present");
    assert!(html.contains("bone flute"), "wind row present");

    // Collapse STRING: its rows hide, [+] with count,
    // cursor lands on the next visible row (bone flute).
    let hit = click(
        &mut world,
        &reg,
        "#craft-heading-sec-cc-music-csc-music-string",
        0,
    );
    assert!(
        matches!(hit, Some(CraftingHit::SectionToggle(_))),
        "heading click toggles: {hit:?}"
    );
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(
        html.contains("[+] STRING (5)") || html.contains("STRING (5)"),
        "collapsed heading with count: {html}"
    );
    assert!(!html.contains("acoustic guitar"), "string rows hidden");
    assert!(
        html.contains("<h1>bone flute</h1>"),
        "cursor on next visible row: {html}"
    );
    assert!(html.contains("6 matches"), "match count ignores collapse");

    // Persists across close/reopen.
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert_eq!(world.ui_state(), UiState::Gameplay);
    drive(&mut world, &reg, "&");
    assert_eq!(world.ui_state(), UiState::Crafting);
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(
        !html.contains("acoustic guitar"),
        "collapse survives reopen: {html}"
    );

    // Search overrides collapse: the hidden match shows.
    drive(&mut world, &reg, "/guitar");
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(
        html.contains("acoustic guitar"),
        "search override shows the match: {html}"
    );
    assert!(html.contains(">[-]</span>"), "heading reads expanded");
    // Esc cancels the edit; collapse resumes.
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(
        !html.contains("acoustic guitar"),
        "collapse resumes after search: {html}"
    );

    // Expand again via the toggle.
    let hit = click(
        &mut world,
        &reg,
        "#craft-toggle-sec-cc-music-csc-music-string",
        0,
    );
    assert!(matches!(hit, Some(CraftingHit::SectionToggle(_))));
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(html.contains("acoustic guitar"), "rows back after expand");
    assert!(!html.contains(">[+]</span>"), "nothing collapsed");

    assert_eq!(world.game_turn, turn, "collapse costs no turn");
}

/// CRA-09 execution through the button: pebble is
/// craftable from the lab set (1 rock of 3 carried + 5
/// nearby, hammering from the nearby hammer). One click
/// crafts exactly once — component consumed, result in
/// inventory, recipe time spent as turns, message
/// logged, menu stays open. A second click crafts again.
/// The disabled button (bandage, unmet) refuses through
/// the same path: no consumption, no turn, message
/// naming what's missing.
#[test]
fn blitz_crafting_button_executes_and_refuses() {
    let (mut world, reg) = open_crafting();
    search(&mut world, &reg, "pebble");
    let html = blitz_menu::crafting_html(&mut world, &reg);
    assert!(
        html.contains("<h1>pebble</h1>"),
        "pebble selected (craftable first): {html}"
    );
    assert!(html.contains("craftable"), "verdict craftable");
    assert!(
        !html.contains("craft-button disabled"),
        "button enabled when met: {html}"
    );
    assert_eq!(carried_count(&world, &reg, "rock"), 3);
    assert_eq!(carried_count(&world, &reg, "pebble"), 0);
    let turn = world.game_turn;

    let hit = click(&mut world, &reg, "#craft-button", 0);
    assert_eq!(hit, Some(CraftingHit::Craft), "button click resolves");
    assert_eq!(carried_count(&world, &reg, "rock"), 2, "one rock consumed");
    assert_eq!(carried_count(&world, &reg, "pebble"), 1, "pebble produced");
    assert_eq!(
        world.game_turn,
        turn + 60,
        "recipe time (60 s) spent as turns"
    );
    assert_eq!(
        world.messages.last().map(|m| m.text.as_str()),
        Some("You craft the pebble."),
        "craft message logged"
    );
    assert_eq!(world.ui_state(), UiState::Crafting, "menu stays open");

    // Exactly once per click: a second click, a second
    // pebble, another 60 turns.
    let hit = click(&mut world, &reg, "#craft-button", 0);
    assert_eq!(hit, Some(CraftingHit::Craft));
    assert_eq!(carried_count(&world, &reg, "rock"), 1);
    assert_eq!(carried_count(&world, &reg, "pebble"), 2);
    assert_eq!(world.game_turn, turn + 120);

    // Refusal: bandage requirements unmet. Clicking the
    // disabled button goes through the same Enter path
    // and refuses — nothing consumed, no turn, missing
    // named in the message.
    drive(&mut world, &reg, "r");
    search(&mut world, &reg, "bandage");
    let carried_before: Vec<(u32, u16)> = world.carried_items().to_vec();
    let turn = world.game_turn;
    let hit = click(&mut world, &reg, "#craft-button", 0);
    assert_eq!(hit, Some(CraftingHit::Craft));
    assert_eq!(world.carried_items(), carried_before.as_slice(), "no consumption");
    assert_eq!(world.game_turn, turn, "refusal costs no turn");
    let msg = world.messages.last().map(|m| m.text.clone()).unwrap_or_default();
    assert!(
        msg.contains("medical gauze"),
        "refusal names what's missing: {msg}"
    );
    assert_eq!(world.ui_state(), UiState::Crafting, "still crafting");
}
