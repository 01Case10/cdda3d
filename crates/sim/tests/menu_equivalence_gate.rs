//! Menu-equivalence gate (plan
//! ~/workspace/your_files/menu-redesign-plan-2026-12-07.md §6,
//! REVISED 2026-12-07 — system-level equivalence, D6 DECIDED;
//! capability map
//! ~/workspace/your_files/menu-capability-map-2026-12-07.md).
//!
//! ONE suite is the gate. It folds in `menu_mockup_gate.rs`
//! (the 7 passing-mockup inventory tests, commit 9d85247 —
//! that file is deleted by slice 0) as its live shared-path
//! rows, and adds one `#[ignore]`d test per capability group
//! from the map. The gate is dual-drive equivalence plus
//! Modern-only grid assertions. It compares world effects and
//! capability outcomes between Classic and Modern, never
//! pixels, layout, or keystrokes: the two scripts for a
//! capability are allowed to differ — that is the point of
//! system-level equivalence. Classic is the parity oracle and
//! is never edited to match Modern.
//!
//! Conventions (see the map §1/§6.2):
//! - A live test drives a capability whose Classic and Modern
//!   scripts coincide (open, Esc, cursor move, Enter menu).
//! - An ignored test drives the Classic path (which must work
//!   today — if it does not, the capability is
//!   SIM-CLASSIC-MISSING and the test says so) and the Modern
//!   path from the map, and asserts (a) the shared capability
//!   outcome and (b) at least one Modern-distinct element from
//!   that menu's mockup (a tab row, a search box, a detail
//!   pane, a palette state, a "(Modern)" title — the 07
//!   inventory renderer marks its title "Inventory (Modern)",
//!   and later Modern renderers follow the same convention).
//!   (b) is what fails today: no Modern renderer exists for
//!   those menus yet. (a) passing while (b) fails is the
//!   failing-first evidence, not a pass.
//! - `#[ignore]`d tests name the slice that un-ignores them.
//!   Run them with `cargo test -p sim --test
//!   menu_equivalence_gate -- --ignored`.

use std::path::PathBuf;

use proto::{
    decode_message, encode_message, CraftRequirementKind, CraftRequirementsViewT, InputKind,
    InputT, MessageT, UiFrameT, UiMode, VideoRequestKind, VideoResolutionT, VideoStateT,
    WindowMode,
};
use sim::ui::{MenuId, MenuStyle};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
/// Numpad codes are `KEY_KEYPAD_0 + n` (ui-share input).
const KEY_KEYPAD_0: i32 = 0x1200;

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

fn enter_input() -> InputT {
    key_code_input(KEY_ENTER)
}

fn esc_input() -> InputT {
    key_code_input(KEY_ESCAPE)
}

fn build_lab(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}

/// Drive a char-key script and return the resulting grid rows.
fn drive(world: &mut World, reg: &DefRegistry, keys: &str) -> Vec<String> {
    for c in keys.chars() {
        world.apply_input(reg, &key_input(c));
    }
    world.ui_grid().row_strings()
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

fn contains(rows: &[String], token: &str) -> bool {
    rows.iter().any(|r| r.contains(token))
}

/// Display names of the pinned carried set (parity_lab
/// header; the same names both styles render).
const CARRIED_NAMES: [&str; 8] = [
    "Glock carry pistol",
    "9x19mm",
    "screwdriver",
    "cracker",
    "The Baker's Companion",
    "rock",
    "t-shirt",
    "backpack",
];

/// The cursor item: the row carrying the `>` selection
/// marker (Classic draws `"> {invlet} {name}"`, Modern
/// `"> {name}"` — no invlet letters, Joey 2026-12-08).
fn selected_name(rows: &[String]) -> Option<&'static str> {
    for row in rows {
        if row.contains('>') {
            for name in CARRIED_NAMES {
                if row.contains(name) {
                    return Some(name);
                }
            }
        }
    }
    None
}

/// Which of CDDA's item-action verb labels appear in the grid.
fn action_verbs_present(rows: &[String]) -> Vec<&'static str> {
    const LABELS: [&str; 9] = [
        "wield", "wear", "take off", "eat", "activate", "read", "disassemble", "throw", "drop",
    ];
    // Modern renders verb buttons capitalised ([Wear]);
    // the verb SET compared is the same either way.
    let lowered: Vec<String> = rows.iter().map(|r| r.to_ascii_lowercase()).collect();
    LABELS
        .into_iter()
        .filter(|label| contains(&lowered, label))
        .collect()
}

// ---------------------------------------------------------------------
// Dual-drive equivalence: Classic vs Modern, same script.
// ---------------------------------------------------------------------

#[test]
fn modern_opens_inventory_like_classic() {
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        let msgs = world.apply_input(&reg, &key_input('i'));
        let frames = ui_frames(&msgs);
        assert_eq!(frames.len(), 1, "{style:?}: 'i' must produce exactly one UiFrame");
        assert_eq!(
            frames[0].mode,
            UiMode::UiInput,
            "{style:?}: inventory frame must flip the mode to UiInput"
        );
        assert!(!has_delta(&msgs), "{style:?}: opening the UI is not a turn");
        assert_eq!(
            world.ui_state(),
            sim::ui::UiState::Inventory,
            "{style:?}: state must be Inventory"
        );
    }
    // Both grids carry the same pinned set.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let classic_rows = drive(&mut classic, &reg, "i");
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let modern_rows = drive(&mut modern, &reg, "i");
    for name in CARRIED_NAMES {
        assert!(contains(&classic_rows, name), "Classic grid carries {name}");
        assert!(contains(&modern_rows, name), "Modern grid carries {name}");
    }
}

#[test]
fn modern_cursor_moves_select_the_same_item() {
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let classic_rows = drive(&mut classic, &reg, "ij");
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let modern_rows = drive(&mut modern, &reg, "ij");
    assert_eq!(
        selected_name(&classic_rows),
        selected_name(&modern_rows),
        "after 'j' both styles select the same item"
    );
    assert_eq!(
        selected_name(&classic_rows),
        Some("9x19mm"),
        "'j' from the first row selects the second carried stack"
    );
    // And back up again.
    let classic_rows = drive(&mut classic, &reg, "k");
    let modern_rows = drive(&mut modern, &reg, "k");
    assert_eq!(
        selected_name(&classic_rows),
        selected_name(&modern_rows),
        "after 'k' both styles select the same item again"
    );
    assert_eq!(selected_name(&classic_rows), Some("Glock carry pistol"));
}

#[test]
fn modern_enter_opens_the_same_item_action_menu() {
    // Enter in Inventory is intercepted by the world
    // (rules.rs `open_action_menu`), so compare the
    // post-Enter grids from fresh builds per style.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "i");
    classic.apply_input(&reg, &enter_input());
    let classic_rows = classic.ui_grid().row_strings();
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    drive(&mut modern, &reg, "i");
    modern.apply_input(&reg, &enter_input());
    let modern_rows = modern.ui_grid().row_strings();
    assert_eq!(
        classic.ui_state(),
        sim::ui::UiState::ItemAction,
        "Classic Enter opens ItemAction"
    );
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::ItemAction,
        "Modern Enter opens ItemAction"
    );
    let classic_verbs = action_verbs_present(&classic_rows);
    let modern_verbs = action_verbs_present(&modern_rows);
    assert!(
        !classic_verbs.is_empty(),
        "Classic item-action menu lists verbs: {classic_rows:?}"
    );
    assert_eq!(
        classic_verbs, modern_verbs,
        "Modern lists exactly Classic's verbs for the Glock"
    );
}

#[test]
fn modern_esc_returns_to_gameplay_like_classic() {
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        drive(&mut world, &reg, "i");
        world.apply_input(&reg, &esc_input());
        assert_eq!(
            world.ui_state(),
            sim::ui::UiState::Gameplay,
            "{style:?}: Esc returns to Gameplay"
        );
        assert_eq!(
            world.ui.mode(),
            UiMode::MapInput,
            "{style:?}: mode returns to MapInput"
        );
    }
}

// ---------------------------------------------------------------------
// Modern-only grid assertions: the mockup's visible structure,
// on the real grid.
// ---------------------------------------------------------------------

#[test]
fn modern_inventory_grid_has_search_detail_and_worn_pane() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut world, &reg, "i");
    assert!(contains(&rows, "Inventory"), "title present");
    assert!(contains(&rows, "Modern"), "style marker present");
    assert!(contains(&rows, "Search"), "search/filter line present");
    assert!(contains(&rows, "Guns"), "category heading present");
    assert!(contains(&rows, "Items worn"), "worn pane present");
    // No invlet letters in Modern (Joey, 2026-12-08:
    // mouse navigation, click to select); Classic keeps
    // CDDA's invlets (asserted in the Classic test below).
    assert!(contains(&rows, "> Glock"), "cursor row, no invlet letter");
    assert!(!contains(&rows, "a Glock"), "no invlet 'a' in Modern");
    // Detail pane: the cursor item (Glock) with its real
    // fields — name, category, weight and volume from the
    // def's item summary, never an invented description.
    assert!(contains(&rows, "Glock carry pistol"), "detail pane names the cursor item");
    assert!(contains(&rows, "Weight"), "detail pane shows weight");
    assert!(contains(&rows, "Volume"), "detail pane shows volume");
    // Footer: the real keys.
    assert!(contains(&rows, "j/k"), "footer shows movement keys");
    assert!(contains(&rows, "Esc"), "footer shows Esc");
}

#[test]
fn modern_filter_narrows_the_list_and_clears() {
    // Filter semantics, as implemented (not as assumed):
    // '/' opens filter entry and typing filters LIVE on
    // the edit buffer (sel_ensure reads the buffer); Enter
    // does NOT commit it in Inventory — rules.rs
    // intercepts Enter first and opens the item-action
    // menu — and Esc cancels the edit, restoring the full
    // list. Both styles share this exactly, so the test
    // drives both and compares.
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        drive(&mut world, &reg, "i");
        world.apply_input(&reg, &key_input('/'));
        for c in "rock".chars() {
            world.apply_input(&reg, &key_input(c));
        }
        let rows = world.ui_grid().row_strings();
        assert!(contains(&rows, "rock"), "{style:?}: filtered list still shows rock x3");
        assert!(
            !contains(&rows, "screwdriver"),
            "{style:?}: filtered list hides screwdriver"
        );
        assert!(!contains(&rows, "Glock"), "{style:?}: filtered list hides the Glock");
        // Esc cancels the edit: the full list returns.
        world.apply_input(&reg, &esc_input());
        let rows = world.ui_grid().row_strings();
        assert_eq!(
            world.ui_state(),
            sim::ui::UiState::Inventory,
            "{style:?}: Esc from filter entry stays in Inventory"
        );
        assert!(contains(&rows, "screwdriver"), "{style:?}: cancelled filter restores screwdriver");
        assert!(contains(&rows, "Glock"), "{style:?}: cancelled filter restores the Glock");
        assert!(contains(&rows, "rock"), "{style:?}: cancelled filter restores rock");
    }
}

#[test]
fn classic_inventory_is_unchanged_by_the_modern_addition() {
    // The Classic renderer is the parity oracle: its grid
    // must still carry the parity pins (ui_parity_gate's
    // inventory rows, header and worn pane) with Modern
    // compiled in but unselected.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let rows = drive(&mut world, &reg, "i");
    assert!(contains(&rows, "Inventory"), "Classic title present");
    assert!(contains(&rows, "Weight (lbs):"), "Classic capacity header present");
    assert!(contains(&rows, "Items worn"), "Classic worn pane present");
    assert!(contains(&rows, "a Glock"), "Classic invlet row present");
    assert!(!contains(&rows, "Modern"), "Classic grid carries no Modern marker");
}

// ---------------------------------------------------------------------
// Slice-0 helpers for the ignored group tests.
// ---------------------------------------------------------------------

/// World snapshot for dual-drive comparison: carried stacks,
/// UI state, wielded item id. Turn count is read off
/// `has_delta` on the messages each drive returns; the message
/// log is compared through the grid, never through pixels.
fn snapshot(world: &World) -> (Vec<(u32, u16)>, sim::ui::UiState, Option<u32>) {
    (
        world.carried_items().to_vec(),
        world.ui_state(),
        world.wielded_item(),
    )
}

fn ctrl_k_input() -> InputT {
    // Ctrl+K: key 'k' with the ctrl modifier bit (ui-share
    // `Modifiers`, bit 1; `schema/cdda_ipc.fbs` Input.modifiers).
    // The sim never reads `modifiers` today — that is GAP
    // PAL-00, and this input is how the palette test drives it.
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = 'k' as i32;
    input.modifiers = 2;
    input.pressed = true;
    input
}

/// F4 (KEY_F1+3, ui-share input): the palette opener.
/// F4 has no action bound in any CDDA 0.I-1 default
/// keybinding context (Joey 2026-12-09).
fn f4_input() -> InputT {
    key_code_input(0x1101 + 3)
}

/// Click the centre of the first grid cell run containing
/// `token` (mouse path for footer buttons etc.).
fn click_text(world: &mut World, reg: &DefRegistry, token: &str) {
    let rows = world.ui_grid().row_strings();
    let layout = world.ui.layout();
    for (r, row) in rows.iter().enumerate() {
        if let Some(at) = row.find(token) {
            let mut input = InputT::default();
            input.kind = InputKind::MouseButton;
            input.mouse_x = (at + 1) as i32 * layout.cell_w as i32;
            input.mouse_y = r as i32 * layout.cell_h as i32 + layout.cell_h as i32 / 2;
            input.button = 0;
            input.pressed = true;
            world.apply_input(reg, &input);
            return;
        }
    }
    panic!("click_text: {token:?} not in grid: {rows:?}");
}

fn build_lab_ui_start(style: MenuStyle, start: &str) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    scene.ui_start = Some(start.to_string());
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}

// ---------------------------------------------------------------------
// Ignored group tests (one per capability group in the map).
// Each names the slice that un-ignores it. See the header for
// the (a)/(b) convention: (a) the shared capability outcome
// (must work today) and (b) one Modern-distinct element from
// that menu's mockup (fails today — no Modern renderer yet).
// ---------------------------------------------------------------------

/// INV-05: navigate by category. Classic `;` is NOT
/// implemented (declared I6); Classic navigates by headings
/// only. Modern navigates by tabs (mockup 01).
/// Un-ignored in slice 2 (Inventory, 01 look): the grid
/// fallback carries the tab row + search match count, and
/// the Blitz document gate (`blitz_inventory_doc`) proves
/// the same through the document.
#[test]
fn t_inv_tabs_navigate_categories() {
    // (a) Classic: the category headings are present.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let rows = drive(&mut classic, &reg, "i");
    assert!(contains(&rows, "Guns"), "Classic inventory groups under headings");
    // (b) Modern: a tab row exists, with the search match
    // count (INV-06).
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut modern, &reg, "i");
    assert!(
        contains(&rows, "[All]"),
        "Modern inventory has a tab row starting [All]: {rows:?}"
    );
    assert!(
        contains(&rows, "8 matches"),
        "search box shows the match count: {rows:?}"
    );
    // Tab cycles to Weapons: the Glock stays, the
    // screwdriver (Tools) leaves the list; no turn passes.
    let turn = modern.game_turn;
    modern.apply_input(&reg, &key_code_input(0x1003)); // KEY_TAB
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "[Weapons]"), "Tab selects Weapons: {rows:?}");
    assert!(contains(&rows, "Glock carry pistol"), "Weapons keeps the Glock");
    assert!(!contains(&rows, "screwdriver"), "Weapons hides Tools rows: {rows:?}");
    assert_eq!(modern.game_turn, turn, "tab switch is not a turn");
    // Search narrows within the tab and counts matches;
    // Esc cancels the edit (the recorded INV-07 finding:
    // Enter opens item-action, it never commits the filter).
    let rows = drive(&mut modern, &reg, "/glock");
    assert!(contains(&rows, "1 match"), "search counts one match: {rows:?}");
    modern.apply_input(&reg, &esc_input());
    let rows = modern.ui_grid().row_strings();
    assert!(
        contains(&rows, "[Weapons]"),
        "Esc cancels search, tab stays: {rows:?}"
    );
}

/// INV-09: read item detail. Modern detail pane shows prose
/// (mockup 01) — plumbing `Def.description` into the view.
/// Un-ignored in slice 2: description plumbed into
/// `UiItemRow`; the Blitz document gate proves the pane
/// through the document.
#[test]
fn t_inv_detail_pane_shows_description() {
    // (a) Classic: the cursor item is present in the grid.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let rows = drive(&mut classic, &reg, "i");
    assert!(contains(&rows, "Glock"), "Classic inventory carries the Glock");
    // (b) Modern: the detail pane labels its prose, and the
    // prose is the def's real description (glock_19 in
    // defs.json), not invented text.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut modern, &reg, "i");
    assert!(
        contains(&rows, "Description"),
        "Modern detail pane shows a Description field: {rows:?}"
    );
    assert!(
        contains(&rows, "9x19mm pistol of modest"),
        "detail prose is the def description: {rows:?}"
    );
    // Moving the cursor re-presents the detail pane.
    let rows = drive(&mut modern, &reg, "jjjjj");
    assert!(
        contains(&rows, "rock the size of a baseball"),
        "rock detail prose follows the cursor: {rows:?}"
    );
}

/// CRA-01..05, CRA-07: crafting opens, moves, tabs, filters,
/// favorites — via the Modern renderer (mockup 02).
/// Un-ignored in slice 3 (Crafting in Blitz + execution,
/// Joey 2026-12-08): the grid fallback carries title, tab
/// row, search match count and the can-craft checkbox, and
/// the Blitz document gate (`blitz_crafting_doc`) proves
/// the same through the document.
#[test]
fn t_cra_filter_favorite_tabs() {
    // (a) Classic: '&' opens Crafting, Tab cycles tabs, no turn.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let msgs = classic.apply_input(&reg, &key_input('&'));
    assert_eq!(classic.ui_state(), sim::ui::UiState::Crafting);
    assert!(!has_delta(&msgs), "opening crafting is not a turn");
    classic.apply_input(&reg, &key_code_input(0x1003)); // KEY_TAB
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "WEAPON"), "Classic Tab cycles to WEAPON");
    assert!(contains(&rows, "Primary skill:"), "Classic detail pane");
    // (b) Modern: title, tabs, search count, can-craft box.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let turn = modern.game_turn;
    let rows = drive(&mut modern, &reg, "&");
    assert!(
        contains(&rows, "Crafting (Modern)"),
        "Modern crafting marks its title (Modern): {rows:?}"
    );
    assert!(contains(&rows, "WEAPON"), "Modern category tabs: {rows:?}");
    assert!(contains(&rows, "Search"), "Modern search box: {rows:?}");
    assert!(
        contains(&rows, "Can craft now only"),
        "Modern can-craft filter: {rows:?}"
    );
    // Filter narrows across categories and counts matches;
    // Enter commits the filter (crafting semantics).
    let rows = drive(&mut modern, &reg, "/bandage");
    assert!(contains(&rows, "6 matches"), "live filter count: {rows:?}");
    modern.apply_input(&reg, &enter_input());
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "adhesive bandage"), "filtered rows: {rows:?}");
    // Favourite the cursor recipe with '*'; the star shows.
    let rows = drive(&mut modern, &reg, "*");
    assert!(
        contains(&rows, "[*] Favorite"),
        "favourite state shows: {rows:?}"
    );
    // Cursor moves; no turn for any navigation.
    let rows = drive(&mut modern, &reg, "j");
    assert!(contains(&rows, "> bandage"), "cursor moved: {rows:?}");
    assert_eq!(modern.game_turn, turn, "navigation is not a turn");
    // Esc closes back to Gameplay (CRA-02).
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
}

/// CRA-06, CRA-14: the Modern detail pane names missing
/// ingredients and shows the result description (mockup 02).
/// Un-ignored in slice 3. The Craft affordance is real
/// (Joey reversed D2=A display-only): unmet requirements
/// show it unavailable with the missing half named.
#[test]
fn t_cra_detail_names_missing_ingredients() {
    // (a) Classic: '&' opens Crafting and the cursor recipe's
    // detail pane renders.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let rows = drive(&mut classic, &reg, "&");
    assert_eq!(classic.ui_state(), sim::ui::UiState::Crafting);
    assert!(!rows.is_empty(), "Classic crafting renders a grid");
    // (b) Modern: the can-craft filter checkbox from mockup 02.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut modern, &reg, "&");
    assert!(
        contains(&rows, "Can craft now only"),
        "Modern crafting names its can-craft filter: {rows:?}"
    );
    // Detail: adhesive bandage, missing components named
    // with have-vs-need, result prose from the def, and
    // the Craft affordance unavailable for that reason.
    drive(&mut modern, &reg, "/bandage");
    modern.apply_input(&reg, &enter_input());
    let rows = modern.ui_grid().row_strings();
    assert!(
        contains(&rows, "medical gauze (have 0)"),
        "missing component named with have count: {rows:?}"
    );
    assert!(
        contains(&rows, "small medical dressing"),
        "result description is the def prose: {rows:?}"
    );
    assert!(
        contains(&rows, "missing components"),
        "verdict names the missing half: {rows:?}"
    );
    assert!(
        contains(&rows, "Craft: unavailable"),
        "Craft affordance unavailable while unmet: {rows:?}"
    );
}

/// CRA-09: execute a craft — a world-effect capability
/// since Joey reversed D2=A display-only (2026-12-08:
/// "it should show the crafting button. We should add
/// that to the sim"). Dual-drive: the same recipe via
/// Classic Enter and Modern Enter from identical state
/// must produce identical world effect — components
/// consumed, result produced, recipe time spent as
/// turns, same message. (The Modern Craft *button* leg
/// is proven in `blitz_crafting_doc`; it sends this same
/// Enter into the same rules path.) Refusal with unmet
/// requirements is proven in both styles too: nothing
/// consumed, no turn, missing named.
#[test]
fn t_cra_execute_craft_dual_drive() {
    let mut outcomes = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        let turn = world.game_turn;
        drive(&mut world, &reg, "&/pebble");
        world.apply_input(&reg, &enter_input()); // commit filter
        let msgs = world.apply_input(&reg, &enter_input()); // craft
        assert!(has_delta(&msgs), "{style:?}: crafting flushes a turn");
        assert_eq!(world.game_turn, turn + 60, "{style:?}: 60 s recipe time");
        assert_eq!(
            world.ui_state(),
            sim::ui::UiState::Crafting,
            "{style:?}: menu stays open after crafting"
        );
        outcomes.push((
            world.carried_items().to_vec(),
            world.messages.last().map(|m| m.text.clone()),
        ));
    }
    assert_eq!(
        outcomes[0], outcomes[1],
        "Classic and Modern crafting have identical world effect"
    );
    assert_eq!(
        outcomes[0].1.as_deref(),
        Some("You craft the pebble."),
        "craft message"
    );
    // Rock 3 -> 2 carried (consumed carried-first), pebble
    // produced into inventory.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &enter_input());
    let rock = reg.id_of(sim::defs::Kind::Item, "rock");
    let pebble = reg.id_of(sim::defs::Kind::Item, "pebble");
    let count = |id: u32| {
        world
            .carried_items()
            .iter()
            .filter(|(s, _)| *s == id)
            .map(|(_, n)| *n)
            .sum::<u16>()
    };
    assert_eq!(count(rock), 2, "one rock consumed");
    assert_eq!(count(pebble), 1, "one pebble produced");

    // Refusal, both styles: bandage requirements unmet.
    let mut refusals = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        let turn = world.game_turn;
        let carried = world.carried_items().to_vec();
        drive(&mut world, &reg, "&/bandage");
        world.apply_input(&reg, &enter_input()); // commit filter
        let msgs = world.apply_input(&reg, &enter_input()); // refuse
        assert!(!has_delta(&msgs), "{style:?}: refusal is not a turn");
        assert_eq!(world.game_turn, turn, "{style:?}: no time spent");
        assert_eq!(world.carried_items(), carried.as_slice(), "{style:?}: nothing consumed");
        refusals.push(world.messages.last().map(|m| m.text.clone()));
    }
    assert_eq!(refusals[0], refusals[1], "identical refusal message");
    assert!(
        refusals[0].as_deref().unwrap_or("").contains("medical gauze"),
        "refusal names what's missing: {:?}",
        refusals[0]
    );
}


/// Skill model + requirements menu (Joey 2026-12-08:
/// "We need to add the skill model. We need a menu for
/// when the skill requirements are not met, and when the
/// user does not have enough materials. You dont need a
/// deep simulation, just send over the wire requirements
/// met or not"). Dual-drive: a recipe whose materials
/// and tools are present but whose skill requirement
/// exceeds the player's level refuses identically in
/// Classic and Modern — nothing consumed, no turn,
/// message naming the skill shortfall. Modern also opens
/// the requirements menu; Classic keeps the message only
/// (same capability, presentation differs). Raising the
/// skill in fixture state makes the same recipe craft in
/// both styles with identical world effect.
/// Staging: a metal fileset is added to carried (fixture
/// inventory) so the FILE quality is met and skill is
/// the ONLY missing requirement; the screwdriver
/// component is in the lab carried set.
#[test]
fn t_cra_skill_gate_dual_drive() {
    let mut outcomes = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        assert_eq!(world.player_skill("fabrication"), 0, "baseline skill level");
        let file = reg.id_of(sim::defs::Kind::Item, "metal_file");
        assert_ne!(file, 0, "metal_file def exists");
        world.carried_add(file);
        drive(&mut world, &reg, "&/awl_steel_using_file");
        world.apply_input(&reg, &enter_input()); // commit filter
        let turn = world.game_turn;
        let carried = world.carried_items().to_vec();
        let cursor = world.ui.cursor();
        let msgs = world.apply_input(&reg, &enter_input()); // attempt: skill unmet
        assert!(!has_delta(&msgs), "{style:?}: skill refusal is not a turn");
        assert_eq!(world.game_turn, turn, "{style:?}: no time spent");
        assert_eq!(
            world.carried_items(),
            carried.as_slice(),
            "{style:?}: nothing consumed"
        );
        let msg = world
            .messages
            .last()
            .map(|m| m.text.clone())
            .unwrap_or_default();
        assert!(
            msg.contains("fabrication skill 0 / 1 required"),
            "{style:?}: refusal names the skill shortfall: {msg}"
        );
        // Modern opens the requirements menu over crafting;
        // Classic does not (message only). Esc in Modern
        // dismisses the menu, cursor intact, still crafting;
        // Esc in Classic leaves crafting (its own script).
        if style == MenuStyle::Modern {
            assert!(
                world.ui.craft_requirements_open(),
                "Modern attempt opens the requirements menu"
            );
            let rows = world.ui_grid().row_strings();
            assert!(
                contains(&rows, "Requirements not met"),
                "requirements menu title: {rows:?}"
            );
            assert!(
                contains(&rows, "fabrication 0 / 1 required"),
                "menu lists skill have-vs-required: {rows:?}"
            );
            world.apply_input(&reg, &esc_input());
            assert!(
                !world.ui.craft_requirements_open(),
                "Esc dismisses the requirements menu"
            );
            assert_eq!(
                world.ui_state(),
                sim::ui::UiState::Crafting,
                "dismiss returns to crafting"
            );
            assert_eq!(world.ui.cursor(), cursor, "cursor intact after dismiss");
        } else {
            assert!(
                !world.ui.craft_requirements_open(),
                "Classic keeps the refusal message only"
            );
            world.apply_input(&reg, &esc_input());
            assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);
            drive(&mut world, &reg, "&");
            assert_eq!(world.ui_state(), sim::ui::UiState::Crafting);
        }
        // Raising the skill makes the same recipe craftable.
        world.set_player_skill("fabrication", 1);
        assert_eq!(world.player_skill("fabrication"), 1);
        let msgs = world.apply_input(&reg, &enter_input()); // craft
        assert!(has_delta(&msgs), "{style:?}: craft flushes a turn");
        assert_eq!(world.game_turn, turn + 3000, "{style:?}: recipe time spent");
        outcomes.push((
            world.carried_items().to_vec(),
            world.messages.last().map(|m| m.text.clone()),
        ));
    }
    assert_eq!(
        outcomes[0], outcomes[1],
        "Classic and Modern skill-gated crafting have identical world effect"
    );
    assert_eq!(
        outcomes[0].1.as_deref(),
        Some("You craft the steel sewing awl."),
        "craft message after skill raised"
    );
}

/// The wire verdict (Joey: "just send over the wire
/// requirements met or not"): while Crafting is open the
/// sim publishes a CraftRequirementsView immediately
/// before its UiFrame — met/not for the cursor recipe
/// plus the missing entries (kind, label, have, need) —
/// so a peer with no sim state renders button state and
/// the requirements menu from the payload alone. The
/// payload round-trips through the proto codec.
#[test]
fn t_cra_requirements_wire_verdict() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    drive(&mut world, &reg, "&/bandage");
    let msgs = world.apply_input(&reg, &enter_input()); // commit filter
    let verdicts: Vec<&CraftRequirementsViewT> = msgs
        .iter()
        .filter_map(|m| match m {
            MessageT::CraftRequirementsView(v) => Some(&**v),
            _ => None,
        })
        .collect();
    assert_eq!(verdicts.len(), 1, "one verdict per crafting flush: {msgs:?}");
    // The verdict precedes its UiFrame (MenuView pairing rule).
    let vpos = msgs
        .iter()
        .position(|m| matches!(m, MessageT::CraftRequirementsView(_)))
        .unwrap();
    let fpos = msgs
        .iter()
        .position(|m| matches!(m, MessageT::UiFrame(_)))
        .unwrap();
    assert!(vpos < fpos, "verdict immediately before its UiFrame");
    let v = verdicts[0];
    assert_eq!(v.recipe_id.as_deref(), Some("adhesive_bandages"));
    assert_eq!(v.met, false, "bandage requirements unmet at baseline");
    assert_eq!(v.requirements_open, false, "menu not open until an attempt");
    let missing = v.missing.as_deref().unwrap_or(&[]);
    let skill = missing
        .iter()
        .find(|m| m.kind == CraftRequirementKind::Skill)
        .expect("skill missing entry on the wire");
    assert_eq!(skill.label.as_deref(), Some("firstaid"));
    assert_eq!((skill.have, skill.need), (0, 1), "skill have-vs-need");
    assert!(
        missing
            .iter()
            .any(|m| m.kind == CraftRequirementKind::Material
                && m.label.as_deref().unwrap_or("").contains("medical gauze")
                && m.have == 0
                && m.need == 1),
        "material missing entry with have/need: {missing:?}"
    );
    assert!(
        missing
            .iter()
            .any(|m| m.kind == CraftRequirementKind::Tool),
        "tool missing entry on the wire: {missing:?}"
    );
    // Round-trip through the codec: a peer decodes the
    // same verdict with no sim state.
    let bytes = encode_message(&MessageT::CraftRequirementsView(Box::new(v.clone())));
    match decode_message(&bytes).expect("verdict decodes") {
        MessageT::CraftRequirementsView(back) => assert_eq!(*back, *v),
        other => panic!("expected CraftRequirementsView, got {other:?}"),
    }
    // Attempting the craft opens the menu; the next verdict
    // says so. Met requirements publish met=true, no missing.
    let msgs = world.apply_input(&reg, &enter_input()); // attempt: opens menu
    let v = msgs
        .iter()
        .find_map(|m| match m {
            MessageT::CraftRequirementsView(v) => Some(&**v),
            _ => None,
        })
        .expect("verdict on attempt flush");
    assert_eq!(v.requirements_open, true, "attempt opens the menu");
    world.apply_input(&reg, &esc_input()); // dismiss menu
    drive(&mut world, &reg, "r/pebble");
    let msgs = world.apply_input(&reg, &enter_input()); // commit filter
    let v = msgs
        .iter()
        .find_map(|m| match m {
            MessageT::CraftRequirementsView(v) => Some(&**v),
            _ => None,
        })
        .expect("verdict for pebble");
    assert_eq!(v.met, true, "pebble requirements met at baseline");
    assert!(
        v.missing.as_deref().unwrap_or(&[]).is_empty(),
        "no missing entries when met"
    );
}

/// CRA-08: batch crafting (Classic-menus slice 2). CDDA
/// `b` CYCLE_BATCH toggles the batch list (1x..50x of the
/// selected recipe; crafting_gui.cpp). Classic is real:
/// the batch list/detail show the size and execution
/// scales components, result and time (linear — defs
/// carry no batch_time_factors, declared). Modern leg is
/// INTERIM by Joey's rule: `b` works through the shared
/// crafting state machine and execution scales, but no
/// Modern batch widget/label/payload exists yet (Modern
/// presentation not approved).
#[test]
fn t_cra_batch_control() {
    // (a) Classic: `b` opens the batch list on the
    // selected recipe; size shows in the detail and
    // execution scales.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "&/pebble");
    classic.apply_input(&reg, &enter_input()); // commit filter
    classic.apply_input(&reg, &key_input('b'));
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "1x pebble"), "batch list: {rows:?}");
    assert!(contains(&rows, "Batch: x1"), "detail size: {rows:?}");
    drive(&mut classic, &reg, "jj"); // batch x3
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "Batch: x3"), "detail x3: {rows:?}");
    let turn0 = classic.game_turn;
    let msgs = classic.apply_input(&reg, &enter_input()); // craft x3
    assert_eq!(classic.game_turn, turn0 + 180, "3 x 60s linear batch time");
    assert!(has_delta(&msgs), "batch craft advances the world");
    // (b) Modern INTERIM: same shared handler — `b` + size
    // keys + Enter execute a scaled batch, with no Modern
    // batch widget or label anywhere.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    drive(&mut modern, &reg, "&/pebble");
    modern.apply_input(&reg, &enter_input());
    let msgs = modern.apply_input(&reg, &key_input('b'));
    assert!(
        !format!("{msgs:?}").contains("Batch"),
        "no Modern batch payload (interim)"
    );
    let rows = modern.ui_grid().row_strings();
    assert!(
        !contains(&rows, "Batch"),
        "no Modern batch widget/label yet (interim): {rows:?}"
    );
    drive(&mut modern, &reg, "jj");
    let turn0 = modern.game_turn;
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.game_turn, turn0 + 180, "Modern batch executes scaled");
}

/// CHA-01..08: Character screen, 7 tabs, body-part HP,
/// stats/speed, armor/encumbrance, effects, close
/// (mockup 03 corrected to 7 tabs). Slice 4 adds the
/// shared Character state (was SIM-CLASSIC-MISSING: no
/// `@` state at all), the Classic grid screen, the
/// Modern grid fallback + Blitz document, and the
/// bounded trait/bionic/effect/proficiency/vitals/power
/// state models (Joey: "Anything the sim does not have
/// should be added"). Dual-drive: both styles open on
/// `@`, switch all 7 tabs, and read the same values;
/// Modern is distinct (title, collapsible sections, no
/// tab letters).
#[test]
fn t_cha_body_map_and_seven_tabs() {
    // (a) Classic: '@' opens Character, all 7 tabs with
    // CDDA tab keys, stats/HP values, Esc closes.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    classic.apply_input(&reg, &key_input('@'));
    assert_eq!(classic.ui_state(), sim::ui::UiState::Character);
    let rows = classic.ui_grid().row_strings();
    for tab in ["[w] Stats", "[e] Encumbrance", "[r] Skills", "[t] Traits", "[x] Bionics", "[c] Effects", "[v] Proficiencies"] {
        assert!(contains(&rows, tab), "Classic tab {tab}: {rows:?}");
    }
    assert!(contains(&rows, "Strength: 8"), "Classic stats value");
    assert!(contains(&rows, "100 / 100 HP"), "Classic body-part HP");
    // Switch every tab by its CDDA key; content follows.
    for (key, token) in [
        ('e', "Encumbrance (def range total)"),
        ('r', "fabrication: 0"),
        ('t', "No traits"),
        ('x', "No bionics installed"),
        ('c', "No active effects"),
        ('v', "No proficiencies known"),
        ('w', "Strength: 8"),
    ] {
        classic.apply_input(&reg, &key_input(key));
        let rows = classic.ui_grid().row_strings();
        assert!(contains(&rows, token), "Classic tab {key} shows {token}: {rows:?}");
    }
    classic.apply_input(&reg, &esc_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay, "Classic Esc closes");
    assert_eq!(classic.game_turn, turn, "Character costs no turn (Classic)");

    // (b) Modern: same state/values, Modern presentation.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    modern.set_player_skill("fabrication", 2);
    modern.apply_input(&reg, &key_input('@'));
    assert_eq!(modern.ui_state(), sim::ui::UiState::Character);
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "Character (Modern)"), "Modern title: {rows:?}");
    for tab in ["Stats", "Encumbrance", "Skills", "Traits", "Bionics", "Effects", "Proficiencies"] {
        assert!(contains(&rows, tab), "Modern tab {tab}");
    }
    assert!(!contains(&rows, "[w] Stats"), "no tab letters in Modern");
    assert!(contains(&rows, "[-] Attributes"), "collapsible sections in Modern");
    assert!(contains(&rows, "Strength: 8"), "same stats value as Classic");
    modern.apply_input(&reg, &key_input('r'));
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "fabrication: 2"), "skill level from skill model");
    assert!(contains(&rows, "cooking: 0"), "untrained zeroes shown");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay, "Modern Esc closes");
    assert_eq!(modern.game_turn, turn, "Character costs no turn (Modern)");
}

/// PAL-00..05: the command palette opens on F4 (no CDDA
/// action bound to F4 in any context; Joey 2026-12-09 —
/// slice 5's Ctrl+K removed) and its Eat entry runs
/// Consume. Ctrl+K is the plain `k` key again.
#[test]
fn t_pal_opens_and_eat_entry() {
    // (a) Classic: 'E' opens the Consume selector (crackers
    // are eligible in parity_lab).
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    classic.apply_input(&reg, &key_input('E'));
    assert_eq!(
        classic.ui_state(),
        sim::ui::UiState::VerbSelect,
        "Classic 'E' opens the Consume selector"
    );
    // (b) Modern: F4 opens the palette.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    modern.apply_input(&reg, &f4_input());
    let rows = modern.ui_grid().row_strings();
    assert!(
        contains(&rows, "Command palette"),
        "Modern F4 opens the command palette: {rows:?}"
    );
    // Esc closes, no turn.
    let turn = modern.game_turn;
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay, "palette Esc closes");
    assert_eq!(modern.game_turn, turn, "palette navigation costs no turn");
    // Dual-drive: palette Eat entry executes Consume exactly
    // as Classic 'E' + Enter does (same selector, same
    // execution, same turn cost, same carried result).
    classic.apply_input(&reg, &enter_input());
    let classic_carried = snapshot(&classic).0;
    let classic_turn = classic.game_turn;
    modern.apply_input(&reg, &f4_input());
    drive(&mut modern, &reg, "eat");
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "Eat"), "palette search filters to Eat: {rows:?}");
    modern.apply_input(&reg, &enter_input());
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::VerbSelect,
        "palette Eat opens the same Consume selector as 'E'"
    );
    modern.apply_input(&reg, &enter_input());
    assert_eq!(snapshot(&modern).0, classic_carried, "palette eat == Classic eat, carried");
    assert_eq!(modern.game_turn, classic_turn, "palette eat == Classic eat, turn cost");
    // Classic F4 does what CDDA does with an unbound key:
    // nothing — no palette, no move, no turn.
    let (mut classic2, reg) = build_lab(MenuStyle::Classic);
    let pos_before = classic2.player_pos();
    let turn_before = classic2.game_turn;
    classic2.apply_input(&reg, &f4_input());
    assert_ne!(classic2.ui_state(), sim::ui::UiState::Palette, "no palette in Classic");
    assert_eq!(classic2.player_pos(), pos_before, "Classic F4 does not move");
    assert_eq!(classic2.game_turn, turn_before, "Classic F4 costs no turn");
    // Ctrl+K no longer opens the palette in Modern either:
    // it is the plain `k` key (moves north, as in CDDA).
    let (mut modern2, reg) = build_lab(MenuStyle::Modern);
    let pos_before = modern2.player_pos();
    modern2.apply_input(&reg, &ctrl_k_input());
    assert_ne!(modern2.ui_state(), sim::ui::UiState::Palette, "Ctrl+K opens nothing");
    assert_ne!(modern2.player_pos(), pos_before, "Modern Ctrl+K is plain k (north)");
}

/// PIC-01..04, PIC-08, PIC-09: pickup opens, transfers,
/// take-all, shows weight/volume — via the Modern FO4-style
/// transfer screen (Joey 2026-12-08: copy Fallout 4's
/// interaction; replaces slice 5's mark-and-confirm Modern
/// leg — same world-effect assertions, new input script).
#[test]
fn t_pic_transfer_and_take_all() {
    // (a) Classic: step west onto the hammer tile ('h') and
    // 'g' opens Pickup over the tile's stacks (parity_lab
    // drive "hg" — the player's own tile (8,8) has no stacks).
    // Mark + Enter takes the hammer, one turn, menu closes.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let rows = drive(&mut classic, &reg, "hg");
    assert_eq!(classic.ui_state(), sim::ui::UiState::Pickup);
    assert!(contains(&rows, "[ ] hammer"), "Classic pickup lists the hammer");
    classic.apply_input(&reg, &key_input(' '));
    classic.apply_input(&reg, &enter_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    // (b) Modern: the transfer screen — MY INVENTORY left,
    // GROUND right, TAKE ALL footer, no search/marks.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut modern, &reg, "hg");
    let turn = modern.game_turn;
    assert!(contains(&rows, "MY INVENTORY"), "left panel: {rows:?}");
    assert!(contains(&rows, "GROUND"), "right panel: {rows:?}");
    assert!(contains(&rows, "TAKE ALL"), "FO4 footer: {rows:?}");
    assert!(contains(&rows, "hammer"), "ground pile listed");
    assert!(!contains(&rows, "Search"), "no search box on transfer");
    assert!(!contains(&rows, "[ ]"), "no mark checkboxes on transfer");
    // Enter transfers the highlighted ground item at once;
    // the screen STAYS OPEN (FO4), one turn for one unit.
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Pickup, "transfer stays open");
    assert_eq!(modern.game_turn, turn + 1, "one stack, one turn");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay, "Esc exits");
    assert_eq!(
        snapshot(&modern).0, snapshot(&classic).0,
        "Modern transfer pickup == Classic mark pickup"
    );
    // TAKE ALL (PIC-04's Modern home now): the rock pile
    // x5 in one action == Classic mark-all + quantity 5 +
    // confirm — same carried, same turn cost (5).
    let (mut classic2, reg) = build_lab(MenuStyle::Classic);
    drive(&mut classic2, &reg, "hhhhg,++++");
    classic2.apply_input(&reg, &enter_input());
    let (mut modern2, reg) = build_lab(MenuStyle::Modern);
    drive(&mut modern2, &reg, "hhhhg");
    let turn2 = modern2.game_turn;
    click_text(&mut modern2, &reg, "TAKE ALL");
    assert_eq!(modern2.ui_state(), sim::ui::UiState::Pickup, "take-all stays open");
    assert_eq!(modern2.game_turn, turn2 + 5, "take-all 5 units, 5 turns");
    assert!(modern2.tile_stacks([4, 8, 0]).is_empty(), "pile emptied");
    modern2.apply_input(&reg, &esc_input());
    assert_eq!(
        snapshot(&modern2).0, snapshot(&classic2).0,
        "Modern take-all == Classic mark-all quantity-5 confirm"
    );
    assert_eq!(modern2.game_turn, classic2.game_turn, "same turn cost");
}

/// PIC-05, DRO-05: quantity prompts. SIM-CLASSIC-MISSING
/// (parity P4/Dp2 — the sim selector has no count prompt);
/// mockup 06 shows `[ 3 / 12 ]`. Un-ignore in slice 5.
#[test]
fn t_pic_quantity_prompt() {
    // (a) Classic documents today's one-unit rule: walk four
    // west to the rock x5 tile (4,8), open Pickup, mark the
    // rock, Enter takes ONE unit per chosen stack
    // (`confirm_selector` / `pickup_from_stack`) — carried
    // rock x3 -> x4, pile 5 -> 4, one turn. Taking more than
    // one unit is exactly what the Modern prompt must add.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "hhhhg");
    classic.apply_input(&reg, &key_input(' '));
    classic.apply_input(&reg, &enter_input());
    let (carried, state, _) = snapshot(&classic);
    assert_eq!(state, sim::ui::UiState::Gameplay, "confirm closes the selector");
    assert!(
        carried.iter().any(|&(_, n)| n == 4),
        "Classic takes one unit of the rock stack (carried rock x3 -> x4): {carried:?}"
    );
    assert_eq!(
        classic.tile_items([4, 8, 0]).map(|t| t.1),
        Some(4),
        "the rock pile on (4,8) shrank 5 -> 4"
    );
    // (b) Modern: the explicit "Take amount..." option is
    // visible for the stack (Joey 2026-12-09) and clicking
    // it opens the popup amount chooser (whole stack
    // default; the invented `a` key was removed the same
    // day — keyboard matches CDDA). Plain
    // Enter is the fast path — whole stack, no popup —
    // proven in blitz_selectors_doc.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut modern, &reg, "hhhhg");
    assert!(contains(&rows, "GROUND"), "transfer screen: {rows:?}");
    assert!(contains(&rows, "TAKE AMOUNT"), "amount option visible: {rows:?}");
    let turn = modern.game_turn;
    click_text(&mut modern, &reg, "TAKE AMOUNT");
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "Take amount: rock"), "amount popup opens: {rows:?}");
    assert!(contains(&rows, "5 / 5"), "whole stack default: {rows:?}");
    assert_eq!(modern.game_turn, turn, "popup opening costs no turn");
    // Quantity 3 == three Classic one-unit confirms: carried
    // rock x3 -> x6, pile 5 -> 2, turn cost 3. The screen
    // stays open afterwards (FO4); Esc exits.
    drive(&mut modern, &reg, "--");
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "3 / 5"), "quantity prompt shows 3/5: {rows:?}");
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Pickup, "stays open");
    assert!(
        snapshot(&modern).0.iter().any(|&(_, n)| n == 6),
        "quantity 3 takes three units: {:?}",
        snapshot(&modern).0
    );
    assert_eq!(modern.tile_items([4, 8, 0]).map(|t| t.1), Some(2), "pile 5 -> 2");
    assert_eq!(modern.game_turn, turn + 3, "a turn per unit taken");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    // Quantity clamps to the stack count.
    let (mut modern2, reg) = build_lab(MenuStyle::Modern);
    drive(&mut modern2, &reg, "hhhhg");
    click_text(&mut modern2, &reg, "TAKE AMOUNT");
    drive(&mut modern2, &reg, "++++++++");
    let rows = modern2.ui_grid().row_strings();
    assert!(contains(&rows, "5 / 5"), "quantity clamps to stack count: {rows:?}");
    // Prompt Esc cancels back to the transfer screen.
    modern2.apply_input(&reg, &esc_input());
    assert_eq!(modern2.ui_state(), sim::ui::UiState::Pickup, "prompt Esc cancels");
    // Over-capacity refusal (PIC-07): fill the pack to
    // near capacity, then transferring refuses — screen
    // stays open, no turn, nothing taken.
    let (mut modern3, reg) = build_lab(MenuStyle::Modern);
    let capacity = modern3.ui_view(&reg).weight_capacity_g;
    let glock = modern3.carried_items()[0].0;
    while modern3.carried_weight_g(&reg) + 500 <= capacity {
        modern3.carried_add(glock);
    }
    drive(&mut modern3, &reg, "hg");
    let turn3 = modern3.game_turn;
    let carried3 = snapshot(&modern3).0;
    modern3.apply_input(&reg, &enter_input());
    assert_eq!(
        modern3.ui_state(),
        sim::ui::UiState::Pickup,
        "over-capacity transfer refuses and stays open"
    );
    assert_eq!(modern3.game_turn, turn3, "refusal costs no turn");
    assert_eq!(snapshot(&modern3).0, carried3, "refusal takes nothing");
}

/// DRO-02, DRO-04: drop-to-adjacent with a direction prompt.
/// Un-ignore in slice 5.
#[test]
fn t_dro_adjacent_destination() {
    // (a) Classic: 'D', Enter, direction 'l' drops the cursor
    // stack (the Glock) east; carried shrinks by one stack.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let before = snapshot(&classic).0.len();
    drive(&mut classic, &reg, "D");
    classic.apply_input(&reg, &enter_input());
    classic.apply_input(&reg, &key_input('l'));
    let (carried, state, _) = snapshot(&classic);
    assert_eq!(state, sim::ui::UiState::Gameplay);
    assert_eq!(carried.len(), before - 1, "one stack dropped adjacent: {carried:?}");
    // (b) Modern: 'D' picks the destination FIRST (the
    // direction prompt), then the transfer screen opens on
    // that tile — FO4 interaction, destination kept.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let modern_turn = modern.game_turn;
    drive(&mut modern, &reg, "D");
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::Gameplay,
        "Modern D arms the direction prompt first"
    );
    modern.apply_input(&reg, &key_input('l'));
    assert_eq!(modern.ui_state(), sim::ui::UiState::DropAdjacent);
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "MY INVENTORY"), "transfer left panel: {rows:?}");
    assert!(contains(&rows, "GROUND"), "transfer right panel: {rows:?}");
    assert!(!contains(&rows, "Search"), "no search box on transfer");
    // Dual-drive: transfer the same stack Classic dropped
    // (the Glock — fourth row of the flat alphabetical left
    // list: 9x19mm, backpack, cracker, Glock) to the same
    // tile at the same cost.
    drive(&mut modern, &reg, "jjj");
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::DropAdjacent, "stays open");
    assert_eq!(modern.game_turn, modern_turn + 1, "one stack, one turn");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(snapshot(&modern).0, snapshot(&classic).0, "Modern drop-adjacent == Classic");
    assert_eq!(
        modern.tile_items([9, 8, 0]).map(|t| t.1),
        classic.tile_items([9, 8, 0]).map(|t| t.1),
        "same landing tile east"
    );
}

/// VER-02..09, ACT-01/02/04: verbs via the detail-pane button
/// path (mockups 01/06) instead of only the Enter menu.
/// Un-ignore in slice 5 (button path); the Enter-menu path is
/// already LIVE in the folded rows.
#[test]
fn t_ver_detail_button_executes_wear() {
    // (a) Classic: 'i', six 'j's to the t-shirt, Enter opens
    // the item-action menu listing "wear".
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let rows = drive(&mut classic, &reg, "ijjjjjj");
    assert_eq!(selected_name(&rows), Some("t-shirt"));
    classic.apply_input(&reg, &enter_input());
    let rows = classic.ui_grid().row_strings();
    assert!(
        contains(&rows, "wear"),
        "Classic item-action menu lists wear for the t-shirt"
    );
    // (b) Modern: a [Wear] button exists on the detail pane.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut modern, &reg, "ijjjjjj");
    assert!(
        contains(&rows, "[Wear]"),
        "Modern detail pane has a [Wear] button: {rows:?}"
    );
    // Dual-drive: executing Wear from the Modern menu
    // (Enter opens the item-action menu, 'W' is its Wear
    // hotkey — the same path the [Wear] button forwards)
    // wears the t-shirt exactly as Classic does.
    classic.apply_input(&reg, &key_input('W'));
    let classic_carried = snapshot(&classic).0;
    let classic_turn = classic.game_turn;
    modern.apply_input(&reg, &enter_input());
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "[Wear]"), "Modern item-action lists [Wear]: {rows:?}");
    modern.apply_input(&reg, &key_input('W'));
    assert_eq!(snapshot(&modern).0, classic_carried, "Modern wear == Classic wear, carried");
    assert_eq!(modern.game_turn, classic_turn, "Modern wear == Classic wear, turn cost");
}

/// LOG-01..06: message log opens, scrolls, filters —
/// Modern search box over the same messages, same
/// predicate (incl. type: prefix), same coalescing.
/// Slice 6: un-ignored, dual-drive.
#[test]
fn t_log_filter_search() {
    // Both styles: pick up the hammer (a real message),
    // open the log, filter to "hammer".
    let mut results = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        drive(&mut world, &reg, "hg");
        world.apply_input(&reg, &enter_input());
        // Modern transfer stays open after Enter (FO4);
        // Classic selector closed. Esc either way.
        world.apply_input(&reg, &esc_input());
        let turn = world.game_turn;
        world.apply_input(&reg, &key_input('P'));
        assert_eq!(world.ui_state(), sim::ui::UiState::MessageLog, "{style:?} log opens");
        drive(&mut world, &reg, "/hammer");
        world.apply_input(&reg, &enter_input());
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "You pick up the hammer."),
            "{style:?} filtered log shows the pickup message: {rows:?}"
        );
        if style == MenuStyle::Modern {
            assert!(contains(&rows, "Search: hammer"), "Modern search box: {rows:?}");
            assert!(contains(&rows, "matches"), "Modern match count: {rows:?}");
        }
        assert_eq!(world.game_turn, turn, "{style:?} log navigation costs no turn");
        world.apply_input(&reg, &esc_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "{style:?} Esc closes log");
        results.push((world.carried_items().to_vec(), world.game_turn));
    }
    assert_eq!(results[0], results[1], "log dual-drive: same world, same turns");
}

/// LOK-01..06: look-around + extended description —
/// same tile facts both styles, Modern panel/buttons.
/// Slice 6: un-ignored, dual-drive.
#[test]
fn t_lok_extended_desc_tabs() {
    let mut grids = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        let turn = world.game_turn;
        // Walk to (5,5), look, cursor north onto f_table.
        let rows = drive(&mut world, &reg, "hhhkkk;k");
        assert_eq!(world.ui_state(), sim::ui::UiState::LookAround, "{style:?} look opens");
        assert!(contains(&rows, "table"), "{style:?} look panel names the table: {rows:?}");
        if style == MenuStyle::Modern {
            assert!(contains(&rows, "(Modern)"), "Modern look title: {rows:?}");
            assert!(contains(&rows, "[Extended description]"), "Modern buttons: {rows:?}");
            assert!(contains(&rows, "[Blind throw]"), "Modern blind throw: {rows:?}");
        }
        world.apply_input(&reg, &key_input('e'));
        assert_eq!(world.ui_state(), sim::ui::UiState::ExtendedDesc, "{style:?} extended desc");
        let rows = world.ui_grid().row_strings();
        if style == MenuStyle::Modern {
            assert!(contains(&rows, "Extended description (Modern)"), "{rows:?}");
            assert!(contains(&rows, "Furniture"), "plain tab names: {rows:?}");
            assert!(!contains(&rows, "[f] Furniture"), "no key letters in Modern tabs: {rows:?}");
        }
        // Tab switch + back + close, no turns anywhere.
        world.apply_input(&reg, &key_input('t'));
        world.apply_input(&reg, &esc_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::LookAround, "{style:?} Esc back to look");
        world.apply_input(&reg, &esc_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "{style:?} Esc closes look");
        assert_eq!(world.game_turn, turn + 6, "{style:?} only the walk cost turns");
        // Movement keys drive the look cursor: CDDA's set
        // (vi + diagonals, arrows, numpad KEYPAD_*
        // directions). WASD s/d are NOT CDDA movement and
        // must not move the cursor (asserted in
        // t_keyboard_matches_cdda). Each step lands on the
        // expected tile, no turns.
        drive(&mut world, &reg, ";");
        let start = world.ui.look_cursor();
        let steps: [(i32, i32, i32); 16] = [
            (KEY_KEYPAD_0 + 8, 0, -1), // numpad north
            (KEY_KEYPAD_0 + 9, 1, -1), // numpad north-east
            ('l' as i32, 1, 0),        // vi east
            ('j' as i32, 0, 1),        // vi south
            (KEY_KEYPAD_0 + 1, -1, 1), // numpad south-west
            (KEY_KEYPAD_0 + 4, -1, 0), // numpad west
            ('y' as i32, -1, -1),
            ('n' as i32, 1, 1),
            ('w' as i32, 0, -1),
            ('a' as i32, -1, 0),
            ('l' as i32, 1, 0),
            ('j' as i32, 0, 1),
            ('u' as i32, 1, -1),
            ('b' as i32, -1, 1),
            ('h' as i32, -1, 0),
            ('k' as i32, 0, -1),
        ];
        let mut expect = start;
        for (code, dx, dy) in steps {
            world.apply_input(&reg, &key_code_input(code));
            expect[0] += dx;
            expect[1] += dy;
            assert_eq!(
                world.ui.look_cursor(),
                expect,
                "{style:?} movement key {code:#x} moves look cursor"
            );
        }
        assert_eq!(world.game_turn, turn + 6, "{style:?} look movement costs no turn");
        world.apply_input(&reg, &esc_input());
        grids.push(world.carried_items().to_vec());
    }
    assert_eq!(grids[0], grids[1], "look dual-drive: same world");
}

/// LOK-08 blind throw (slice 6, was SIM-CLASSIC-MISSING):
/// `t` in Look opens the throw selector with the look
/// tile preset; confirming throws there directly — same
/// rule/turn/refusals as targeting, both styles.
#[test]
fn t_lok_blind_throw() {
    let mut results = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        let turn = world.game_turn;
        drive(&mut world, &reg, ";");
        world.apply_input(&reg, &key_input('t'));
        assert_eq!(
            world.ui_state(),
            sim::ui::UiState::VerbSelect,
            "{style:?} blind throw opens the throw selector"
        );
        assert_eq!(world.game_turn, turn, "{style:?} opening costs no turn");
        world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "{style:?} throw resolves");
        assert_eq!(world.game_turn, turn + 1, "{style:?} blind throw costs one turn");
        results.push((world.carried_items().to_vec(), world.tile_stacks([8, 8, 0])));
    }
    assert_eq!(results[0], results[1], "blind throw dual-drive: same item, same tile");
    // Cancel path: Esc from the selector, no throw, no turn.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let turn = world.game_turn;
    let carried = world.carried_items().to_vec();
    drive(&mut world, &reg, ";t");
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.carried_items(), carried.as_slice(), "cancelled blind throw keeps items");
    assert_eq!(world.game_turn, turn, "cancelled blind throw costs no turn");
}

/// WAI-01..04: wait / sleep pickers — clickable Modern
/// rows, same durations/turns. Slice 6: un-ignored.
#[test]
fn t_wai_sleep_picker() {
    let mut results = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        let turn = world.game_turn;
        world.apply_input(&reg, &key_input('$'));
        assert_eq!(world.ui_state(), sim::ui::UiState::WaitMenu, "{style:?} sleep picker");
        let rows = world.ui_grid().row_strings();
        if style == MenuStyle::Modern {
            assert!(contains(&rows, "(Modern)"), "Modern wait title: {rows:?}");
            assert!(contains(&rows, "Click a duration"), "Modern wait footer: {rows:?}");
        }
        // First entry (20 seconds) via Enter.
        world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "{style:?} sleep resolves");
        assert_eq!(world.game_turn, turn + 20, "{style:?} sleep advances 20s");
        results.push(world.game_turn);
    }
    assert_eq!(results[0], results[1], "wait dual-drive: same turns");
    // Wait (not sleep) hotkey path, Modern.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let turn = world.game_turn;
    drive(&mut world, &reg, "|2");
    assert_eq!(world.game_turn, turn + 60, "wait hotkey '2' = 1 minute");
}

/// TAR-01..05 + TAR-07: targeting confirms/refusals and
/// switch ammo/firing mode (slice 6 bounded sim support:
/// selected-ammo state + Single/Burst mode; gun defs
/// carry no mode data — named gap). TAR-06 aim landed
/// in Classic-menus slice 9 (aim.rs bounded dispersion;
/// aim display Classic-panel only, Modern document
/// unchanged — gated in classic_menus_gate). Un-ignored,
/// dual-drive.
#[test]
fn t_tar_fire_targeting_modern() {
    let mut results = Vec::new();
    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab(style);
        drive(&mut world, &reg, "w");
        world.apply_input(&reg, &key_input('j'));
        world.apply_input(&reg, &enter_input());
        assert!(world.wielded_item().is_some(), "{style:?} wields the Glock");
        world.apply_input(&reg, &key_input('f'));
        assert_eq!(world.ui_state(), sim::ui::UiState::Targeting, "{style:?} targeting opens");
        let rows = world.ui_grid().row_strings();
        if style == MenuStyle::Modern {
            assert!(contains(&rows, "(Modern)"), "Modern targeting title: {rows:?}");
            assert!(contains(&rows, "Weapon: Glock"), "Modern weapon line: {rows:?}");
            assert!(contains(&rows, "Mode: Single"), "Modern mode line: {rows:?}");
            assert!(contains(&rows, "[Switch ammo]"), "Modern ammo button: {rows:?}");
            assert!(!contains(&rows, "Steadiness"), "Modern: no aim display (slice 9 interim)");
        } else {
            assert!(contains(&rows, "Steadiness:"), "Classic aim panel: {rows:?}");
        }
        let turn = world.game_turn;
        // Movement keys move the targeting cursor too
        // (shared look-cursor path): numpad east/west and
        // vi `l`, back to the start tile, no turn. `d`
        // east was removed 2026-12-09 (not CDDA movement)
        // and must not aim; `s` is switch-mode (below).
        let start = world.ui.look_cursor();
        world.apply_input(&reg, &key_code_input(KEY_KEYPAD_0 + 6));
        assert_eq!(world.ui.look_cursor()[0], start[0] + 1, "{style:?} numpad east aims");
        world.apply_input(&reg, &key_code_input(KEY_KEYPAD_0 + 4));
        world.apply_input(&reg, &key_input('d'));
        assert_eq!(world.ui.look_cursor(), start, "{style:?} d does not aim");
        world.apply_input(&reg, &key_input('l'));
        assert_eq!(world.ui.look_cursor()[0], start[0] + 1, "{style:?} l east aims");
        world.apply_input(&reg, &key_input('h'));
        assert_eq!(world.ui.look_cursor(), start, "{style:?} cursor back at start");
        assert_eq!(world.game_turn, turn, "{style:?} aim movement costs no turn");
        // Switch ammo (one compatible stack: names it, no
        // turn), switch to burst (no turn), fire: 3 rounds.
        world.apply_input(&reg, &key_input('o'));
        world.apply_input(&reg, &key_input('s'));
        assert_eq!(world.game_turn, turn, "{style:?} switches cost no turn");
        if style == MenuStyle::Modern {
            let rows = world.ui_grid().row_strings();
            assert!(contains(&rows, "Mode: Burst (3)"), "burst shown: {rows:?}");
        }
        world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "{style:?} shot resolves");
        assert_eq!(world.game_turn, turn + 1, "{style:?} burst costs one turn");
        results.push(world.carried_items().to_vec());
    }
    assert_eq!(results[0], results[1], "targeting dual-drive: same ammo spent");
    // Single-shot baseline spends exactly one round.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    drive(&mut world, &reg, "w");
    world.apply_input(&reg, &key_input('j'));
    world.apply_input(&reg, &enter_input());
    let before: u16 = world.carried_items().iter().map(|&(_, n)| n).sum();
    drive(&mut world, &reg, "f");
    world.apply_input(&reg, &enter_input());
    let after: u16 = world.carried_items().iter().map(|&(_, n)| n).sum();
    assert_eq!(before - after, 1, "single shot spends one round");
}

/// MNU-01..05 Modern main menu (slice 6): same tabs and
/// entries, Settings reaches Options, display-only
/// entries stay display-only. Classic untouched.
#[test]
fn t_mnu_main_menu_modern() {
    let (mut world, reg) = build_lab_ui_start(MenuStyle::Modern, "main-menu");
    // First input republishes in Modern style.
    world.apply_input(&reg, &key_input('t'));
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "(Modern)"), "Modern main menu title: {rows:?}");
    assert!(contains(&rows, "Settings"), "tabs present: {rows:?}");
    assert!(contains(&rows, "New Game"), "tabs present: {rows:?}");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "Options"), "Settings entries: {rows:?}");
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::Options, "Settings > Options opens");
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::MainMenu, "Esc back to main menu");
    // Slice 10: New Game is functional; under global
    // Modern worldgen is interim Classic (no MenuView /
    // HudView publish), gated in classic_menus_gate.
    world.apply_input(&reg, &key_input('n'));
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGen, "New Game opens worldgen interim");
}

/// MNU-04: the Menu style control (mockup 05, slice 1).
/// Main Menu > Settings > Options > Interface. The
/// control is reachable in Classic too — a Classic user
/// must be able to switch to Modern. It flips the global
/// style, offers per-menu overrides, applies immediately,
/// and persists for the session. (The slice-0 version of
/// this test asserted the fresh main-menu grid contained
/// "Menu style"; that was written before the Options
/// state existed. The control lives one Enter deeper —
/// Settings tab > Options — so the test now drives that
/// path, map MNU-04's 2–3 steps, and asserts the toggle
/// behaviour the old assertion could not reach.)
#[test]
fn t_mnu_menu_style_control() {
    // (a) Classic: the main menu opens on its Settings tab
    // content (display-only list, no style control).
    let (classic, _reg) = build_lab_ui_start(MenuStyle::Classic, "main-menu");
    let rows = classic.ui_grid().row_strings();
    assert!(
        contains(&rows, "Settings"),
        "Classic main menu has a Settings tab: {rows:?}"
    );
    // (b) The Options screen, driven from Classic:
    // Settings tab ('t'), Enter on the Options entry.
    let (mut world, reg) = build_lab_ui_start(MenuStyle::Classic, "main-menu");
    world.apply_input(&reg, &key_input('t'));
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::Options,
        "Enter on Settings > Options opens the Options screen"
    );
    let rows = world.ui_grid().row_strings();
    for token in [
        "Options / Interface",
        "Menu style",
        "Modern",
        "Classic",
        "Per-menu override",
        "Inventory",
        "Crafting",
        "Character",
        "Applies immediately",
    ] {
        assert!(
            contains(&rows, token),
            "Options screen shows {token}: {rows:?}"
        );
    }
    // The override rows follow the global default while
    // no override is set.
    assert!(
        contains(&rows, "Inventory: Default (Classic)"),
        "Inventory override follows the global default: {rows:?}"
    );
    // (c) Toggle flips the global style immediately: the
    // cursor starts on the Modern radio.
    assert_eq!(world.ui.cursor(), 0, "Options cursor starts on the Modern radio");
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui.menu_style(),
        MenuStyle::Modern,
        "Enter on the Modern radio flips the global style"
    );
    let rows = world.ui_grid().row_strings();
    assert!(
        contains(&rows, "(*) Modern"),
        "Options marks the selected style: {rows:?}"
    );
    assert!(
        contains(&rows, "Inventory: Default (Modern)"),
        "Override rows track the flipped global: {rows:?}"
    );
    // (d) The current menu re-renders at the same row:
    // the cursor never moved across the toggle.
    assert_eq!(
        world.ui.cursor(),
        0,
        "toggle keeps the Options cursor row"
    );
    // Same guarantee for a menu opened in the other
    // style: Inventory keeps its cursor item across a
    // style flip (the control flips the same flag the
    // setter flips, so the flip is driven through the
    // setter here and re-rendered with `refresh_ui`).
    let (mut inv, reg) = build_lab(MenuStyle::Classic);
    drive(&mut inv, &reg, "i");
    drive(&mut inv, &reg, "jj");
    let before = selected_name(&inv.ui_grid().row_strings());
    assert!(
        before.is_some(),
        "cursor item selected: {:?}",
        inv.ui_grid().row_strings()
    );
    inv.ui.set_menu_style(MenuStyle::Modern);
    inv.refresh_ui(&reg);
    let rows = inv.ui_grid().row_strings();
    assert!(
        contains(&rows, "(Modern)"),
        "flipped Inventory renders Modern: {rows:?}"
    );
    assert_eq!(
        selected_name(&rows),
        before,
        "style flip keeps the cursor item"
    );
    // The per-menu override wins over the global: with
    // the global Modern, an Inventory override of Classic
    // renders Classic, and clearing it restores Modern.
    inv.ui
        .set_menu_override(MenuId::Inventory, Some(MenuStyle::Classic));
    inv.refresh_ui(&reg);
    let rows = inv.ui_grid().row_strings();
    assert!(
        !contains(&rows, "(Modern)"),
        "Inventory override Classic renders Classic: {rows:?}"
    );
    assert_eq!(
        selected_name(&rows),
        before,
        "override flip keeps the cursor item"
    );
    inv.ui.set_menu_override(MenuId::Inventory, None);
    inv.refresh_ui(&reg);
    assert!(
        contains(&inv.ui_grid().row_strings(), "(Modern)"),
        "clearing the override restores the global Modern"
    );
    // (e) The choice persists for the session: leave
    // Options, come back, it still holds.
    world.apply_input(&reg, &esc_input());
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::MainMenu,
        "Esc leaves Options for the main menu"
    );
    assert_eq!(
        world.ui.menu_style(),
        MenuStyle::Modern,
        "style survives leaving Options"
    );
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::Options,
        "Enter on Settings > Options re-opens Options"
    );
    assert!(
        contains(&world.ui_grid().row_strings(), "(*) Modern"),
        "style survives re-entering Options"
    );
    // The override row cycles Default -> Modern ->
    // Classic -> Default under Enter.
    world.apply_input(&reg, &key_input('j'));
    world.apply_input(&reg, &key_input('j'));
    assert_eq!(
        world.ui.cursor(),
        2,
        "j moves to the Inventory override row"
    );
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        Some(MenuStyle::Modern),
        "first Enter sets the Inventory override to Modern"
    );
    assert!(
        contains(&world.ui_grid().row_strings(), "Inventory: Modern"),
        "override row shows Modern"
    );
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        Some(MenuStyle::Classic),
        "second Enter sets the Inventory override to Classic"
    );
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        None,
        "third Enter clears the Inventory override back to Default"
    );
    assert!(
        contains(
            &world.ui_grid().row_strings(),
            "Inventory: Default (Modern)"
        ),
        "override row shows Default again"
    );
    // Opening another menu in between does not reset the
    // style either (same session, Gameplay world — `inv`
    // is still in Inventory from (d), so Esc out first).
    inv.ui.set_menu_style(MenuStyle::Modern);
    inv.refresh_ui(&reg);
    inv.apply_input(&reg, &esc_input());
    assert_eq!(
        inv.ui_state(),
        sim::ui::UiState::Gameplay,
        "Esc leaves Inventory for Gameplay"
    );
    drive(&mut inv, &reg, "i");
    assert!(
        contains(&inv.ui_grid().row_strings(), "(Modern)"),
        "Inventory opens Modern after the toggle"
    );
    inv.apply_input(&reg, &esc_input());
    drive(&mut inv, &reg, "P");
    assert_eq!(
        inv.ui_state(),
        sim::ui::UiState::MessageLog,
        "P opens the message log"
    );
    assert_eq!(
        inv.ui.menu_style(),
        MenuStyle::Modern,
        "style survives opening the message log"
    );
    // (f) Classic render is byte-identical before/after
    // toggling: the same scene, the same cursor, the same
    // grid — and identical to a fresh Classic world.
    let (mut classic_inv, reg) = build_lab(MenuStyle::Classic);
    drive(&mut classic_inv, &reg, "i");
    let r1 = classic_inv.ui_grid().row_strings();
    classic_inv.ui.set_menu_style(MenuStyle::Modern);
    classic_inv.refresh_ui(&reg);
    assert!(
        contains(&classic_inv.ui_grid().row_strings(), "(Modern)"),
        "toggle to Modern changes the grid"
    );
    classic_inv.ui.set_menu_style(MenuStyle::Classic);
    classic_inv.refresh_ui(&reg);
    let r2 = classic_inv.ui_grid().row_strings();
    assert_eq!(r1, r2, "Classic grid is identical after toggling away and back");
    let (mut fresh, reg) = build_lab(MenuStyle::Classic);
    drive(&mut fresh, &reg, "i");
    assert_eq!(
        r1,
        fresh.ui_grid().row_strings(),
        "toggled Classic grid matches a fresh Classic world"
    );
}

/// Video options slice 2 (plan
/// ~/workspace/your_files/video-options-plan-2026-12-14.md
/// §2.5/§3): the Video rows are present and cyclable in
/// BOTH styles from the one row model — grid labels and
/// MenuView rows agree (Classic/Modern row parity), a pick
/// emits VideoSettingsRequest without moving the displayed
/// value, and only the engine's VideoState echo updates
/// the rows. Before any echo the rows are disabled.
#[test]
fn t_video_options_rows_both_styles() {
    const KEY_LEFT: i32 = 0x1010;
    const KEY_RIGHT: i32 = 0x1011;
    fn video_state(mode: WindowMode, res: (u32, u32), refresh: u32) -> VideoStateT {
        let r = |w: u32, h: u32, hz: u32| {
            let mut res = VideoResolutionT::default();
            res.width = w;
            res.height = h;
            res.refresh_millihertz = hz;
            res
        };
        let mut state = VideoStateT::default();
        state.mode = mode;
        state.resolution = Some(Box::new(r(res.0, res.1, refresh)));
        state.resolutions = Some(vec![
            r(2560, 1440, 144_000),
            r(1920, 1080, 144_000),
            r(1280, 720, 60_000),
            r(800, 600, 60_000),
        ]);
        state.native_resolution = Some(Box::new(r(2560, 1440, 144_000)));
        state
    }
    fn requests(msgs: &[MessageT]) -> Vec<(WindowMode, (u32, u32))> {
        msgs.iter()
            .filter_map(|m| match m {
                MessageT::VideoSettingsRequest(req) => Some((
                    req.mode,
                    req.resolution
                        .as_ref()
                        .map(|r| (r.width, r.height))
                        .unwrap_or((0, 0)),
                )),
                _ => None,
            })
            .collect()
    }

    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab_ui_start(style, "main-menu");
        world.apply_input(&reg, &key_input('t'));
        world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Options, "{style:?}");

        // Before any echo: disabled rows, cycling emits
        // nothing.
        let rows = world.ui_grid().row_strings();
        assert!(contains(&rows, "Video"), "{style:?} Video heading: {rows:?}");
        assert!(
            contains(&rows, "Window mode: not available in this session"),
            "{style:?} disabled mode row: {rows:?}"
        );
        drive(&mut world, &reg, "jjjjj");
        assert_eq!(world.ui.cursor(), 5, "{style:?} cursor on Window mode");
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert!(requests(&msgs).is_empty(), "{style:?} no echo, no request");

        // The engine echo seeds the holder; rows show the
        // confirmed values in grid AND MenuView (parity).
        world.apply_video_state(&reg, &video_state(WindowMode::Windowed, (1280, 720), 60_000));
        let rows = world.ui_grid().row_strings();
        assert!(contains(&rows, "Window mode: Windowed"), "{style:?}: {rows:?}");
        assert!(contains(&rows, "Resolution: 1280x720"), "{style:?}: {rows:?}");
        let view = world.ui.options_menu_view();
        let view_rows = view.rows.expect("rows");
        assert_eq!(view_rows.len(), 7, "{style:?} seven rows");
        assert_eq!(view_rows[5].id.as_deref(), Some("video-mode"));
        assert_eq!(view_rows[6].id.as_deref(), Some("video-resolution"));
        for row in &view_rows[5..] {
            let label = row.label.as_deref().unwrap();
            assert!(
                contains(&rows, label),
                "{style:?} MenuView label {label:?} is on the grid: {rows:?}"
            );
        }
        assert_eq!(view_rows[5].checked_text.as_deref(), Some("Windowed"));
        assert_eq!(view_rows[6].checked_text.as_deref(), Some("1280x720"));

        // Right cycles the mode: request emitted, displayed
        // value unmoved until the echo.
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Borderless, (1280, 720))],
            "{style:?} mode pick requests Borderless at the current resolution"
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Window mode: Windowed"),
            "{style:?} unconfirmed pick is not displayed: {rows:?}"
        );

        // Echo Borderless: resolution row shows native and
        // refuses to cycle.
        world.apply_video_state(
            &reg,
            &video_state(WindowMode::Borderless, (1280, 720), 60_000),
        );
        let rows = world.ui_grid().row_strings();
        assert!(contains(&rows, "Window mode: Borderless"), "{style:?}: {rows:?}");
        assert!(
            contains(&rows, "Resolution: native 2560x1440"),
            "{style:?} borderless resolution row: {rows:?}"
        );
        drive(&mut world, &reg, "j");
        assert_eq!(world.ui.cursor(), 6, "{style:?} cursor on Resolution");
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert!(
            requests(&msgs).is_empty(),
            "{style:?} resolution row disabled in Borderless"
        );
        let msgs = world.apply_input(&reg, &enter_input());
        assert!(requests(&msgs).is_empty(), "{style:?} Enter also disabled there");

        // Back to Windowed via Left on the mode row, echo,
        // then cycle the resolution both ways + Enter.
        drive(&mut world, &reg, "k");
        let msgs = world.apply_input(&reg, &key_code_input(KEY_LEFT));
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Windowed, (1280, 720))],
            "{style:?} Left cycles Borderless back to Windowed"
        );
        world.apply_video_state(&reg, &video_state(WindowMode::Windowed, (1280, 720), 60_000));
        drive(&mut world, &reg, "j");
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Windowed, (800, 600))],
            "{style:?} Right steps down the descending list"
        );
        let msgs = world.apply_input(&reg, &key_code_input(KEY_LEFT));
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Windowed, (1920, 1080))],
            "{style:?} Left steps up the list"
        );
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Windowed, (800, 600))],
            "{style:?} Enter cycles forward like Right"
        );

        // Fullscreen echo shows the refresh (D3).
        world.apply_video_state(
            &reg,
            &video_state(WindowMode::Fullscreen, (1920, 1080), 144_000),
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Resolution: 1920x1080 @ 144 Hz"),
            "{style:?} fullscreen refresh in row: {rows:?}"
        );
    }
}

/// Video options slice 4 (D7=A): while the engine's echo
/// says an exclusive change is pending confirmation, BOTH
/// styles show the prompt with its countdown plus
/// Keep/Revert rows from the one row model (grid labels =
/// MenuView labels), the cursor focuses Keep, Enter
/// answers Keep and j+Enter answers Revert — each as a
/// VideoSettingsRequest kind, rows holding until the
/// resolving echo. Esc leaves Options without answering;
/// the rows are still there on return (the countdown is
/// the engine's, not the screen's).
#[test]
fn t_video_confirm_rows_both_styles() {
    fn video_state(mode: WindowMode, pending_ms: Option<u32>) -> VideoStateT {
        let r = |w: u32, h: u32, hz: u32| {
            let mut res = VideoResolutionT::default();
            res.width = w;
            res.height = h;
            res.refresh_millihertz = hz;
            res
        };
        let mut state = VideoStateT::default();
        state.mode = mode;
        state.resolution = Some(Box::new(r(1920, 1080, 144_000)));
        state.resolutions = Some(vec![
            r(2560, 1440, 144_000),
            r(1920, 1080, 144_000),
            r(1280, 720, 60_000),
        ]);
        state.native_resolution = Some(Box::new(r(2560, 1440, 144_000)));
        state.pending_confirm = pending_ms.is_some();
        state.confirm_remaining_ms = pending_ms.unwrap_or(0);
        state
    }
    fn request_kinds(msgs: &[MessageT]) -> Vec<VideoRequestKind> {
        msgs.iter()
            .filter_map(|m| match m {
                MessageT::VideoSettingsRequest(req) => Some(req.kind),
                _ => None,
            })
            .collect()
    }

    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab_ui_start(style, "main-menu");
        world.apply_input(&reg, &key_input('t'));
        world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Options, "{style:?}");
        world.apply_video_state(&reg, &video_state(WindowMode::Windowed, None));
        let rows = world.ui_grid().row_strings();
        assert!(
            !contains(&rows, "Keep this display mode?"),
            "{style:?} no confirm rows before pending: {rows:?}"
        );
        assert_eq!(world.ui.options_menu_view().rows.expect("rows").len(), 7);

        // Pending echo: prompt + countdown + Keep/Revert
        // in grid AND MenuView, cursor focused on Keep.
        world.apply_video_state(&reg, &video_state(WindowMode::Fullscreen, Some(15_000)));
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Keep this display mode? Reverts in 15 s"),
            "{style:?} prompt with countdown: {rows:?}"
        );
        assert!(contains(&rows, "Keep"), "{style:?} Keep row: {rows:?}");
        assert!(contains(&rows, "Revert"), "{style:?} Revert row: {rows:?}");
        let view = world.ui.options_menu_view();
        let view_rows = view.rows.expect("rows");
        assert_eq!(view_rows.len(), 9, "{style:?} nine rows while pending");
        assert_eq!(view_rows[7].id.as_deref(), Some("video-keep"));
        assert_eq!(view_rows[8].id.as_deref(), Some("video-revert"));
        for row in &view_rows[7..] {
            let label = row.label.as_deref().unwrap();
            assert!(
                contains(&rows, label),
                "{style:?} MenuView label {label:?} is on the grid: {rows:?}"
            );
        }
        assert_eq!(
            view_rows[7].detail.as_deref(),
            Some("Keep this display mode? Reverts in 15 s"),
            "{style:?} prompt rides the Keep detail"
        );
        assert_eq!(world.ui.cursor(), 7, "{style:?} cursor focuses Keep");

        // Countdown echo ticks the prompt down.
        world.apply_video_state(&reg, &video_state(WindowMode::Fullscreen, Some(9_000)));
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Reverts in 9 s"),
            "{style:?} countdown ticks: {rows:?}"
        );

        // Esc leaves without answering; returning shows
        // the confirm still pending.
        world.apply_input(&reg, &esc_input());
        assert_ne!(world.ui_state(), sim::ui::UiState::Options, "{style:?} Esc backs out");
        world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Options, "{style:?} back in Options");
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Keep this display mode? Reverts in 9 s"),
            "{style:?} confirm survives navigation: {rows:?}"
        );

        // Cursor to Keep (from wherever re-entry left it)
        // and Enter answers Keep; rows hold until echo.
        drive(&mut world, &reg, "jjjjjjj");
        assert_eq!(world.ui.cursor(), 7, "{style:?} cursor on Keep");
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            request_kinds(&msgs),
            vec![VideoRequestKind::Keep],
            "{style:?} Enter on Keep queues Keep"
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Keep this display mode?"),
            "{style:?} rows hold until the resolving echo: {rows:?}"
        );

        // Kept echo: rows gone, cursor back on Window mode.
        world.apply_video_state(&reg, &video_state(WindowMode::Fullscreen, None));
        let rows = world.ui_grid().row_strings();
        assert!(
            !contains(&rows, "Keep this display mode?"),
            "{style:?} confirm rows gone after Keep: {rows:?}"
        );
        assert_eq!(world.ui.options_menu_view().rows.expect("rows").len(), 7);
        assert_eq!(world.ui.cursor(), 5, "{style:?} cursor falls back to Window mode");

        // Pending again: j to Revert, Enter answers Revert.
        world.apply_video_state(&reg, &video_state(WindowMode::Fullscreen, Some(15_000)));
        assert_eq!(world.ui.cursor(), 7, "{style:?} Keep focused again");
        drive(&mut world, &reg, "j");
        assert_eq!(world.ui.cursor(), 8, "{style:?} cursor on Revert");
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            request_kinds(&msgs),
            vec![VideoRequestKind::Revert],
            "{style:?} Enter on Revert queues Revert"
        );

        // A video pick while pending still queues a Pick
        // (the engine implicitly reverts first).
        drive(&mut world, &reg, "kkk");
        assert_eq!(world.ui.cursor(), 5, "{style:?} cursor on Window mode");
        let msgs = world.apply_input(&reg, &key_code_input(0x1011)); // Right
        assert_eq!(
            request_kinds(&msgs),
            vec![VideoRequestKind::Pick],
            "{style:?} mode cycle while pending queues a Pick"
        );
    }
}

/// OVM-01/02/06: overmap opens, cursor travels, closes.
/// Un-ignored in Classic-menus slice 4: Classic `m`
/// (CDDA DEFAULTMODE "View map") opens the synthetic
/// scene-derived overmap (OVERMAP context: directions,
/// CENTER 0, notes/danger/toggles/search/destination —
/// classic_menus_gate drives the full key set).
/// INTERIM Modern leg, stated explicitly: the overmap
/// has no Modern renderer yet, so under global Modern it
/// renders the Classic glyph grid with no MenuView /
/// HudView publish. This asserts that interim behaviour,
/// NOT Modern equivalence; the Modern overmap slice
/// (engine sprite layer over the published sprite ids,
/// overmap.rs) must replace leg (b) with a real Modern
/// screen.
#[test]
fn t_ovm_open_and_cursor() {
    // (a) Classic: 'm' opens, cursor travels east and
    // centers back on the player with 0, Esc closes.
    // No turn anywhere.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    classic.apply_input(&reg, &key_input('m'));
    assert_eq!(
        classic.ui_state(),
        sim::ui::UiState::Overmap,
        "Classic 'm' opens the overmap"
    );
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "Overmap"), "overmap grid: {rows:?}");
    assert_eq!(classic.overmap_view(&reg).cursor, [0, 0, 0]);
    drive(&mut classic, &reg, "ll");
    assert_eq!(classic.overmap_view(&reg).cursor, [2, 0, 0], "cursor travels");
    drive(&mut classic, &reg, "0");
    assert_eq!(classic.overmap_view(&reg).cursor, [0, 0, 0], "CENTER on player");
    classic.apply_input(&reg, &esc_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(classic.game_turn, turn, "overmap is not a turn");

    // (b) Modern interim: same Classic grid, no publish.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let msgs = modern.apply_input(&reg, &key_input('m'));
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::Overmap,
        "Modern interim 'm' opens Classic-grid overmap"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
        "interim: no MenuView for overmap yet"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "interim: no HudView seating for overmap yet"
    );
    let rows = modern.ui_grid().row_strings();
    assert!(contains(&rows, "Overmap"), "interim grid: {rows:?}");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
}

/// ADV-01..03: advanced inventory opens, picks a source,
/// moves items. Un-ignored in Classic-menus slice 3:
/// Classic `/` (CDDA `advinv`) is a real two-pane screen
/// (ADVANCED_INVENTORY sources, Enter moves single).
/// INTERIM Modern leg, stated explicitly: advanced
/// inventory has no Modern renderer yet, so under global
/// Modern it renders the Classic grid with no MenuView /
/// HudView publish — the FO4 transfer screen remains
/// Modern's Pickup/Drop screen. This asserts that interim
/// behaviour, NOT Modern equivalence; the Modern advinv
/// slice must replace leg (b) with a real Modern screen.
#[test]
fn t_adv_two_pane_move() {
    // (a) Classic: '/' opens the two-pane screen, source
    // selection + Enter moves the west hammer into the
    // inventory pane in one turn.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    classic.apply_input(&reg, &key_input('/'));
    assert_eq!(
        classic.ui_state(),
        sim::ui::UiState::AdvancedInventory,
        "Classic '/' opens advanced inventory"
    );
    let rows = classic.ui_grid().row_strings();
    assert!(
        contains(&rows, "Advanced Inventory Manager"),
        "two-pane title: {rows:?}"
    );
    assert!(contains(&rows, "Inventory"), "left pane: {rows:?}");
    assert!(
        contains(&rows, "Directly below you"),
        "right pane: {rows:?}"
    );
    assert_eq!(classic.game_turn, turn, "opening is not a turn");
    // Focus right pane, select West (4), Enter moves the
    // hammer to the inventory pane.
    drive(&mut classic, &reg, "l4");
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "West"), "west source: {rows:?}");
    assert!(contains(&rows, "hammer"), "hammer row: {rows:?}");
    classic.apply_input(&reg, &enter_input());
    assert_eq!(classic.game_turn, turn + 1, "single move = one turn");
    assert!(
        classic.tile_stacks([7, 8, 0]).is_empty(),
        "hammer left the west tile"
    );
    let hammer = reg.id_of(sim::Kind::Item, "hammer");
    assert!(
        classic
            .carried_items()
            .iter()
            .any(|&(id, n)| id == hammer && n == 1),
        "hammer carried after advinv move"
    );
    classic.apply_input(&reg, &esc_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);

    // (b) Modern interim: same Classic grid, no publish;
    // the FO4 transfer screen is untouched (g still opens
    // the Pickup transfer state, not advinv).
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let msgs = modern.apply_input(&reg, &key_input('/'));
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::AdvancedInventory,
        "Modern interim '/' opens Classic-grid advinv"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
        "interim: no MenuView for advinv yet"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "interim: no HudView seating for advinv yet"
    );
    let rows = modern.ui_grid().row_strings();
    assert!(
        contains(&rows, "Advanced Inventory Manager"),
        "Modern interim advinv grid: {rows:?}"
    );
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    drive(&mut modern, &reg, "hg");
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::Pickup,
        "FO4 transfer remains Modern's pickup screen"
    );
}

/// MIS-01/02/09 (landed): missions (`M`), factions
/// (`#`) and diary (`)`) open real Classic screens over
/// bounded sim state (Classic-menus slice 5; list items
/// landed slice 1). INTERIM Modern leg, stated
/// explicitly: no Modern renderer/MenuView yet, so under
/// global Modern they render the Classic grid with no
/// HudView seating — this asserts that interim behaviour,
/// NOT Modern equivalence. Bionics/mutations/medical/
/// sort-armor landed in slice 6 and construction/zones
/// in slice 7 (`t_mis_stubs_open` below, now live).
#[test]
fn t_mis_missions_factions_diary_open() {
    // (a) Classic: M/#/) open their screens, no turn.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    for (opener, want, token) in [
        ('M', sim::ui::UiState::Missions, "Your missions"),
        ('#', sim::ui::UiState::Factions, "YOUR FACTION"),
        (')', sim::ui::UiState::Diary, "pages: 0"),
    ] {
        classic.apply_input(&reg, &key_input(opener));
        assert_eq!(classic.ui_state(), want, "Classic {opener}");
        let rows = classic.ui_grid().row_strings();
        assert!(contains(&rows, token), "Classic {opener}: {rows:?}");
        classic.apply_input(&reg, &esc_input());
        assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    }
    assert_eq!(classic.game_turn, turn, "info screens are not turns");
    // (b) Modern interim: same Classic grids, no publish.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    for (opener, want, token) in [
        ('M', sim::ui::UiState::Missions, "Your missions"),
        ('#', sim::ui::UiState::Factions, "YOUR FACTION"),
        (')', sim::ui::UiState::Diary, "pages: 0"),
    ] {
        let msgs = modern.apply_input(&reg, &key_input(opener));
        assert_eq!(modern.ui_state(), want, "Modern interim {opener}");
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
            "interim: no MenuView for {want:?} yet"
        );
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "interim: no HudView seating for {want:?} yet"
        );
        let rows = modern.ui_grid().row_strings();
        assert!(contains(&rows, token), "Modern interim {opener}: {rows:?}");
        modern.apply_input(&reg, &esc_input());
        assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    }
}

/// MIS-03..06 (landed): bionics (`p`), mutations
/// (`[`), medical (`N`), body status (`{`) and sort
/// armor (`+`) open real Classic screens over bounded
/// sim state (Classic-menus slice 6). INTERIM Modern
/// leg, stated explicitly: no Modern renderer/MenuView
/// yet, so under global Modern they render the Classic
/// grid with no HudView seating — this asserts that
/// interim behaviour, NOT Modern equivalence.
/// Construction/zones landed in slice 7
/// (`t_mis_stubs_open` below, now live).
#[test]
fn t_mis_bionics_mutations_medical_sort_armor_open() {
    // (a) Classic: p/[/N/{/+ open their screens, no turn.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    for (opener, want, token) in [
        ('p', sim::ui::UiState::Bionics, "Bionic Power:"),
        ('[', sim::ui::UiState::Mutations, "Mutations"),
        ('N', sim::ui::UiState::Medical, "HEALTH"),
        ('{', sim::ui::UiState::BodyStatus, "Body status"),
        ('+', sim::ui::UiState::SortArmor, "Sort Armor"),
    ] {
        classic.apply_input(&reg, &key_input(opener));
        assert_eq!(classic.ui_state(), want, "Classic {opener}");
        let rows = classic.ui_grid().row_strings();
        assert!(contains(&rows, token), "Classic {opener}: {rows:?}");
        classic.apply_input(&reg, &esc_input());
        assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    }
    assert_eq!(classic.game_turn, turn, "info screens are not turns");
    // (b) Modern interim: same Classic grids, no publish.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    for (opener, want, token) in [
        ('p', sim::ui::UiState::Bionics, "Bionic Power:"),
        ('[', sim::ui::UiState::Mutations, "Mutations"),
        ('N', sim::ui::UiState::Medical, "HEALTH"),
        ('{', sim::ui::UiState::BodyStatus, "Body status"),
        ('+', sim::ui::UiState::SortArmor, "Sort Armor"),
    ] {
        let msgs = modern.apply_input(&reg, &key_input(opener));
        assert_eq!(modern.ui_state(), want, "Modern interim {opener}");
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
            "interim: no MenuView for {want:?} yet"
        );
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "interim: no HudView seating for {want:?} yet"
        );
        let rows = modern.ui_grid().row_strings();
        assert!(contains(&rows, token), "Modern interim {opener}: {rows:?}");
        modern.apply_input(&reg, &esc_input());
        assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    }
}

/// MIS-07/08 (landed): construction (`*`) and zones
/// (`Y`) open real Classic screens over bounded sim
/// state (Classic-menus slice 7: construction.cpp
/// construction_menu over the imported corpus; game.cpp
/// zones_manager over real zone state). INTERIM Modern
/// leg, stated explicitly: no Modern renderer/MenuView
/// yet, so under global Modern they render the Classic
/// grid with no HudView seating — this asserts that
/// interim behaviour, NOT Modern equivalence.
#[test]
fn t_mis_stubs_open() {
    // (a) Classic: */Y open their screens, no turn.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    for (opener, want, token) in [
        ('*', sim::ui::UiState::Construction, "Construction"),
        ('Y', sim::ui::UiState::Zones, "Zones manager"),
    ] {
        classic.apply_input(&reg, &key_input(opener));
        assert_eq!(classic.ui_state(), want, "Classic {opener}");
        let rows = classic.ui_grid().row_strings();
        assert!(contains(&rows, token), "Classic {opener}: {rows:?}");
        classic.apply_input(&reg, &esc_input());
        assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    }
    assert_eq!(classic.game_turn, turn, "info screens are not turns");
    // (b) Modern interim: same Classic grids, no publish.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    for (opener, want, token) in [
        ('*', sim::ui::UiState::Construction, "Construction"),
        ('Y', sim::ui::UiState::Zones, "Zones manager"),
    ] {
        let msgs = modern.apply_input(&reg, &key_input(opener));
        assert_eq!(modern.ui_state(), want, "Modern interim {opener}");
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
            "interim: no MenuView for {want:?} yet"
        );
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "interim: no HudView seating for {want:?} yet"
        );
        let rows = modern.ui_grid().row_strings();
        assert!(contains(&rows, token), "Modern interim {opener}: {rows:?}");
        modern.apply_input(&reg, &esc_input());
        assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    }
}

/// HLP-01/02: searchable Help (keybinding list) and
/// in-game Options. Un-ignored in Classic-menus slice 1:
/// Classic Help is real (`?` = CDDA HELP_KEYBINDINGS,
/// `0` = DEFAULTMODE help; FILTER search), and Options
/// is reachable in-game (Enter action menu / palette)
/// with a Gameplay return. INTERIM Modern leg, stated
/// explicitly: Help has no Modern renderer/MenuView yet,
/// so under global Modern it renders the Classic grid
/// with no HudView seating — this asserts that interim
/// behaviour, NOT Modern equivalence. The Modern Help
/// slice must replace leg (b) with a real Modern screen.
#[test]
fn t_hlp_searchable_help() {
    // (a) Classic: '?' opens searchable Help; '/' filters.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    classic.apply_input(&reg, &key_input('?'));
    assert_eq!(classic.ui_state(), sim::ui::UiState::Help);
    let rows = drive(&mut classic, &reg, "/inventory");
    assert!(contains(&rows, "Open inventory"), "{rows:?}");
    assert!(!contains(&rows, "List all items"), "filtered: {rows:?}");
    classic.apply_input(&reg, &esc_input()); // clear filter
    classic.apply_input(&reg, &esc_input()); // close
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(classic.game_turn, turn, "help is not a turn");
    // (b) Modern interim: same Classic grid, no publish.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let msgs = modern.apply_input(&reg, &key_input('?'));
    assert_eq!(modern.ui_state(), sim::ui::UiState::Help);
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
        "interim: no MenuView for Help yet"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "interim: no HudView seating for Help yet"
    );
    let rows = modern.ui_grid().row_strings();
    assert!(
        contains(&rows, "Keybindings"),
        "Modern interim '?' opens Classic-grid Help: {rows:?}"
    );
}

/// Keyboard = CDDA exactly (Joey 2026-12-09): every
/// binding the menu slices invented is gone; the mouse
/// button for the same action remains. Removed keys are
/// no-ops in their menus (no state change, no turn).
#[test]
fn t_keyboard_matches_cdda() {
    // Look: s/d (WASD) do not move the cursor; j/l do.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    drive(&mut world, &reg, ";");
    let start = world.ui.look_cursor();
    let turn = world.game_turn;
    drive(&mut world, &reg, "sd");
    assert_eq!(world.ui.look_cursor(), start, "s/d do not move look cursor");
    drive(&mut world, &reg, "j");
    assert_ne!(world.ui.look_cursor(), start, "j still moves look cursor");
    assert_eq!(world.game_turn, turn, "look keys cost no turn");
    world.apply_input(&reg, &esc_input());

    // Transfer: a/r/z/q/e/h/l/Tab are no-ops (amount,
    // take-all, sort, category, panel, exit are mouse
    // buttons; Esc/Enter/j/k remain CDDA keys).
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut world, &reg, "hhhhg");
    assert!(contains(&rows, "[TAKE ALL]"), "footer buttons, no key letters: {rows:?}");
    assert!(!contains(&rows, "R) TAKE ALL"), "no FO4 key letters: {rows:?}");
    let turn = world.game_turn;
    let carried = world.carried_items().to_vec();
    for c in ['a', 'r', 'R', 'z', 'Z', 'q', 'e', 'h', 'l'] {
        world.apply_input(&reg, &key_input(c));
        assert_eq!(world.ui_state(), sim::ui::UiState::Pickup, "{c} is a no-op on transfer");
        assert_eq!(world.carried_items(), carried.as_slice(), "{c} moves nothing");
        assert_eq!(world.game_turn, turn, "{c} costs no turn");
    }
    let rows = world.ui_grid().row_strings();
    assert!(!contains(&rows, "Take amount: rock"), "a opens no amount popup: {rows:?}");
    // The mouse buttons still do every one of those actions.
    click_text(&mut world, &reg, "TAKE AMOUNT");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "Take amount: rock"), "amount button opens popup: {rows:?}");
    world.apply_input(&reg, &esc_input());
    click_text(&mut world, &reg, "[SORT]");
    click_text(&mut world, &reg, "[EXIT]");
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "EXIT button exits");

    // Inventory: ';' does not cycle tabs (Tab does).
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let rows = drive(&mut world, &reg, "i");
    world.apply_input(&reg, &key_input(';'));
    assert_eq!(world.ui_grid().row_strings(), rows, "';' does not cycle inventory tabs");
    world.apply_input(&reg, &key_code_input(0x1003)); // KEY_TAB
    assert_ne!(world.ui_grid().row_strings(), rows, "Tab still cycles inventory tabs");
}

// ---------------------------------------------------------------------
// Slice 9: right-click contextual dropdown (Modern only).
// The engine forwards the right-button press (button 2, UI
// coords = the dropdown anchor) and the terrain pick
// (PickResult = the tile); the sim opens the dropdown in
// Modern Gameplay and ignores both in Classic, exactly as
// Classic right-click behaved before.
// ---------------------------------------------------------------------

fn right_click_tile(world: &mut World, reg: &DefRegistry, tile: [i32; 3]) -> Vec<MessageT> {
    let mut input = InputT::default();
    input.kind = InputKind::MouseButton;
    input.mouse_x = 500;
    input.mouse_y = 300;
    input.button = 2;
    input.pressed = true;
    let mut msgs = world.apply_input(reg, &input);
    let mut pick = proto::PickResultT::default();
    pick.request_id = 99;
    pick.hit = true;
    pick.pos = Some(proto::Vec3iT { x: tile[0], y: tile[1], z: tile[2] });
    msgs.extend(world.apply_pick_result(reg, &pick));
    msgs
}

#[test]
fn t_ctx_valid_actions_and_classic_right_click() {
    use sim::ui::TileAction::*;
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    // Hammer pile adjacent west (7,8): look/pick up/drop/
    // bash/throw; no gun wielded (no Fire), floor carries a
    // bash_result in the sim's defs (Bash mirrors bash_tile).
    let acts = world.tile_actions(&reg, [7, 8, 0]);
    assert_eq!(acts, vec![Look, PickUp, Drop, Bash, ThrowAt], "hammer tile actions");
    // Empty floor north (8,7).
    let acts = world.tile_actions(&reg, [8, 7, 0]);
    assert_eq!(acts, vec![Look, Drop, Bash, ThrowAt], "empty floor actions");
    // Zombie outdoors (18,12): in throw range, not adjacent.
    let acts = world.tile_actions(&reg, [18, 12, 0]);
    assert_eq!(acts, vec![Look, ThrowAt], "creature tile actions");
    // Table (5,4) from beside it: examine + bash join.
    drive(&mut world, &reg, "hhhkkk");
    assert_eq!(world.player_pos(), Some([5, 5, 0]));
    let acts = world.tile_actions(&reg, [5, 4, 0]);
    assert_eq!(acts, vec![Look, Examine, Drop, Bash, ThrowAt], "table actions");
    // Closed door (8,10) from beside it: open + bash.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    drive(&mut world, &reg, "j");
    let acts = world.tile_actions(&reg, [8, 10, 0]);
    assert!(acts.contains(&Open), "door offers Open: {acts:?}");
    assert!(acts.contains(&Bash), "door offers Bash: {acts:?}");
    assert!(!acts.contains(&PickUp), "door has no pile: {acts:?}");
    assert!(!acts.contains(&Close), "closed door offers no Close: {acts:?}");

    // Modern right-click opens the dropdown, no turn; Esc
    // closes, no turn; click elsewhere closes, no turn.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let turn = world.game_turn;
    let msgs = right_click_tile(&mut world, &reg, [7, 8, 0]);
    assert_eq!(world.ui_state(), sim::ui::UiState::ContextMenu, "dropdown opens");
    assert!(!has_delta(&msgs), "opening is not a turn");
    assert_eq!(world.game_turn, turn);
    let rows = world.ui_grid().row_strings();
    for token in ["Look", "Pick up", "Drop", "Bash", "Throw at"] {
        assert!(contains(&rows, token), "grid mirror lists {token}: {rows:?}");
    }
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "Esc closes");
    assert_eq!(world.game_turn, turn, "Esc costs no turn");
    right_click_tile(&mut world, &reg, [7, 8, 0]);
    let mut click = InputT::default();
    click.kind = InputKind::MouseButton;
    click.mouse_x = 4;
    click.mouse_y = 4;
    click.button = 0;
    click.pressed = true;
    world.apply_input(&reg, &click);
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "click elsewhere closes");
    assert_eq!(world.game_turn, turn, "click elsewhere costs no turn");

    // Classic right-click: unchanged — no dropdown, no turn,
    // no messages that move the world.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    let msgs = right_click_tile(&mut world, &reg, [7, 8, 0]);
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "Classic: no dropdown");
    assert!(!has_delta(&msgs), "Classic right-click is not a turn");
    assert_eq!(world.game_turn, turn);
}

#[test]
fn t_ctx_dropdown_pickup_bash_look_throw() {
    // Pick up: Modern dropdown on the hammer pile opens the
    // transfer screen preset to that tile; Enter takes the
    // hammer in one turn. Classic `g` on the tile + Enter
    // takes it in the same one turn (the step onto the tile
    // is Classic's extra, named).
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    right_click_tile(&mut modern, &reg, [7, 8, 0]);
    click_text(&mut modern, &reg, "Pick up");
    assert_eq!(modern.ui_state(), sim::ui::UiState::DropAdjacent, "transfer preset opens");
    assert_eq!(modern.ui.transfer_target(), Some([7, 8, 0]), "preset to clicked tile");
    let turn = modern.game_turn;
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.game_turn, turn + 1, "Modern take costs one turn");
    assert!(modern.tile_stacks([7, 8, 0]).is_empty(), "hammer left the ground");
    let modern_carried = modern.carried_items().to_vec();

    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "hg");
    let turn = classic.game_turn;
    classic.apply_input(&reg, &enter_input());
    assert_eq!(classic.game_turn, turn + 1, "Classic pickup confirm costs one turn");
    assert!(classic.tile_stacks([7, 8, 0]).is_empty(), "Classic hammer left the ground");
    assert_eq!(classic.carried_items(), modern_carried.as_slice(), "same carried outcome");

    // Bash: dropdown Bash on the table == Classic `s`+dir.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    drive(&mut modern, &reg, "hhhkkk");
    let furn_before = modern.furniture_at([5, 4, 0]);
    assert!(furn_before.is_some_and(|f| f != 0), "table stands");
    right_click_tile(&mut modern, &reg, [5, 4, 0]);
    let turn = modern.game_turn;
    click_text(&mut modern, &reg, "Bash");
    assert_eq!(modern.game_turn, turn + 1, "dropdown bash costs one turn");
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay, "bash returns to gameplay");

    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "hhhkkk");
    let turn = classic.game_turn;
    drive(&mut classic, &reg, "sk");
    assert_eq!(classic.game_turn, turn + 1, "Classic smash costs one turn");
    assert_eq!(
        classic.furniture_at([5, 4, 0]),
        modern.furniture_at([5, 4, 0]),
        "same bash outcome"
    );

    // Look: dropdown Look lands the look cursor on the tile.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let turn = modern.game_turn;
    right_click_tile(&mut modern, &reg, [8, 10, 0]);
    click_text(&mut modern, &reg, "Look");
    assert_eq!(modern.ui_state(), sim::ui::UiState::LookAround);
    assert_eq!(modern.ui.look_cursor(), [8, 10, 0], "cursor on clicked tile");
    assert_eq!(modern.game_turn, turn, "look costs no turn");

    // Throw at: opens the throw selector preset to the tile
    // (blind-throw shape); Enter throws, one turn.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    right_click_tile(&mut modern, &reg, [7, 8, 0]);
    click_text(&mut modern, &reg, "Throw at");
    assert_eq!(modern.ui_state(), sim::ui::UiState::VerbSelect, "throw selector opens");
    assert_eq!(modern.ui.blind_throw_target(), Some([7, 8, 0]), "preset to clicked tile");
    let turn = modern.game_turn;
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay, "throw executed");
    assert_eq!(modern.game_turn, turn + 1, "throw costs one turn");

    // Keyboard inside the dropdown: j/k + Enter execute
    // (CDDA menu navigation); no invented bindings.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    right_click_tile(&mut modern, &reg, [7, 8, 0]);
    drive(&mut modern, &reg, "j");
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::DropAdjacent, "j+Enter picks Pick up");
}

// ---------------------------------------------------------------------
// Vehicle editing slice 5: vehicle-interact dual-drive rows.
// The Modern Blitz document replaces the slice-1 interim
// generic rows; Classic is the slice-3 exact screen. Keyboard
// is CDDA's in both styles (only mouse is added in Modern),
// so each row drives the IDENTICAL key script — lifted from
// veh_edit_slice2_gate / veh_edit_slice4_gate /
// veh_edit_shape_gate — in Classic and Modern and asserts the
// same world outcome, plus the Modern-distinct evidence: a
// published MenuView payload with menu_id "vehicle-interact"
// in Modern, and no MenuView at all in Classic.
// ---------------------------------------------------------------------

use sim::veh_edit::VehEditMode;

/// The slice-4 lot plus the parts the other verb gates need:
/// player (5,5), vehicle origin (6,5); frame+seat(labelled
/// "driver seat")+controls+halfboard (multi-variant, shape
/// gate) at mount [0,0,0], tank (gasoline `tank_charges`)
/// [-1,0,0], trunk (cargo rock:3 stick:1) [-2,0,0],
/// battery_car (battery 10) [0,1,0], turret_m249 (ammo
/// 556:10) [1,0,0], wheel hp 100/200 (damaged, slice-2
/// repair/remove) [1,-1,0]. Examine 'e' then 'l' opens
/// VehicleInteract at mount [0,0,0], frame selected.
fn veh_scene_text(extra_top: &str, tank_charges: i64) -> String {
    let row = "RRRRRRRRRRRR";
    let map = (0..12)
        .map(|_| format!("  \"{row}\","))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"
name = "menu_equivalence_veh"
seed = 1
time = "noon"
weather = "clear"
player = [5, 5, 0]
environment = true
{extra_top}
[z0]
legend = {{ "R" = "t_pavement" }}
map = [
{map}
]

[[spawn]]
type = "player"
pos = [5, 5, 0]
hp_frac = 255
facing = "NONE"

[[vehicle]]
id = 1
name = "gate car"
origin = [6, 5, 0]
face_deg = 0.0

[[vpart]]
vehicle = 1
type = "frame"
mount = [0, 0, 0]
hp_frac = 255
flags = 0

[[vpart]]
vehicle = 1
type = "seat"
mount = [0, 0, 0]
hp_frac = 255
flags = 0
label = "driver seat"

[[vpart]]
vehicle = 1
type = "controls"
mount = [0, 0, 0]
hp_frac = 255
flags = 0

[[vpart]]
vehicle = 1
type = "halfboard"
mount = [0, 0, 0]
hp_frac = 255
flags = 0

[[vpart]]
vehicle = 1
type = "tank"
mount = [-1, 0, 0]
hp_frac = 255
flags = 0
fuel_item = "gasoline"
fuel_charges = {tank_charges}

[[vpart]]
vehicle = 1
type = "trunk"
mount = [-2, 0, 0]
hp_frac = 255
flags = 0
cargo = ["rock:3", "stick:1"]

[[vpart]]
vehicle = 1
type = "battery_car"
mount = [0, 1, 0]
hp_frac = 255
flags = 0
fuel_item = "battery"
fuel_charges = 10

[[vpart]]
vehicle = 1
type = "turret_m249"
mount = [1, 0, 0]
hp_frac = 255
flags = 0
ammo_item = "556"
ammo_charges = 10

[[vpart]]
vehicle = 1
type = "wheel"
mount = [1, -1, 0]
hp = 100
flags = 0
"#
    )
}

fn veh_carried(items: &[(&str, u16)]) -> String {
    items
        .iter()
        .map(|(id, n)| format!("[[carried]]\ntype = \"{id}\"\ncount = {n}\n"))
        .collect()
}

/// One style's drive: every message the script produced is
/// kept, so the MenuView evidence covers the whole script,
/// not just the opening frame.
struct VehDriver {
    style: MenuStyle,
    reg: DefRegistry,
    world: World,
    msgs: Vec<MessageT>,
}

impl VehDriver {
    fn new(style: MenuStyle, extra_top: &str, tank_charges: i64) -> VehDriver {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene =
            Scene::parse(&veh_scene_text(extra_top, tank_charges)).expect("scene parses");
        let mut world = World::from_scene(&reg, &scene).expect("world builds");
        // Prime the Snapshot baseline (slice-2 gate): the
        // first flush_turn IS the Snapshot and would eat a
        // turn cost.
        let _ = world.snapshot(&reg);
        world.ui.set_menu_style(style);
        VehDriver { style, reg, world, msgs: Vec::new() }
    }
    fn key(&mut self, c: char) {
        self.key_code(c as i32);
    }
    fn key_code(&mut self, code: i32) {
        let msgs = self.world.apply_input(&self.reg, &key_code_input(code));
        self.msgs.extend(msgs);
    }
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(c);
        }
    }
    /// Examine east onto the frame mount (slice-2/4 open).
    fn open(&mut self) {
        self.key('e');
        self.key('l');
        assert_eq!(
            self.world.ui_state(),
            sim::ui::UiState::VehicleInteract,
            "{:?}: examine opens VehicleInteract",
            self.style
        );
        assert_eq!(
            self.world.veh_edit_session().expect("session").cursor_mount,
            [0, 0, 0],
            "{:?}: session opens at the examined mount",
            self.style
        );
    }
    fn mode(&self) -> VehEditMode {
        self.world.veh_edit_session().expect("session").mode
    }
    fn carried_count(&self, sid: &str) -> u16 {
        let id = self.reg.id_of(sim::defs::Kind::Item, sid);
        self.world
            .carried_items()
            .iter()
            .find(|(s, _)| *s == id)
            .map(|(_, n)| *n)
            .unwrap_or(0)
    }
    fn part(&self, sid: &str) -> Option<&sim::world::VehiclePartState> {
        let vid = self.reg.id_of(sim::defs::Kind::VehiclePart, sid);
        self.world.vehicles[0].parts.iter().find(|p| p.vpart == vid)
    }
    /// Move install-list cursor to candidate `sid`, Enter
    /// into Confirm (slice-2 gate helper).
    fn install_select(&mut self, sid: &str) {
        let view = self.world.veh_edit_view(&self.reg).expect("view");
        let idx = view
            .install_candidates
            .iter()
            .position(|c| c.string_id == sid)
            .unwrap_or_else(|| panic!("{:?}: candidate {sid} in list", self.style));
        for _ in 0..idx {
            self.key('j');
        }
        self.key_code(KEY_ENTER);
    }
}

/// The world outcome both styles must agree on exactly:
/// vehicle name, every part (def, mount, hp, variant, label,
/// contents), carried stacks, turn count, UI state.
fn veh_outcome(
    drv: &VehDriver,
) -> (
    String,
    Vec<(u32, [i32; 3], i32, String, Option<String>, sim::veh_edit::PartContents)>,
    Vec<(u32, u16)>,
    i64,
    sim::ui::UiState,
) {
    let vehicle = &drv.world.vehicles[0];
    (
        vehicle.name.clone(),
        vehicle
            .parts
            .iter()
            .map(|p| {
                (
                    p.vpart,
                    p.mount,
                    p.hp,
                    p.variant.clone(),
                    p.label.clone(),
                    p.contents.clone(),
                )
            })
            .collect(),
        drv.world.carried_items().to_vec(),
        drv.world.game_turn,
        drv.world.ui_state(),
    )
}

/// Modern-distinct evidence for the whole script: Modern
/// publishes the vehicle-interact MenuView payload; Classic
/// publishes no MenuView at all.
fn veh_menu_evidence(classic: &VehDriver, modern: &VehDriver) {
    assert!(
        modern.msgs.iter().any(|m| matches!(
            m,
            MessageT::MenuView(v) if v.menu_id.as_deref() == Some("vehicle-interact")
        )),
        "Modern publishes a vehicle-interact MenuView"
    );
    assert!(
        !classic
            .msgs
            .iter()
            .any(|m| matches!(m, MessageT::MenuView(_))),
        "Classic publishes no MenuView"
    );
}

/// Open/browse/rename/label/shape/cancel: examine opens both
/// styles, vi-key cursor moves, rename + label text entry
/// (slice-2 script), shape chooser cancel-revert then commit
/// on the multi-variant halfboard (shape-gate script), Esc
/// and 'q' both close. Navigation, text and shape cost no
/// turn in either style.
#[test]
fn t_veh_open_browse_rename_label_shape_cancel() {
    fn script(drv: &mut VehDriver) {
        let style = drv.style;
        drv.open();
        let t0 = drv.world.game_turn;
        // Browse: cursor to the tank mount and back, then
        // to the battery mount and back (slice-4 moves).
        drv.key('h');
        assert_eq!(
            drv.world.veh_edit_session().unwrap().cursor_mount,
            [-1, 0, 0],
            "{style:?}: 'h' to the tank mount"
        );
        drv.key('l');
        drv.key('j');
        assert_eq!(
            drv.world.veh_edit_session().unwrap().cursor_mount,
            [0, 1, 0],
            "{style:?}: 'j' to the battery mount"
        );
        drv.key('k');
        assert_eq!(
            drv.world.veh_edit_session().unwrap().cursor_mount,
            [0, 0, 0],
            "{style:?}: back at the frame mount"
        );
        // Rename via text entry (slice-2 script).
        drv.key('e');
        assert_eq!(drv.mode(), VehEditMode::TextEntry, "{style:?}");
        drv.type_text("Rig");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(drv.world.vehicles[0].name, "Rig", "{style:?}");
        // Label the seat: '.' scrolls selection frame ->
        // seat, 'a' seeds the existing label, append '!'.
        drv.key('.');
        drv.key('a');
        assert_eq!(drv.mode(), VehEditMode::TextEntry, "{style:?}");
        drv.key('!');
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(
            drv.part("seat").unwrap().label.as_deref(),
            Some("driver seat!"),
            "{style:?}"
        );
        // Shape on the halfboard: '.' x2 seat -> controls
        // -> halfboard. Cancel reverts, then commit sticks
        // (shape-gate script).
        drv.key('.');
        drv.key('.');
        assert_eq!(
            drv.part("halfboard").unwrap().variant,
            "horizontal",
            "{style:?}: unseeded halfboard takes the default variant"
        );
        drv.key('p');
        assert_eq!(drv.mode(), VehEditMode::ShapeList, "{style:?}");
        drv.key('j');
        drv.key_code(KEY_ESCAPE);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(
            drv.part("halfboard").unwrap().variant,
            "horizontal",
            "{style:?}: shape cancel reverts"
        );
        drv.key('p');
        assert_eq!(drv.mode(), VehEditMode::ShapeList, "{style:?}");
        drv.key('j');
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_ne!(
            drv.part("halfboard").unwrap().variant,
            "horizontal",
            "{style:?}: shape commit changes the variant"
        );
        assert_eq!(
            drv.world.game_turn, t0,
            "{style:?}: navigation/text/shape cost no turn"
        );
        // Esc closes; reopen and 'q' (Back) closes too.
        drv.key_code(KEY_ESCAPE);
        assert_eq!(
            drv.world.ui_state(),
            sim::ui::UiState::Gameplay,
            "{style:?}: Esc closes to Gameplay"
        );
        drv.open();
        drv.key('q');
        assert_eq!(
            drv.world.ui_state(),
            sim::ui::UiState::Gameplay,
            "{style:?}: 'q' closes to Gameplay"
        );
        assert_eq!(drv.world.game_turn, t0, "{style:?}: still no turn spent");
    }
    let mut classic = VehDriver::new(MenuStyle::Classic, "", 100);
    script(&mut classic);
    let mut modern = VehDriver::new(MenuStyle::Modern, "", 100);
    script(&mut modern);
    assert_eq!(
        veh_outcome(&classic),
        veh_outcome(&modern),
        "identical open/browse/rename/label/shape outcome both styles"
    );
    veh_menu_evidence(&classic, &modern);
}

/// Install/remove/repair with confirm + cancel: install a
/// headlight from the carried item through the filter script
/// (slice-2), opening the confirm and Esc-cancelling first
/// (nothing consumed, no turn), then confirming for real;
/// repair the damaged wheel (slice-2 scaled cost), then
/// remove it (item returns). Identical part counts, hp,
/// carried and time outcomes both styles.
#[test]
fn t_veh_install_remove_repair_confirm_cancel() {
    // mechanics 4 covers install (1), repair (4) and remove.
    let top = format!(
        "skills = {{ mechanics = 4 }}\n{}",
        veh_carried(&[
            ("car_headlight", 1),
            ("screwdriver", 1),
            ("lug_wrench", 1),
            ("rubber_cement", 5),
            ("chunk_rubber", 10),
        ])
    );
    fn script(drv: &mut VehDriver) {
        let style = drv.style;
        drv.open();
        let t0 = drv.world.game_turn;
        // Install list + filter (slice-2 script), select the
        // headlight into Confirm, then Esc cancels: nothing
        // consumed, no time, back to Browse.
        drv.key('i');
        assert_eq!(drv.mode(), VehEditMode::InstallList, "{style:?}");
        drv.key('/');
        drv.type_text("head");
        drv.key_code(KEY_ENTER);
        drv.install_select("headlight");
        assert_eq!(drv.mode(), VehEditMode::Confirm, "{style:?}");
        drv.key_code(KEY_ESCAPE);
        assert_eq!(
            drv.mode(),
            VehEditMode::Browse,
            "{style:?}: Esc cancels the confirm to Browse"
        );
        assert_eq!(drv.carried_count("car_headlight"), 1, "{style:?}: nothing consumed");
        assert!(drv.part("headlight").is_none(), "{style:?}: nothing installed");
        assert_eq!(drv.world.game_turn, t0, "{style:?}: cancel costs no turn");
        // Confirm executes: headlight in at full hp, base
        // item consumed, tool kept, 200s (slice-2 numbers).
        drv.key('i');
        assert_eq!(drv.mode(), VehEditMode::InstallList, "{style:?}");
        drv.install_select("headlight");
        assert_eq!(drv.mode(), VehEditMode::Confirm, "{style:?}");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(drv.part("headlight").map(|p| p.hp), Some(20), "{style:?}");
        assert_eq!(drv.carried_count("car_headlight"), 0, "{style:?}");
        assert_eq!(drv.carried_count("screwdriver"), 1, "{style:?}");
        assert_eq!(drv.world.game_turn, t0 + 200, "{style:?}: install time");
        // Repair the wheel (100/200, damage levels 3):
        // rubber_cement 3 + chunk_rubber 6, 1800s, full hp.
        drv.key('l');
        drv.key('k'); // wheel mount [1,-1,0]
        drv.key('r');
        assert_eq!(drv.mode(), VehEditMode::Confirm, "{style:?}");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(drv.part("wheel").map(|p| p.hp), Some(200), "{style:?}");
        assert_eq!(drv.carried_count("rubber_cement"), 2, "{style:?}");
        assert_eq!(drv.carried_count("chunk_rubber"), 4, "{style:?}");
        assert_eq!(drv.world.game_turn, t0 + 200 + 1800, "{style:?}: repair time");
        // Remove the wheel: item returns, 900s.
        drv.key('o');
        assert_eq!(drv.mode(), VehEditMode::Confirm, "{style:?}");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert!(drv.part("wheel").is_none(), "{style:?}: wheel removed");
        assert_eq!(drv.carried_count("wheel"), 1, "{style:?}: item returned");
        assert_eq!(drv.carried_count("lug_wrench"), 1, "{style:?}");
        assert_eq!(
            drv.world.game_turn,
            t0 + 200 + 1800 + 900,
            "{style:?}: remove time"
        );
        drv.key_code(KEY_ESCAPE);
        assert_eq!(drv.world.ui_state(), sim::ui::UiState::Gameplay, "{style:?}");
    }
    let mut classic = VehDriver::new(MenuStyle::Classic, &top, 100);
    script(&mut classic);
    let mut modern = VehDriver::new(MenuStyle::Modern, &top, 100);
    script(&mut modern);
    assert_eq!(
        veh_outcome(&classic),
        veh_outcome(&modern),
        "identical install/repair/remove outcome both styles"
    );
    veh_menu_evidence(&classic, &modern);
}

/// Contents verbs (slice-4 scripts): refill the tank from
/// carried gasoline with an amount entry, siphon back out
/// with hose + jerrycan (empty amount = max, container-bound
/// 52), unload the trunk cargo. Identical charges, carried
/// and time outcomes both styles.
#[test]
fn t_veh_contents_refill_siphon_unload() {
    let top = veh_carried(&[("gasoline", 50), ("hose", 1), ("jerrycan", 1)]);
    fn script(drv: &mut VehDriver) {
        let style = drv.style;
        let tank_charges = |drv: &VehDriver| {
            drv.part("tank")
                .unwrap()
                .contents
                .fuel
                .as_ref()
                .map(|f| f.charges)
                .unwrap_or(0)
        };
        drv.open();
        let t0 = drv.world.game_turn;
        // Refill 20 of 50 carried gasoline into the tank
        // (100 -> 120), 1s per charge.
        drv.key('h'); // tank mount
        drv.key('f');
        assert_eq!(drv.mode(), VehEditMode::ContentsList, "{style:?}");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::ContentsAmount, "{style:?}");
        drv.type_text("20");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(tank_charges(drv), 120, "{style:?}");
        assert_eq!(drv.carried_count("gasoline"), 30, "{style:?}");
        assert_eq!(drv.world.game_turn, t0 + 20, "{style:?}: refill time");
        // Siphon the max the jerrycan holds (52 charges):
        // tank 120 -> 68, carried gasoline 30 -> 82.
        drv.key('s');
        assert_eq!(drv.mode(), VehEditMode::ContentsList, "{style:?}");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::ContentsAmount, "{style:?}");
        drv.key_code(KEY_ENTER); // empty amount = max
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(tank_charges(drv), 68, "{style:?}");
        assert_eq!(drv.carried_count("gasoline"), 82, "{style:?}");
        // Unload the trunk cargo (rock:3 stick:1), 1s/unit.
        let t1 = drv.world.game_turn;
        drv.key('h'); // trunk mount
        drv.key('d');
        assert_eq!(drv.mode(), VehEditMode::ContentsList, "{style:?}");
        drv.key_code(KEY_ENTER);
        assert_eq!(drv.mode(), VehEditMode::Browse, "{style:?}");
        assert_eq!(drv.carried_count("rock"), 3, "{style:?}");
        assert_eq!(drv.carried_count("stick"), 1, "{style:?}");
        assert!(
            drv.part("trunk").unwrap().contents.cargo.is_empty(),
            "{style:?}: trunk emptied"
        );
        assert_eq!(drv.world.game_turn, t1 + 4, "{style:?}: unload time");
        drv.key_code(KEY_ESCAPE);
        assert_eq!(drv.world.ui_state(), sim::ui::UiState::Gameplay, "{style:?}");
    }
    let mut classic = VehDriver::new(MenuStyle::Classic, &top, 100);
    script(&mut classic);
    let mut modern = VehDriver::new(MenuStyle::Modern, &top, 100);
    script(&mut modern);
    assert_eq!(
        veh_outcome(&classic),
        veh_outcome(&modern),
        "identical refill/siphon/unload outcome both styles"
    );
    veh_menu_evidence(&classic, &modern);
}
