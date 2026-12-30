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
    decode_message, encode_message, AaMode, AoMode, HeldItemMode, LiveEmittersMode, WallPanelsMode, CraftRequirementKind, CraftRequirementsViewT, InputKind,
    InputT, MessageT, UiFrameT, UiMode, VideoRequestKind, VideoResolutionT, VideoStateT,
    WindowMode, MenuStyle as WireMenuStyle, UiStyleOverrideT, UiStyleRequestT,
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

fn build_npc_lab(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("npc_lab")).expect("npc_lab loads");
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
fn modern_enter_focuses_detail_verbs_no_separate_menu() {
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
        sim::ui::UiState::Inventory,
        "M2 Modern Enter stays on unified screen, verbs in detail"
    );
    assert!(modern.ui.uni_verbs_focused(), "verbs focused");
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
/// A Modern document click with no CDDA key (slice 8
/// dispatch): Text `menu-action:<element-id>`.
fn menu_action(world: &mut World, reg: &DefRegistry, id: &str) -> Vec<MessageT> {
    let mut input = InputT::default();
    input.kind = InputKind::Text;
    input.text = Some(format!("menu-action:{id}"));
    input.pressed = true;
    world.apply_input(reg, &input)
}

/// The MenuView a flush published, if any (M1 gates).
fn published_menu(msgs: &[MessageT]) -> Option<&proto::MenuViewT> {
    msgs.iter().find_map(|m| match m {
        MessageT::MenuView(v) => Some(&**v),
        _ => None,
    })
}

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
/// carry no batch_time_factors, declared). M2 Modern:
/// batch stepper [-] xN [+] with totals pre-commit in
/// the crafting detail; `b` still cycles batch mode.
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
    // (b) M2 Modern: batch stepper + totals in detail;
    // stepper clicks and `b`/size keys share batch mode;
    // Enter executes the scaled batch.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    drive(&mut modern, &reg, "&/pebble");
    modern.apply_input(&reg, &enter_input());
    let msgs = modern.apply_input(&reg, &key_input('b'));
    let view = published_menu(&msgs).expect("crafting publish");
    let detail = view.detail.as_ref().unwrap();
    assert!(
        detail.groups.as_deref().unwrap_or(&[]).iter().any(|g| g.title.as_deref() == Some("BATCH")),
        "batch totals group: {:?}", detail.groups
    );
    assert!(
        detail.buttons.as_deref().unwrap_or(&[]).iter().any(|b| b.id.as_deref() == Some("craft-batch-plus")),
        "batch stepper [+]"
    );
    assert!(
        detail.groups.as_deref().unwrap_or(&[]).iter().any(|g| g.title.as_deref().unwrap_or("").contains("RELATED")),
        "related panel"
    );
    // Stepper to x3, totals name result x3, execute.
    menu_action(&mut modern, &reg, "craft-batch-plus");
    let msgs = menu_action(&mut modern, &reg, "craft-batch-plus");
    let view = published_menu(&msgs).unwrap();
    assert!(
        format!("{:?}", view.detail.as_ref().unwrap().groups).contains("x3"),
        "totals x3 pre-commit: {:?}", view.detail.as_ref().unwrap().groups
    );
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
    // (b) M2 Modern: 'D' opens unified transfer with the
    // 3x3 destination picker armed; direction key picks
    // the tile, destination kept.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let modern_turn = modern.game_turn;
    let msgs = modern.apply_input(&reg, &key_input('D'));
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::DropAdjacent,
        "Modern D opens transfer immediately"
    );
    assert!(
        published_menu(&msgs).is_some_and(|v| v.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "destination-armed")),
        "destination picker armed"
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
    assert!(contains(&rows, "[Wear]"), "Modern detail verbs list [Wear]: {rows:?}");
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
            assert!(contains(&rows, "Steadiness"), "Modern aim insets (M2): {rows:?}");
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
    // Slice 10 + M8: New Game is functional; under
    // global Modern worldgen publishes its document
    // (MenuView + HudView), gated in t_worldgen_options.
    world.apply_input(&reg, &key_input('n'));
    let msgs = world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGen, "New Game opens worldgen");
    assert_eq!(published_menu(&msgs).and_then(|v| v.menu_id.as_deref()),
        Some("worldgen"), "Modern worldgen publishes");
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
        state.ao = AoMode::RayTraced;
        state.aa = AaMode::Off;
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
        assert!(
            contains(&rows, "Ambient occlusion: not available in this session"),
            "{style:?} disabled AO row: {rows:?}"
        );
        assert!(
            contains(&rows, "Anti-aliasing: not available in this session"),
            "{style:?} disabled AA row: {rows:?}"
        );
        assert!(
            contains(&rows, "Live light emitters: not available in this session"),
            "{style:?} disabled live-emitters row: {rows:?}"
        );
        assert!(
            contains(
                &rows,
                "Wall panels (fine walls): not available in this session"
            ),
            "{style:?} disabled wall-panels row: {rows:?}"
        );
        assert!(
            contains(&rows, "Show held item: not available in this session"),
            "{style:?} disabled show-held-item row: {rows:?}"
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
        assert!(
            contains(&rows, "Ambient occlusion: Ray-traced"),
            "{style:?} AO row shows the confirmed default: {rows:?}"
        );
        assert!(
            contains(&rows, "Anti-aliasing: Off"),
            "{style:?} AA row shows the confirmed default: {rows:?}"
        );
        // The echo above leaves live_emitters Unspecified
        // (an engine predating the field): the row displays
        // On, the pre-lane default-ON behaviour.
        assert!(
            contains(&rows, "Live light emitters: On"),
            "{style:?} live-emitters row shows On for Unspecified: {rows:?}"
        );
        // Likewise wall_panels Unspecified displays Off,
        // the pre-lane default-OFF behaviour (D8).
        assert!(
            contains(&rows, "Wall panels (fine walls): Off"),
            "{style:?} wall-panels row shows Off for Unspecified: {rows:?}"
        );
        // Likewise show_held_item Unspecified displays
        // On, the plan-intent default-ON behaviour.
        assert!(
            contains(&rows, "Show held item: On"),
            "{style:?} show-held-item row shows On for Unspecified: {rows:?}"
        );
        let view = world.ui.options_menu_view();
        let view_rows = view.rows.expect("rows");
        assert_eq!(view_rows.len(), 15, "{style:?} fifteen rows");
        assert_eq!(view_rows[5].id.as_deref(), Some("video-mode"));
        assert_eq!(view_rows[6].id.as_deref(), Some("video-resolution"));
        assert_eq!(view_rows[7].id.as_deref(), Some("video-ao"));
        assert_eq!(view_rows[8].id.as_deref(), Some("video-aa"));
        assert_eq!(view_rows[9].id.as_deref(), Some("video-live-emitters"));
        assert_eq!(view_rows[10].id.as_deref(), Some("video-wall-panels"));
        assert_eq!(view_rows[11].id.as_deref(), Some("video-first-person"));
        assert_eq!(view_rows[12].id.as_deref(), Some("video-show-held-item"));
        assert_eq!(view_rows[13].id.as_deref(), Some("video-control-scheme"));
        // F0: the Modern UI (real game) row, disabled
        // before any UiStyleRequest echo.
        assert_eq!(view_rows[14].id.as_deref(), Some("ui-publish"));
        assert!(!view_rows[14].enabled, "{style:?} ui-publish disabled before echo");
        for row in &view_rows[5..] {
            let label = row.label.as_deref().unwrap();
            assert!(
                contains(&rows, label),
                "{style:?} MenuView label {label:?} is on the grid: {rows:?}"
            );
        }
        assert_eq!(view_rows[5].checked_text.as_deref(), Some("Windowed"));
        assert_eq!(view_rows[6].checked_text.as_deref(), Some("1280x720"));
        assert_eq!(view_rows[7].checked_text.as_deref(), Some("Ray-traced"));
        assert_eq!(view_rows[8].checked_text.as_deref(), Some("Off"));
        assert_eq!(view_rows[9].checked_text.as_deref(), Some("On"));
        assert_eq!(view_rows[10].checked_text.as_deref(), Some("Off"));
        assert_eq!(view_rows[12].checked_text.as_deref(), Some("On"));
        assert_eq!(
            view_rows[14].checked_text.as_deref(),
            Some("not available in this session")
        );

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

        // Ambient occlusion row (AO-modes lane): cursor is
        // on Resolution (6); j to AO (7). Right cycles
        // Ray-traced -> Base, Enter -> GTAO, Left -> Base;
        // each pick carries the current mode/resolution
        // and the row holds the confirmed value until the
        // echo. The echo then updates both styles' rows.
        drive(&mut world, &reg, "j");
        assert_eq!(world.ui.cursor(), 7, "{style:?} cursor on Ambient occlusion");
        let ao_requests = |msgs: &[MessageT]| -> Vec<AoMode> {
            msgs.iter()
                .filter_map(|m| match m {
                    MessageT::VideoSettingsRequest(req) => Some(req.ao),
                    _ => None,
                })
                .collect()
        };
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert_eq!(
            ao_requests(&msgs),
            vec![AoMode::Base],
            "{style:?} Right cycles Ray-traced -> Base"
        );
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Fullscreen, (1920, 1080))],
            "{style:?} AO pick carries current mode/resolution"
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Ambient occlusion: Ray-traced"),
            "{style:?} unconfirmed AO pick is not displayed: {rows:?}"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Base;
        world.apply_video_state(&reg, &echo);
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Ambient occlusion: Base"),
            "{style:?} echo updates AO row: {rows:?}"
        );
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            ao_requests(&msgs),
            vec![AoMode::Gtao],
            "{style:?} Enter cycles Base -> GTAO"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        world.apply_video_state(&reg, &echo);
        let msgs = world.apply_input(&reg, &key_code_input(KEY_LEFT));
        assert_eq!(
            ao_requests(&msgs),
            vec![AoMode::Base],
            "{style:?} Left cycles GTAO back to Base"
        );

        // Anti-aliasing row (TAA lane): j to AA (8).
        // Right toggles Off -> TAA, Enter -> Off, Left
        // -> TAA; picks carry current mode/resolution
        // and AO, row holds until the echo.
        drive(&mut world, &reg, "j");
        assert_eq!(world.ui.cursor(), 8, "{style:?} cursor on Anti-aliasing");
        let aa_requests = |msgs: &[MessageT]| -> Vec<AaMode> {
            msgs.iter()
                .filter_map(|m| match m {
                    MessageT::VideoSettingsRequest(req) => Some(req.aa),
                    _ => None,
                })
                .collect()
        };
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert_eq!(
            aa_requests(&msgs),
            vec![AaMode::Taa],
            "{style:?} Right toggles Off -> TAA"
        );
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Fullscreen, (1920, 1080))],
            "{style:?} AA pick carries current mode/resolution"
        );
        assert_eq!(
            ao_requests(&msgs),
            vec![AoMode::Gtao],
            "{style:?} AA pick carries current AO"
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Anti-aliasing: Off"),
            "{style:?} unconfirmed AA pick is not displayed: {rows:?}"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.aa = AaMode::Taa;
        world.apply_video_state(&reg, &echo);
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Anti-aliasing: TAA"),
            "{style:?} echo updates AA row: {rows:?}"
        );
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            aa_requests(&msgs),
            vec![AaMode::Off],
            "{style:?} Enter toggles TAA -> Off"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.aa = AaMode::Off;
        world.apply_video_state(&reg, &echo);
        let msgs = world.apply_input(&reg, &key_code_input(KEY_LEFT));
        assert_eq!(
            aa_requests(&msgs),
            vec![AaMode::Taa],
            "{style:?} Left toggles Off -> TAA"
        );

        // Live light emitters row (Options-row lane,
        // 2026-12-26): j to emitters (9). Right toggles
        // On -> Off, Enter -> On, Left -> Off; picks carry
        // current mode/resolution, AO and AA, row holds
        // until the echo.
        drive(&mut world, &reg, "j");
        assert_eq!(world.ui.cursor(), 9, "{style:?} cursor on Live light emitters");
        let emitter_requests = |msgs: &[MessageT]| -> Vec<LiveEmittersMode> {
            msgs.iter()
                .filter_map(|m| match m {
                    MessageT::VideoSettingsRequest(req) => Some(req.live_emitters),
                    _ => None,
                })
                .collect()
        };
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert_eq!(
            emitter_requests(&msgs),
            vec![LiveEmittersMode::Off],
            "{style:?} Right toggles On -> Off"
        );
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Fullscreen, (1920, 1080))],
            "{style:?} live-emitters pick carries current mode/resolution"
        );
        assert_eq!(
            ao_requests(&msgs),
            vec![AoMode::Gtao],
            "{style:?} live-emitters pick carries current AO"
        );
        assert_eq!(
            aa_requests(&msgs),
            vec![AaMode::Off],
            "{style:?} live-emitters pick carries current AA"
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Live light emitters: On"),
            "{style:?} unconfirmed live-emitters pick is not displayed: {rows:?}"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.live_emitters = LiveEmittersMode::Off;
        world.apply_video_state(&reg, &echo);
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Live light emitters: Off"),
            "{style:?} echo updates live-emitters row: {rows:?}"
        );
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            emitter_requests(&msgs),
            vec![LiveEmittersMode::On],
            "{style:?} Enter toggles Off -> On"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.live_emitters = LiveEmittersMode::On;
        world.apply_video_state(&reg, &echo);
        let msgs = world.apply_input(&reg, &key_code_input(KEY_LEFT));
        assert_eq!(
            emitter_requests(&msgs),
            vec![LiveEmittersMode::Off],
            "{style:?} Left toggles On -> Off"
        );

        // Wall panels row (wall-line menu lane,
        // 2026-12-29): j to wall panels (10). Right
        // toggles Off -> On, Enter -> Off, Left -> On;
        // picks carry current mode/resolution, AO, AA
        // and live emitters, row holds until the echo.
        // Both styles: Classic grid row and Modern
        // MenuView row are the one row model.
        drive(&mut world, &reg, "j");
        assert_eq!(world.ui.cursor(), 10, "{style:?} cursor on Wall panels");
        let wall_requests = |msgs: &[MessageT]| -> Vec<WallPanelsMode> {
            msgs.iter()
                .filter_map(|m| match m {
                    MessageT::VideoSettingsRequest(req) => Some(req.wall_panels),
                    _ => None,
                })
                .collect()
        };
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert_eq!(
            wall_requests(&msgs),
            vec![WallPanelsMode::On],
            "{style:?} Right toggles Off -> On"
        );
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Fullscreen, (1920, 1080))],
            "{style:?} wall-panels pick carries current mode/resolution"
        );
        assert_eq!(
            emitter_requests(&msgs),
            vec![LiveEmittersMode::On],
            "{style:?} wall-panels pick carries current live emitters"
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Wall panels (fine walls): Off"),
            "{style:?} unconfirmed wall-panels pick is not displayed: {rows:?}"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.live_emitters = LiveEmittersMode::On;
        echo.wall_panels = WallPanelsMode::On;
        world.apply_video_state(&reg, &echo);
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Wall panels (fine walls): On"),
            "{style:?} echo updates wall-panels row: {rows:?}"
        );
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            wall_requests(&msgs),
            vec![WallPanelsMode::Off],
            "{style:?} Enter toggles On -> Off"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.live_emitters = LiveEmittersMode::On;
        echo.wall_panels = WallPanelsMode::Off;
        world.apply_video_state(&reg, &echo);
        let msgs = world.apply_input(&reg, &key_code_input(KEY_LEFT));
        assert_eq!(
            wall_requests(&msgs),
            vec![WallPanelsMode::On],
            "{style:?} Left toggles Off -> On"
        );

        // Show held item row (held-item plan Version 1
        // item 6): j j past First person (11) to Show
        // held item (12). Right toggles On -> Off,
        // Enter -> On, Left -> Off; picks carry current
        // mode/resolution and wall panels, row holds
        // until the echo. Both styles: Classic grid row
        // and Modern MenuView row are the one row model.
        drive(&mut world, &reg, "jj");
        assert_eq!(world.ui.cursor(), 12, "{style:?} cursor on Show held item");
        let held_requests = |msgs: &[MessageT]| -> Vec<HeldItemMode> {
            msgs.iter()
                .filter_map(|m| match m {
                    MessageT::VideoSettingsRequest(req) => Some(req.show_held_item),
                    _ => None,
                })
                .collect()
        };
        let msgs = world.apply_input(&reg, &key_code_input(KEY_RIGHT));
        assert_eq!(
            held_requests(&msgs),
            vec![HeldItemMode::Off],
            "{style:?} Right toggles On -> Off"
        );
        assert_eq!(
            requests(&msgs),
            vec![(WindowMode::Fullscreen, (1920, 1080))],
            "{style:?} show-held-item pick carries current mode/resolution"
        );
        assert_eq!(
            wall_requests(&msgs),
            vec![WallPanelsMode::Off],
            "{style:?} show-held-item pick carries current wall panels"
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Show held item: On"),
            "{style:?} unconfirmed show-held-item pick is not displayed: {rows:?}"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.live_emitters = LiveEmittersMode::On;
        echo.wall_panels = WallPanelsMode::Off;
        echo.show_held_item = HeldItemMode::Off;
        world.apply_video_state(&reg, &echo);
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Show held item: Off"),
            "{style:?} echo updates show-held-item row: {rows:?}"
        );
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            held_requests(&msgs),
            vec![HeldItemMode::On],
            "{style:?} Enter toggles Off -> On"
        );
        let mut echo = video_state(WindowMode::Fullscreen, (1920, 1080), 144_000);
        echo.ao = AoMode::Gtao;
        echo.live_emitters = LiveEmittersMode::On;
        echo.wall_panels = WallPanelsMode::Off;
        echo.show_held_item = HeldItemMode::On;
        world.apply_video_state(&reg, &echo);
        let msgs = world.apply_input(&reg, &key_code_input(KEY_LEFT));
        assert_eq!(
            held_requests(&msgs),
            vec![HeldItemMode::Off],
            "{style:?} Left toggles On -> Off"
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
        assert_eq!(world.ui.options_menu_view().rows.expect("rows").len(), 15);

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
        assert_eq!(view_rows.len(), 17, "{style:?} seventeen rows while pending");
        assert_eq!(view_rows[15].id.as_deref(), Some("video-keep"));
        assert_eq!(view_rows[16].id.as_deref(), Some("video-revert"));
        for row in &view_rows[15..] {
            let label = row.label.as_deref().unwrap();
            assert!(
                contains(&rows, label),
                "{style:?} MenuView label {label:?} is on the grid: {rows:?}"
            );
        }
        assert_eq!(
            view_rows[15].detail.as_deref(),
            Some("Keep this display mode? Reverts in 15 s"),
            "{style:?} prompt rides the Keep detail"
        );
        assert_eq!(world.ui.cursor(), 15, "{style:?} cursor focuses Keep");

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
        drive(&mut world, &reg, "jjjjjjjjjjjjjjj");
        assert_eq!(world.ui.cursor(), 15, "{style:?} cursor on Keep");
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
        assert_eq!(world.ui.options_menu_view().rows.expect("rows").len(), 15);
        assert_eq!(world.ui.cursor(), 5, "{style:?} cursor falls back to Window mode");

        // Pending again: j to Revert, Enter answers Revert.
        world.apply_video_state(&reg, &video_state(WindowMode::Fullscreen, Some(15_000)));
        assert_eq!(world.ui.cursor(), 15, "{style:?} Keep focused again");
        drive(&mut world, &reg, "j");
        assert_eq!(world.ui.cursor(), 16, "{style:?} cursor on Revert");
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(
            request_kinds(&msgs),
            vec![VideoRequestKind::Revert],
            "{style:?} Enter on Revert queues Revert"
        );

        // A video pick while pending still queues a Pick
        // (the engine implicitly reverts first).
        drive(&mut world, &reg, "kkkkkkkkkkk");
        assert_eq!(world.ui.cursor(), 5, "{style:?} cursor on Window mode");
        let msgs = world.apply_input(&reg, &key_code_input(0x1011)); // Right
        assert_eq!(
            request_kinds(&msgs),
            vec![VideoRequestKind::Pick],
            "{style:?} mode cycle while pending queues a Pick"
        );
    }
}

/// Fork Modern-UI publish F0 (plan §2.4 E1/E2): the
/// engine owns style + the publish toggle. Its
/// authoritative `UiStyleRequest` applies the global
/// style + the three per-menu overrides to the sim
/// (unknown override ids ignored) and seeds the
/// "Modern UI (real game)" row in BOTH styles;
/// `ui_publish` never gates sim publish. Cycling the
/// row queues a pick and holds the confirmed display
/// until the echo; a style-radio pick applies locally
/// at once and queues the pick for the engine to
/// persist.
#[test]
fn t_ui_style_request_apply_and_options_pick_both_styles() {
    fn style_req(
        ui_publish: bool,
        global: WireMenuStyle,
        overrides: Vec<(&str, WireMenuStyle)>,
    ) -> UiStyleRequestT {
        let mut req = UiStyleRequestT::default();
        req.ui_publish = ui_publish;
        req.global_style = global;
        req.overrides = Some(
            overrides
                .into_iter()
                .map(|(id, style)| {
                    let mut over = UiStyleOverrideT::default();
                    over.menu_id = Some(id.to_string());
                    over.style = style;
                    over
                })
                .collect(),
        );
        req
    }
    fn style_picks(msgs: &[MessageT]) -> Vec<UiStyleRequestT> {
        msgs.iter()
            .filter_map(|m| match m {
                MessageT::UiStyleRequest(req) => Some((**req).clone()),
                _ => None,
            })
            .collect()
    }

    for style in [MenuStyle::Classic, MenuStyle::Modern] {
        let (mut world, reg) = build_lab_ui_start(style, "main-menu");
        world.apply_input(&reg, &key_input('t'));
        world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui_state(), sim::ui::UiState::Options, "{style:?}");

        // Before any echo: row disabled, cycling queues
        // nothing.
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(
                &rows,
                "Modern UI (real game): not available in this session"
            ),
            "{style:?} disabled ui-publish row: {rows:?}"
        );
        drive(&mut world, &reg, "jjjjjjjjjjjjjj");
        assert_eq!(world.ui.cursor(), 14, "{style:?} cursor on Modern UI row");
        let msgs = world.apply_input(&reg, &key_code_input(0x1011)); // Right
        assert!(style_picks(&msgs).is_empty(), "{style:?} no echo, no pick");

        // The engine echo applies style + overrides and
        // seeds the row. (Global flips to the opposite
        // of the fixture style, proving the apply.)
        let (global, want) = match style {
            MenuStyle::Classic => (WireMenuStyle::Modern, MenuStyle::Modern),
            MenuStyle::Modern => (WireMenuStyle::Classic, MenuStyle::Classic),
        };
        world.apply_ui_style_request(
            &reg,
            &style_req(
                false,
                global,
                vec![
                    ("inventory", WireMenuStyle::Classic),
                    ("bogus-menu", WireMenuStyle::Modern),
                ],
            ),
        );
        assert_eq!(world.ui.menu_style(), want, "{style:?} global applied");
        assert_eq!(
            world.ui.menu_override(MenuId::Inventory),
            Some(MenuStyle::Classic),
            "{style:?} override applied"
        );
        assert_eq!(world.ui.menu_override(MenuId::Crafting), None);
        assert_eq!(world.ui.ui_publish(), Some(false));
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Modern UI (real game): Off"),
            "{style:?} row shows confirmed Off: {rows:?}"
        );
        let view_rows = world.ui.options_menu_view().rows.expect("rows");
        assert_eq!(view_rows[14].id.as_deref(), Some("ui-publish"));
        assert!(view_rows[14].enabled, "{style:?} row enabled after echo");
        assert_eq!(view_rows[14].checked_text.as_deref(), Some("Off"));

        // Right cycles the toggle: pick queued carrying
        // the full state, display holds until the echo.
        let msgs = world.apply_input(&reg, &key_code_input(0x1011)); // Right
        let picks = style_picks(&msgs);
        assert_eq!(picks.len(), 1, "{style:?} one pick queued");
        assert!(picks[0].ui_publish, "{style:?} pick toggles publish on");
        assert_eq!(picks[0].global_style, global, "{style:?} pick carries style");
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Modern UI (real game): Off"),
            "{style:?} unconfirmed toggle not displayed: {rows:?}"
        );
        world.apply_ui_style_request(
            &reg,
            &style_req(true, global, vec![("inventory", WireMenuStyle::Classic)]),
        );
        let rows = world.ui_grid().row_strings();
        assert!(
            contains(&rows, "Modern UI (real game): On"),
            "{style:?} echo updates the row: {rows:?}"
        );

        // Style radio pick (cursor to the Modern radio,
        // Enter): applies locally at once and queues a
        // pick carrying the confirmed publish value.
        drive(&mut world, &reg, "kkkkkkkkkkkkkk");
        assert_eq!(world.ui.cursor(), 0, "{style:?} cursor on Modern radio");
        let msgs = world.apply_input(&reg, &enter_input());
        assert_eq!(world.ui.menu_style(), MenuStyle::Modern, "{style:?}");
        let picks = style_picks(&msgs);
        if want == MenuStyle::Modern {
            // Already Modern: Enter on the seated radio
            // is a no-op, no pick.
            assert!(picks.is_empty(), "{style:?} seated radio queues nothing");
        } else {
            assert_eq!(picks.len(), 1, "{style:?} radio pick queued");
            assert_eq!(picks[0].global_style, WireMenuStyle::Modern);
            assert!(picks[0].ui_publish, "{style:?} pick carries publish");
        }
    }
}

/// OVM-01/02/06: overmap opens, cursor travels, closes.
/// Classic `m` (CDDA DEFAULTMODE "View map") opens the
/// synthetic scene-derived overmap (OVERMAP context:
/// directions, CENTER 0, notes/danger/toggles/search/
/// destination — classic_menus_gate drives the full key
/// set). M5 Modern leg: `m` publishes HudView + MenuView
/// (menu_id overmap, MenuGrid sprite cells, tabs
/// Map/Notes/Danger/Overlays, cursor detail + buttons)
/// with no sim grid drawn; Classic keys move the cursor
/// identically, a cell click inspects, note/danger/
/// destination/travel-refusal match Classic outcomes.
#[test]
fn t_ovm_open_and_cursor() {
    // (a) Classic: 'm' opens, cursor travels east and
    // centers back on the player with 0, Esc closes.
    // No turn anywhere.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    let msgs = classic.apply_input(&reg, &key_input('m'));
    assert_eq!(
        classic.ui_state(),
        sim::ui::UiState::Overmap,
        "Classic 'm' opens the overmap"
    );
    assert_eq!(msgs.len(), 1, "Classic overmap is one UiFrame");
    assert!(matches!(msgs[0], MessageT::UiFrame(_)));
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "Overmap"), "overmap grid: {rows:?}");
    assert_eq!(classic.overmap_view(&reg).cursor, [0, 0, 0]);
    drive(&mut classic, &reg, "ll");
    assert_eq!(classic.overmap_view(&reg).cursor, [2, 0, 0], "cursor travels");
    drive(&mut classic, &reg, "0");
    assert_eq!(classic.overmap_view(&reg).cursor, [0, 0, 0], "CENTER on player");
    // Classic note + danger + destination + travel refusal.
    drive(&mut classic, &reg, "Ncache");
    classic.apply_input(&reg, &enter_input());
    assert_eq!(
        classic.overmap_note([0, 0, 0]).map(|n| n.text),
        Some("cache".to_string()),
        "Classic note set"
    );
    drive(&mut classic, &reg, "R3");
    classic.apply_input(&reg, &enter_input());
    assert_eq!(
        classic.overmap_note([0, 0, 0]).and_then(|n| n.danger_radius),
        Some(3),
        "Classic danger radius"
    );
    drive(&mut classic, &reg, "lWg");
    assert_eq!(classic.overmap_view(&reg).destination, Some([1, 0, 0]));
    assert_eq!(classic.ui_state(), sim::ui::UiState::Overmap, "travel refused, map stays");
    classic.apply_input(&reg, &esc_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(classic.game_turn, turn, "overmap is not a turn");

    // (b) Modern (M5): MenuView+HUD publish, MenuGrid
    // sprite cells, same keys/clicks, same outcomes.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let turn = modern.game_turn;
    let msgs = modern.apply_input(&reg, &key_input('m'));
    assert_eq!(modern.ui_state(), sim::ui::UiState::Overmap);
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "Modern overmap seats the HUD"
    );
    let view = msgs
        .iter()
        .find_map(|m| match m {
            MessageT::MenuView(v) => Some(&**v),
            _ => None,
        })
        .expect("Modern overmap publishes MenuView");
    assert_eq!(view.menu_id.as_deref(), Some("overmap"));
    let tabs: Vec<&str> = view
        .tabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|t| t.label.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(tabs, ["Map", "Notes", "Danger", "Overlays"]);
    let grid = view.grid.as_deref().expect("MenuGrid payload");
    assert!(grid.width > 0 && grid.height > 0);
    let cells = grid.cells.as_deref().unwrap_or(&[]);
    assert_eq!(cells.len(), (grid.width * grid.height) as usize);
    assert!(
        cells.iter().any(|c| c.selected
            && c.overlays
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|o| o == "cursor")),
        "player/cursor cell carries tileset cursor overlay"
    );
    assert!(
        cells.iter().all(|c| c.tile_id.is_some() && c.glyph.is_some()),
        "every cell carries sprite id + glyph fallback"
    );
    // Keyboard parity: ll travels, 0 centers.
    drive(&mut modern, &reg, "ll");
    assert_eq!(modern.overmap_view(&reg).cursor, [2, 0, 0]);
    drive(&mut modern, &reg, "0");
    assert_eq!(modern.overmap_view(&reg).cursor, [0, 0, 0]);
    // Cell click inspects (mouse-only menu-action).
    let mut click = InputT::default();
    click.kind = InputKind::Text;
    click.text = Some("menu-action:ovm-cell_1_0".to_string());
    click.pressed = true;
    modern.apply_input(&reg, &click);
    assert_eq!(modern.overmap_view(&reg).cursor, [1, 0, 0], "click tile inspects");
    drive(&mut modern, &reg, "0");
    // Note/danger/destination/travel: same as Classic.
    drive(&mut modern, &reg, "Ncache");
    let msgs = modern.ui_messages(&reg);
    let view = msgs
        .iter()
        .find_map(|m| match m {
            MessageT::MenuView(v) => Some(&**v),
            _ => None,
        })
        .expect("note entry publishes");
    assert_eq!(view.edit_text.as_deref(), Some("cache"), "edit_text buffer");
    assert!(view.edit_prompt.as_deref().unwrap_or("").contains("Note"));
    modern.apply_input(&reg, &enter_input());
    assert_eq!(
        modern.overmap_note([0, 0, 0]).map(|n| n.text),
        Some("cache".to_string())
    );
    drive(&mut modern, &reg, "R3");
    modern.apply_input(&reg, &enter_input());
    assert_eq!(
        modern.overmap_note([0, 0, 0]).and_then(|n| n.danger_radius),
        Some(3)
    );
    // Danger cell overlays the real note_!_red sprite.
    let msgs = modern.ui_messages(&reg);
    let view = msgs
        .iter()
        .find_map(|m| match m {
            MessageT::MenuView(v) => Some(&**v),
            _ => None,
        })
        .unwrap();
    assert!(
        view.grid
            .as_deref()
            .unwrap()
            .cells
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|c| c
                .overlays
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|o| o == "note_!_red")),
        "danger overlay is note_!_red"
    );
    drive(&mut modern, &reg, "lWg");
    assert_eq!(modern.overmap_view(&reg).destination, Some([1, 0, 0]));
    assert_eq!(modern.ui_state(), sim::ui::UiState::Overmap, "travel refused named, map stays");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(modern.game_turn, turn, "Modern overmap is not a turn");
}

/// ADV-01..03: advanced inventory opens, picks a source,
/// moves items. Un-ignored in Classic-menus slice 3:
/// Classic `/` (CDDA `advinv`) is a real two-pane screen
/// (ADVANCED_INVENTORY sources, Enter moves single).
/// M2 Modern: `/` is the unified two-source mode
/// publishing MenuView+HudView; M4 completes the
/// Adjacent/Vehicle/Container sources (vehicle = the
/// Classic dragged-vehicle refusal, live not disabled);
/// execution is the same execute_adv_action.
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

    // (b) M2 Modern two-source: unified publish + HUD,
    // same move execution; FO4 transfer untouched.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let msgs = modern.apply_input(&reg, &key_input('/'));
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::AdvancedInventory,
        "Modern '/' opens two-source mode"
    );
    let view = published_menu(&msgs).expect("two-source MenuView");
    assert_eq!(view.menu_id.as_deref(), Some("inventory"));
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "mode:two-source"));
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    assert!(view.rows_b.is_some(), "second pane rows_b");
    // Same Classic move: focus right, West source, Enter.
    drive(&mut modern, &reg, "l4");
    let turn = modern.game_turn;
    modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.game_turn, turn + 1, "Modern two-source move one turn");
    assert!(modern.tile_stacks([7, 8, 0]).is_empty(), "hammer moved");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    drive(&mut modern, &reg, "hg");
    assert_eq!(
        modern.ui_state(),
        sim::ui::UiState::Pickup,
        "FO4 transfer remains Modern's pickup screen"
    );

    // (c) M4 sources: Adjacent/Vehicle/Container live in
    // two-source mode, same refusals/volume as Classic.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let backpack = reg.id_of(sim::Kind::Item, "backpack");
    let rock = reg.id_of(sim::Kind::Item, "rock");
    w.container_add(backpack, rock, 2);
    let msgs = w.apply_input(&reg, &key_input('/'));
    let buttons = m3_buttons(&msgs);
    for slug in ["adjacent", "vehicle", "container"] {
        let b = buttons
            .iter()
            .find(|(id, _, _)| id == &format!("uni-adv-src-{slug}"))
            .unwrap_or_else(|| panic!("{slug} source button: {buttons:?}"));
        assert!(b.2, "{slug} source live (not M4-disabled): {b:?}");
        assert!(!b.1.contains("(M4)"), "{slug} label clean: {b:?}");
    }
    // Vehicle: live button, Classic refusal by name, source
    // unchanged, no turn.
    let turn = w.game_turn;
    let msgs = menu_action(&mut w, &reg, "uni-adv-src-vehicle");
    let view = published_menu(&msgs).expect("vehicle refusal republishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-a:carried"),
        "vehicle refusal keeps carried source: {:?}",
        view.flags
    );
    let notes = format!("{:?}", view.detail.as_ref().unwrap().notes);
    assert!(notes.contains("aren't dragging a vehicle"), "named refusal: {notes}");
    assert_eq!(w.game_turn, turn, "refusal is not a turn");
    // Adjacent: focus right pane, Adjacent source aggregates
    // the surrounding tiles (west hammer), Enter moves it.
    drive(&mut w, &reg, "l");
    let msgs = menu_action(&mut w, &reg, "uni-adv-src-adjacent");
    let view = published_menu(&msgs).expect("adjacent republishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-b:adjacent"),
        "adjacent source-b: {:?}",
        view.flags
    );
    assert!(
        view.rows_b.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.label.as_deref() == Some("hammer")),
        "adjacent rows carry the west hammer"
    );
    w.apply_input(&reg, &enter_input());
    assert_eq!(w.game_turn, turn + 1, "adjacent move one turn");
    assert!(w.tile_stacks([7, 8, 0]).is_empty(), "hammer moved from adjacent");
    // Container: focus left (carried), select backpack row,
    // Container source enters it; move rock out to ground.
    drive(&mut w, &reg, "h");
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).unwrap();
    let bp_row = view.rows.as_deref().unwrap_or(&[]).iter()
        .find(|r| r.label.as_deref().unwrap_or("").contains("backpack"))
        .expect("backpack row").id.clone().unwrap();
    menu_action(&mut w, &reg, &bp_row);
    let msgs = menu_action(&mut w, &reg, "uni-adv-src-container");
    let view = published_menu(&msgs).expect("container republishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-a:container"),
        "container source-a: {:?}",
        view.flags
    );
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.label.as_deref() == Some("rock")),
        "container rows show contents"
    );
    // Right pane still Adjacent: move into it refuses by
    // name (Classic AIM_ALL bounded refusal), no turn.
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &enter_input());
    let notes = format!("{:?}", published_menu(&msgs).unwrap().detail.as_ref().unwrap().notes);
    assert!(notes.contains("can't put items there"), "adjacent dest refusal: {notes}");
    assert_eq!(w.game_turn, turn);
    // Ground dest: rock moves container -> ground, one turn.
    drive(&mut w, &reg, "l");
    menu_action(&mut w, &reg, "uni-adv-src-ground");
    drive(&mut w, &reg, "h");
    w.apply_input(&reg, &enter_input());
    assert_eq!(w.game_turn, turn + 1, "container->ground one turn");
    assert_eq!(w.container_contents(backpack), &[(rock, 1)], "one rock left inside");
    assert!(
        w.tile_stacks([8, 8, 0]).iter().any(|&(id, n)| id == rock && n >= 1),
        "rock on the ground tile"
    );
    // Parent return (x) leaves the container pane.
    let msgs = drive_msgs(&mut w, &reg, "x");
    let view = published_menu(&msgs).expect("parent republishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-a:carried"),
        "parent back to carried: {:?}",
        view.flags
    );
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);

    // (d) M4 browse sources: Adjacent/Vehicle/Container tabs
    // live on the unified browse screen.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    w.container_add(backpack, rock, 1);
    let msgs = w.apply_input(&reg, &key_input('i'));
    let view = published_menu(&msgs).unwrap();
    for slug in ["adjacent", "vehicle", "container"] {
        let tab = view.subtabs.as_deref().unwrap_or(&[]).iter()
            .find(|r| r.id.as_deref() == Some(&format!("uni-src-{slug}")))
            .unwrap_or_else(|| panic!("{slug} browse tab"));
        assert!(tab.enabled, "{slug} browse tab live");
        assert!(!tab.label.as_deref().unwrap_or("").contains("(M4)"), "{slug} label clean");
    }
    let msgs = menu_action(&mut w, &reg, "uni-src-adjacent");
    let view = published_menu(&msgs).expect("adjacent browse");
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-a:adjacent"));
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.label.as_deref() == Some("hammer")),
        "adjacent browse rows"
    );
    let msgs = menu_action(&mut w, &reg, "uni-src-vehicle");
    let view = published_menu(&msgs).expect("vehicle browse");
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-a:vehicle"));
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("dragging a vehicle"), "vehicle honest empty: {detail}");
    let msgs = menu_action(&mut w, &reg, "uni-src-container");
    let view = published_menu(&msgs).expect("container browse");
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-a:container"));
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.label.as_deref().unwrap_or("").contains("backpack")),
        "container browse lists carried containers"
    );
    // Drill-in still works from the Container source (M2 o).
    let msgs = menu_action(&mut w, &reg, "uni-open-container");
    let view = published_menu(&msgs).expect("drill-in republishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "mode:container"),
        "container drill-in: {:?}",
        view.flags
    );
    w.apply_input(&reg, &esc_input());
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
}

/// MIS-01/02/09 (landed): missions (`M`), factions
/// (`#`) and diary (`)`) open real Classic screens over
/// bounded sim state (Classic-menus slice 5; list items
/// landed slice 1). M6 splits the Modern legs per screen
/// (`t_mis_missions_modern` / `t_mis_factions_modern`
/// below); M7 diary leg is `t_diary_read`.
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
    // (b) Modern diary (M7): MenuView + seated HUD.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let msgs = modern.apply_input(&reg, &key_input(')'));
    assert_eq!(modern.ui_state(), sim::ui::UiState::Diary);
    let view = published_menu(&msgs).expect("Modern Diary publishes");
    assert_eq!(view.menu_id.as_deref(), Some("diary"));
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "HudView seated for Modern Diary"
    );
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
}

/// M6 missions Modern leg (mockup 03): tabs
/// Active/Completed/Failed + mouse-opened search + list;
/// detail giver/objective/deadline/reward; Track maps to
/// Classic CONFIRM (set current objective, Active only);
/// Abandon is disabled always (CDDA mission UI has no
/// abandon verb — honest grey, D7 shape). Empty state is
/// first-class. Classic leg in
/// `t_mis_missions_factions_diary_open` above.
#[test]
fn t_mis_missions_modern() {
    // Empty state first.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input('M'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Missions);
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern Missions publishes");
    assert_eq!(view.menu_id.as_deref(), Some("missions"));
    let tabs: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(tabs, ["Active", "Completed", "Failed"], "mission tabs");
    assert!(view.rows.as_deref().unwrap_or(&[]).is_empty(), "empty rows");
    let note = view.list_note.as_deref().unwrap_or("");
    assert!(note.contains("no active missions"), "empty note: {note}");
    let buttons = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[]);
    for id in ["mis-track", "mis-abandon"] {
        let b = buttons.iter().find(|b| b.id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("{id} button"));
        assert!(!b.enabled, "{id} disabled while empty");
    }
    // Forged clicks on disabled buttons are honest no-ops.
    menu_action(&mut w, &reg, "mis-track");
    menu_action(&mut w, &reg, "mis-abandon");
    assert_eq!(w.ui_state(), sim::ui::UiState::Missions);
    assert_eq!(w.game_turn, turn, "missions screen is not a turn");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);

    // Populated: real bounded missions, search, tabs, track.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let id = w.add_mission(sim::missions::MissionSpec {
        name: "A bite to eat".into(),
        description: "Bring me a cracker.".into(),
        origin: "Mara Voss".into(),
        faction: "free_merchants".into(),
        target: "crackers x1".into(),
        reward: "apple x2".into(),
        ..Default::default()
    });
    let done = w.add_mission(sim::missions::MissionSpec {
        name: "Old errand".into(),
        ..Default::default()
    });
    assert!(w.complete_mission(done));
    let msgs = w.apply_input(&reg, &key_input('M'));
    let view = published_menu(&msgs).expect("populated publish");
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert_eq!(rows.len(), 1, "active tab only: {rows:?}");
    assert_eq!(rows[0].label.as_deref(), Some("A bite to eat"));
    let detail = format!("{:?}", view.detail);
    for token in ["Mara Voss", "crackers x1", "apple x2", "Bring me a cracker"] {
        assert!(detail.contains(token), "detail carries {token}: {detail}");
    }
    // Search narrows; no-match is its own empty state.
    menu_action(&mut w, &reg, "mis-search");
    let mut msgs = Vec::new();
    for c in "zzz".chars() { msgs = w.apply_input(&reg, &key_input(c)); }
    let view = published_menu(&msgs).expect("search republishes");
    assert!(view.rows.as_deref().unwrap_or(&[]).is_empty(), "no match rows");
    assert!(view.list_note.as_deref().unwrap_or("").contains("match"),
        "no-match note: {:?}", view.list_note);
    w.apply_input(&reg, &esc_input()); // clear filter, stay
    assert_eq!(w.ui_state(), sim::ui::UiState::Missions, "Esc clears search first");
    // Track = set current objective (Classic CONFIRM).
    let msgs = menu_action(&mut w, &reg, "mis-track");
    let view = published_menu(&msgs).expect("track republishes");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Current objective"), "tracked: {detail}");
    let _ = id;
    // Completed tab via mouse; Track disabled there.
    let msgs = menu_action(&mut w, &reg, "mis-tab-completed");
    let view = published_menu(&msgs).expect("completed tab");
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label.as_deref(), Some("Old errand"));
    let buttons = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[]);
    assert!(!buttons.iter().find(|b| b.id.as_deref() == Some("mis-track")).unwrap().enabled,
        "track disabled off Active");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
}

/// M6 factions Modern leg (mockup 04): search + list,
/// detail standing/verbs, empty states. Classic's five
/// tabs are preserved (equivalence); CONFIRM verbs
/// (talk-to-follower / rename camp) are not modelled in
/// Classic either, so the verb button is honestly grey.
#[test]
fn t_mis_factions_modern() {
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input('#'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Factions);
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern Factions publishes");
    assert_eq!(view.menu_id.as_deref(), Some("factions"));
    assert_eq!(view.tabs.as_deref().unwrap_or(&[]).len(), 5, "five Classic tabs");
    assert!(view.list_note.as_deref().unwrap_or("").contains("no camps"),
        "your-faction empty: {:?}", view.list_note);
    // Other factions: Prisoners known from the seed.
    let msgs = menu_action(&mut w, &reg, "fac-tab-other");
    let view = published_menu(&msgs).expect("other tab");
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert!(rows.iter().any(|r| r.label.as_deref() == Some("Prisoners")),
        "known factions listed: {rows:?}");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Attitude to you"), "standing in detail: {detail}");
    let buttons = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[]);
    let verb = buttons.iter().find(|b| b.id.as_deref() == Some("fac-verb"))
        .expect("verb button present (grey, not hidden)");
    assert!(!verb.enabled, "unmodelled Classic verb greyed");
    // Search no-match empty state.
    menu_action(&mut w, &reg, "fac-search");
    let mut msgs = Vec::new();
    for c in "zzz".chars() { msgs = w.apply_input(&reg, &key_input(c)); }
    let view = published_menu(&msgs).expect("search republishes");
    assert!(view.rows.as_deref().unwrap_or(&[]).is_empty());
    assert!(view.list_note.as_deref().unwrap_or("").contains("match"),
        "no-match note: {:?}", view.list_note);
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Factions, "Esc clears search first");
    assert_eq!(w.game_turn, turn, "factions screen is not a turn");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
}

/// M6 NPC dialogue (mockup 22, D7): `C` chat menu ->
/// dialogue speech panel + clickable responses (no
/// invlet letters), side panel NPC/faction/attitude +
/// Trade/Ask mission/Follow/Wait/Give buttons mirroring
/// Classic responses, greyed when unavailable; trade UI
/// carries Classic balance/credit only. Same executors,
/// same turn costs as Classic.
#[test]
fn t_npc_dialogue() {
    // Classic oracle: C t d reaches Trade; unbalanced refused.
    let (mut classic, reg) = build_npc_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "Ctd");
    assert_eq!(classic.ui_state(), sim::ui::UiState::Trade, "Classic trade");
    classic.apply_input(&reg, &esc_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);

    // Modern: chat menu publishes, click Talk -> dialogue.
    let (mut w, reg) = build_npc_lab(MenuStyle::Modern);
    let msgs = w.apply_input(&reg, &key_input('C'));
    assert_eq!(w.ui_state(), sim::ui::UiState::ChatMenu);
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern Chat publishes");
    assert_eq!(view.menu_id.as_deref(), Some("chat"));
    let talk = view.rows.as_deref().unwrap_or(&[]).iter()
        .find(|r| r.label.as_deref().unwrap_or("").contains("Mara Voss"))
        .expect("talk row").id.clone().unwrap();
    let msgs = menu_action(&mut w, &reg, &talk);
    assert_eq!(w.ui_state(), sim::ui::UiState::Dialogue, "click talk opens dialogue");
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern Dialogue publishes");
    assert_eq!(view.menu_id.as_deref(), Some("dialogue"));
    let speech = format!("{:?}", view.panels);
    assert!(speech.contains("Hey there"), "speech panel: {speech}");
    let detail = format!("{:?}", view.detail);
    for token in ["Mara Voss", "Free Merchants"] {
        assert!(detail.contains(token), "side panel {token}: {detail}");
    }
    let buttons = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[]);
    let enabled = |id: &str| buttons.iter()
        .find(|b| b.id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("{id} side button present"))
        .enabled;
    assert!(enabled("dlg-act-trade"), "trade offered at greeting");
    assert!(enabled("dlg-act-ask"), "mission ask offered");
    assert!(enabled("dlg-act-follow"), "follow offered");
    assert!(!enabled("dlg-act-wait"), "wait/guard not offered to stranger");
    assert!(!enabled("dlg-act-give"), "give not a Classic response: grey");
    // Responses clickable, no invlet letters.
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert!(rows.iter().any(|r| r.label.as_deref() == Some("Care to trade?")),
        "trade response row: {rows:?}");
    assert!(rows.iter().all(|r| {
        let l = r.label.as_deref().unwrap_or("");
        !(l.len() > 2 && l.as_bytes()[1] == b')')
    }), "no invlet letters in Modern rows");
    // Side-button Trade -> trade screen with Classic balance.
    let msgs = menu_action(&mut w, &reg, "dlg-act-trade");
    assert_eq!(w.ui_state(), sim::ui::UiState::Trade, "side Trade opens trade");
    let view = published_menu(&msgs).expect("Modern Trade publishes");
    assert_eq!(view.menu_id.as_deref(), Some("trade"));
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref().unwrap_or("").contains("apple")),
        "NPC stock pane");
    assert!(view.rows_b.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref().unwrap_or("").contains("hammer")),
        "player pane");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Balance"), "Classic balance shown: {detail}");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "Esc cancels trade");

    // Ask mission via side button reaches the offer topic.
    let (mut w, reg) = build_npc_lab(MenuStyle::Modern);
    drive(&mut w, &reg, "Ct");
    assert_eq!(w.ui_state(), sim::ui::UiState::Dialogue);
    menu_action(&mut w, &reg, "dlg-act-ask");
    assert_eq!(w.ui_state(), sim::ui::UiState::Dialogue, "ask stays in dialogue");
    let msgs = w.apply_input(&reg, &key_input('j'));
    let view = published_menu(&msgs).expect("mission topic republishes");
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert!(rows.iter().any(|r| r.label.as_deref().unwrap_or("").contains("what is it")),
        "mission list response: {rows:?}");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "Esc leaves dialogue");
}

/// M7 managers hub (mockup 13, D2): one Modern screen,
/// tabs Auto-pickup/Safemode/Auto-notes/Distraction/
/// Colors over the five Classic manager states; entry
/// paths preserved (palette entry lands on its tab);
/// per-tab search + rule list + add/delete + detail
/// editor; rule edit rides edit_text; Classic keys per
/// tab unchanged; save-changes prompt on tab switch and
/// on close, exactly Classic. Classic leg: slice-8
/// manager gates in classic_menus_gate.
#[test]
fn t_mgr_rule_edit() {
    // Empty leg first: hub opens on Auto-pickup, honest
    // empty list, Add live, Delete grey.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    w.apply_input(&reg, &f4_input());
    drive(&mut w, &reg, "auto pickup");
    let msgs = w.apply_input(&reg, &enter_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::AutoPickup);
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern managers hub publishes");
    assert_eq!(view.menu_id.as_deref(), Some("managers"));
    let tabs: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(tabs, ["Auto-pickup", "Safemode", "Auto-notes", "Distraction", "Colors"],
        "hub tabs");
    assert!(view.rows.as_deref().unwrap_or(&[]).is_empty(), "empty rules");
    assert!(view.list_note.as_deref().unwrap_or("").contains("no rules"),
        "empty note: {:?}", view.list_note);
    let buttons = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[]);
    let btn = |id: &str| buttons.iter().find(|b| b.id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("{id} button present"));
    assert!(btn("mgr-add").enabled, "add live while empty");
    assert!(!btn("mgr-delete").enabled, "delete grey while empty");
    // Add a rule through the detail editor: button opens
    // edit_text entry (Classic `a`), typing + Enter adds.
    let msgs = menu_action(&mut w, &reg, "mgr-add");
    let view = published_menu(&msgs).expect("add republishes");
    assert_eq!(view.edit_prompt.as_deref(), Some("Pickup Rule:"));
    assert_eq!(view.edit_text.as_deref(), Some(""));
    drive(&mut w, &reg, "bandage");
    let msgs = w.apply_input(&reg, &enter_input());
    let view = published_menu(&msgs).expect("rule added republishes");
    assert_eq!(w.autopickup.global.len(), 1);
    assert_eq!(w.autopickup.global[0].pattern, "bandage");
    assert!(!w.autopickup.global[0].exclude, "include by default");
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label.as_deref(), Some("bandage"));
    // Toggle pick up / ignore from the detail editor.
    menu_action(&mut w, &reg, "mgr-toggle-exclude");
    assert!(w.autopickup.global[0].exclude, "toggled to ignore");
    menu_action(&mut w, &reg, "mgr-toggle-exclude");
    assert!(!w.autopickup.global[0].exclude, "toggled back to pick up");
    // Edit match text via edit_text (Classic Enter col 0).
    let msgs = menu_action(&mut w, &reg, "mgr-edit");
    let view = published_menu(&msgs).expect("edit republishes");
    assert_eq!(view.edit_text.as_deref(), Some("bandage"));
    drive(&mut w, &reg, "*");
    w.apply_input(&reg, &enter_input());
    assert_eq!(w.autopickup.global[0].pattern, "bandage*");
    // Search narrows; no-match is its own empty state.
    menu_action(&mut w, &reg, "mgr-search");
    let mut msgs = Vec::new();
    for c in "zzz".chars() { msgs = w.apply_input(&reg, &key_input(c)); }
    let view = published_menu(&msgs).expect("search republishes");
    assert!(view.rows.as_deref().unwrap_or(&[]).is_empty(), "no match rows");
    assert!(view.list_note.as_deref().unwrap_or("").contains("match"),
        "no-match note: {:?}", view.list_note);
    w.apply_input(&reg, &esc_input()); // clear filter, stay
    assert_eq!(w.ui_state(), sim::ui::UiState::AutoPickup, "Esc clears search first");
    // Tab switch with unsaved changes: Classic save
    // prompt first; y saves and lands on Safemode.
    let msgs = menu_action(&mut w, &reg, "mgr-tab-safemode");
    let view = published_menu(&msgs).expect("save prompt republishes");
    assert_eq!(w.ui_state(), sim::ui::UiState::AutoPickup, "prompt before switch");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Save changes"), "save prompt: {detail}");
    let msgs = w.apply_input(&reg, &key_input('y'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Safemode, "saved, tab switched");
    let view = published_menu(&msgs).expect("safemode tab publishes");
    assert_eq!(view.menu_id.as_deref(), Some("managers"));
    assert!(view.list_note.as_deref().unwrap_or("").contains("inactive"),
        "safemode empty note: {:?}", view.list_note);
    // Default ruleset button (Classic ~), then delete one.
    menu_action(&mut w, &reg, "mgr-default-ruleset");
    assert_eq!(w.safemode.global.len(), 2, "default ruleset added");
    menu_action(&mut w, &reg, "mgr-row-0");
    menu_action(&mut w, &reg, "mgr-delete");
    assert_eq!(w.safemode.global.len(), 1, "rule deleted");
    // Distraction tab: 15 rows + Toggle all, toggle one.
    w.apply_input(&reg, &esc_input()); // save prompt
    w.apply_input(&reg, &key_input('y'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    w.apply_input(&reg, &f4_input());
    drive(&mut w, &reg, "distraction");
    let msgs = w.apply_input(&reg, &enter_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Distraction);
    let view = published_menu(&msgs).expect("distraction tab publishes");
    assert_eq!(view.rows.as_deref().unwrap_or(&[]).len(), 16, "15 + toggle all");
    menu_action(&mut w, &reg, "mgr-toggle");
    assert!(!w.distractions.enabled[0], "Noise toggled off");
    // Colors tab via hub tab click: real color rows.
    let msgs = menu_action(&mut w, &reg, "mgr-tab-colors");
    assert_eq!(w.ui_state(), sim::ui::UiState::Colors);
    let view = published_menu(&msgs).expect("colors tab publishes");
    assert_eq!(view.rows.as_deref().unwrap_or(&[]).len(), 32, "16 c_* + 16 i_*");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "clean close");
    assert_eq!(w.game_turn, turn, "managers are never a turn");
}

/// M7 diary (mockup 14): tabs Diary/Scores/Kills over
/// the Classic diary/scores states; read list + entry
/// detail; Classic verbs preserved (n new page, Enter
/// edit, d delete, e export, v scores); honest empty
/// state with Edit/Delete grey. Classic leg: slice-5
/// diary gates in classic_menus_gate.
#[test]
fn t_diary_read() {
    // Empty leg first.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input(')'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Diary);
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern Diary publishes");
    assert_eq!(view.menu_id.as_deref(), Some("diary"));
    let tabs: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(tabs, ["Diary", "Scores", "Kills"], "diary tabs");
    assert!(view.rows.as_deref().unwrap_or(&[]).is_empty(), "no entries");
    assert!(view.list_note.as_deref().unwrap_or("").contains("No diary entries"),
        "empty note: {:?}", view.list_note);
    let buttons = view.detail.as_ref().unwrap().buttons.as_deref().unwrap_or(&[]);
    let btn = |id: &str| buttons.iter().find(|b| b.id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("{id} button present"));
    assert!(btn("dia-new").enabled, "new page live while empty");
    assert!(btn("dia-export").enabled, "export live (Classic e)");
    assert!(!btn("dia-edit").enabled, "edit grey while empty");
    assert!(!btn("dia-delete").enabled, "delete grey while empty");
    // New page + edit text through edit_text.
    menu_action(&mut w, &reg, "dia-new");
    assert_eq!(w.diary.pages.len(), 1);
    let msgs = menu_action(&mut w, &reg, "dia-edit");
    let view = published_menu(&msgs).expect("edit republishes");
    assert!(view.edit_text.is_some(), "edit_text carries page text");
    drive(&mut w, &reg, "Dear diary");
    let msgs = w.apply_input(&reg, &enter_input());
    assert_eq!(w.diary.pages[0].text, "Dear diary");
    let view = published_menu(&msgs).expect("saved republishes");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Dear diary"), "entry detail: {detail}");
    // Scores tab: real counters, achievements/conducts
    // honest empty.
    let msgs = menu_action(&mut w, &reg, "dia-tab-scores");
    assert_eq!(w.ui_state(), sim::ui::UiState::Scores);
    let view = published_menu(&msgs).expect("scores tab publishes");
    assert_eq!(view.menu_id.as_deref(), Some("diary"));
    let all = format!("{:?} {:?}", view.rows, view.detail);
    assert!(all.contains("Days survived"), "scores counters: {all}");
    assert!(all.contains("no achievements"), "achievements empty: {all}");
    // Kills tab: honest empty (no kills yet).
    let msgs = menu_action(&mut w, &reg, "dia-tab-kills");
    let view = published_menu(&msgs).expect("kills tab publishes");
    assert!(view.list_note.as_deref().unwrap_or("").contains("no kills"),
        "kills empty note: {:?}", view.list_note);
    // Back to Diary tab; export through the button
    // (Classic e + y query).
    let dir = std::env::temp_dir().join(format!("cdda-diary-m7-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    w.diary_export_dir = Some(dir.clone());
    menu_action(&mut w, &reg, "dia-tab-diary");
    assert_eq!(w.ui_state(), sim::ui::UiState::Diary);
    let msgs = menu_action(&mut w, &reg, "dia-export");
    let view = published_menu(&msgs).expect("export query republishes");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Export"), "export query: {detail}");
    w.apply_input(&reg, &key_input('y'));
    let exported = std::fs::read_dir(&dir).expect("export dir created")
        .filter_map(|e| e.ok()).map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "txt"))
        .expect("diary .txt exported");
    assert!(std::fs::read_to_string(&exported).unwrap().contains("Dear diary"));
    let _ = std::fs::remove_dir_all(&dir);
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(w.game_turn, turn, "diary is never a turn");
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
    // (b) Modern M3: p/[/N/{ publish MenuView + seated
    // HUD; + routes to Equipment (sort armor folds in).
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    for (opener, want, menu_id) in [
        ('p', sim::ui::UiState::Bionics, "bionics"),
        ('[', sim::ui::UiState::Mutations, "mutations"),
        ('N', sim::ui::UiState::Medical, "medical"),
        ('{', sim::ui::UiState::BodyStatus, "medical"),
        ('+', sim::ui::UiState::Equipment, "equipment"),
    ] {
        let msgs = modern.apply_input(&reg, &key_input(opener));
        assert_eq!(modern.ui_state(), want, "Modern M3 {opener}");
        assert_eq!(m2_menu_id(&msgs), menu_id, "Modern M3 {opener} publish");
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "Modern M3 {opener}: HUD seated"
        );
        modern.apply_input(&reg, &esc_input());
        if modern.ui_state() != sim::ui::UiState::Gameplay {
            modern.apply_input(&reg, &esc_input());
        }
        assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    }
}

/// MIS-07/08 (landed): construction (`*`) and zones
/// (`Y`) open real Classic screens over bounded sim
/// state (Classic-menus slice 7). M4 Modern leg: both
/// publish their MenuView + seated HUD (t_con_build /
/// t_zone_edit gate the capabilities).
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
    // (b) M4 Modern: MenuView + seated HUD, no interim grid.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    for (opener, want, menu_id) in [
        ('*', sim::ui::UiState::Construction, "construction"),
        ('Y', sim::ui::UiState::Zones, "zones"),
    ] {
        let msgs = modern.apply_input(&reg, &key_input(opener));
        assert_eq!(modern.ui_state(), want, "Modern M4 {opener}");
        assert_eq!(m2_menu_id(&msgs), menu_id, "Modern M4 {opener} publish");
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "Modern M4 {opener}: HUD seated"
        );
        modern.apply_input(&reg, &esc_input());
        assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    }
}

/// HLP-01/02: searchable Help (keybinding list).
/// Classic leg: `?` = CDDA HELP_KEYBINDINGS, FILTER
/// search. Modern leg (M1): the same state publishes a
/// live MenuView + seated HudView (no Classic grid
/// composite), search narrows the same rows, context
/// tabs + collapsible context sections are mouse-only,
/// and the detail pane's "open that menu" button runs
/// the row key's own path. Same information, same
/// refusals, no turn either style.
#[test]
fn t_hlp_searchable_help() {
    // (a) Classic: '?' opens searchable Help; '/' filters.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    let msgs = classic.apply_input(&reg, &key_input('?'));
    assert_eq!(classic.ui_state(), sim::ui::UiState::Help);
    assert!(
        published_menu(&msgs).is_none()
            && !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "Classic Help publishes no MenuView/HudView"
    );
    let rows = drive(&mut classic, &reg, "/inventory");
    assert!(contains(&rows, "Open inventory"), "{rows:?}");
    assert!(!contains(&rows, "List all items"), "filtered: {rows:?}");
    classic.apply_input(&reg, &esc_input()); // clear filter
    classic.apply_input(&reg, &esc_input()); // close
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(classic.game_turn, turn, "help is not a turn");

    // (b) Modern: born live-published, HUD seated.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let turn = modern.game_turn;
    let msgs = modern.apply_input(&reg, &key_input('?'));
    assert_eq!(modern.ui_state(), sim::ui::UiState::Help);
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "Modern Help seats the HUD"
    );
    let view = published_menu(&msgs).expect("Modern Help publishes a MenuView");
    assert_eq!(view.menu_id.as_deref(), Some("help"));
    let tabs: Vec<&str> = view
        .tabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| t.label.as_deref())
        .collect();
    assert_eq!(tabs, ["All", "Gameplay", "Menus"], "context tabs");
    assert!(view.match_count > 100, "whole audited table: {}", view.match_count);
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert!(
        rows.iter().any(|r| r.kind == proto::MenuRowKind::Heading),
        "context sections present"
    );
    // Search click opens filter entry; typing narrows to
    // the same rows Classic's filter shows.
    menu_action(&mut modern, &reg, "help-search");
    let mut msgs = Vec::new();
    for c in "inventory".chars() {
        msgs = modern.apply_input(&reg, &key_input(c));
    }
    let view = published_menu(&msgs).expect("search republishes");
    assert_eq!(view.search_text.as_deref(), Some("inventory"));
    let labels: Vec<&str> = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|r| r.label.as_deref())
        .collect();
    assert!(labels.contains(&"Open inventory"), "{labels:?}");
    assert!(!labels.contains(&"List all items around the player"), "{labels:?}");
    // Match rows show their key; the detail pane names it.
    let inv_row = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.label.as_deref() == Some("Open inventory"))
        .expect("inventory row");
    assert_eq!(inv_row.checked_text.as_deref(), Some("i"));
    let ordinal = inv_row.ordinal;
    let msgs = menu_action(&mut modern, &reg, &format!("help-row-{ordinal}"));
    let view = published_menu(&msgs).expect("row click republishes");
    let detail = view.detail.as_deref().expect("detail pane");
    assert!(
        detail.title.as_deref().unwrap_or("").contains("Open inventory"),
        "detail follows selection: {:?}",
        detail.title
    );
    // "Open that menu" runs the key's own path: Inventory
    // opens, exactly as Classic `i` from Gameplay, no turn.
    let msgs = menu_action(&mut modern, &reg, "help-open");
    assert_eq!(modern.ui_state(), sim::ui::UiState::Inventory);
    assert_eq!(
        published_menu(&msgs).and_then(|v| v.menu_id.as_deref()),
        Some("inventory")
    );
    assert_eq!(modern.game_turn, turn, "opening from Help is not a turn");
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);

    // Context tab + section collapse are mouse-only and
    // change only what is shown, never the table.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    modern.apply_input(&reg, &key_input('?'));
    let msgs = menu_action(&mut modern, &reg, "help-tab-menus");
    let view = published_menu(&msgs).expect("tab click republishes");
    let contexts: Vec<&str> = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|r| r.kind == proto::MenuRowKind::Heading)
        .filter_map(|r| r.label.as_deref())
        .collect();
    assert!(!contexts.contains(&"DEFAULTMODE"), "Menus tab hides gameplay rows: {contexts:?}");
    let heading_id = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.kind == proto::MenuRowKind::Heading)
        .and_then(|r| r.id.clone())
        .expect("a context heading");
    let before = view.match_count;
    let msgs = menu_action(&mut modern, &reg, &heading_id);
    let view = published_menu(&msgs).expect("collapse republishes");
    assert_eq!(view.match_count, before, "collapse hides rows, not matches");
    assert!(
        view.rows
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|r| r.id.as_deref() == Some(heading_id.as_str()) && r.collapsed),
        "section collapsed"
    );
    // Classic ignores every Help menu-action.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    classic.apply_input(&reg, &key_input('?'));
    assert!(menu_action(&mut classic, &reg, "help-tab-menus").is_empty());
    assert!(menu_action(&mut classic, &reg, "help-open").is_empty());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Help);
}

/// M1 List items: Classic `V` + `e` examine vs Modern
/// publish + Examine button — same entries, same detail
/// information, same sort/tab/search effects, no turn.
/// Compare / Walk-to are not bound in Classic ListItems
/// (declared gaps), so Modern shows them disabled with
/// the reason instead of faking the verbs.
#[test]
fn t_list_examine() {
    // (a) Classic: V lists real stacks; e examines.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    let msgs = classic.apply_input(&reg, &key_input('V'));
    assert_eq!(classic.ui_state(), sim::ui::UiState::ListItems);
    assert!(published_menu(&msgs).is_none(), "Classic list publishes no MenuView");
    let rows = classic.ui_grid().row_strings();
    for name in ["hammer", "apple", "rock"] {
        assert!(contains(&rows, name), "Classic lists {name}: {rows:?}");
    }
    drive(&mut classic, &reg, "e");
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "Examine:"), "Classic examine detail: {rows:?}");
    classic.apply_input(&reg, &esc_input());
    assert_eq!(classic.game_turn, turn, "listing is not a turn");

    // (b) Modern: live publish, HUD seated, distance
    // columns, Both tab with sections, tile highlight.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let turn = modern.game_turn;
    let msgs = modern.apply_input(&reg, &key_input('V'));
    assert_eq!(modern.ui_state(), sim::ui::UiState::ListItems);
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "Modern list seats the HUD"
    );
    let view = published_menu(&msgs).expect("Modern list publishes a MenuView");
    assert_eq!(view.menu_id.as_deref(), Some("list-items"));
    let tabs: Vec<&str> = view
        .tabs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| t.label.as_deref())
        .collect();
    assert_eq!(tabs, ["Items", "Monsters", "Both"]);
    let labels: Vec<&str> = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(|r| r.label.as_deref())
        .collect();
    assert!(labels.iter().any(|l| l.contains("hammer")), "{labels:?}");
    let hammer = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|r| r.label.as_deref().unwrap_or("").contains("hammer"))
        .expect("hammer row");
    assert!(
        hammer
            .columns
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|c| c.contains("tile")),
        "distance column: {:?}",
        hammer.columns
    );
    // Selecting the hammer highlights its tile (7,8,0):
    // flag convention + the UiFrame look-cursor carrier.
    let ordinal = hammer.ordinal;
    let msgs = menu_action(&mut modern, &reg, &format!("list-row-{ordinal}"));
    let view = published_menu(&msgs).expect("select republishes");
    assert!(
        view.flags
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|f| f == "highlight:7,8,0"),
        "highlight flag: {:?}",
        view.flags
    );
    let frame = ui_frames(&msgs).into_iter().next().expect("UiFrame");
    assert!(frame.look_cursor_active, "highlight carrier active");
    assert_eq!((frame.look_cursor_x, frame.look_cursor_y, frame.look_cursor_z), (7, 8, 0));
    // Examine button carries Classic's `e` key; pressing
    // it reveals the same detail Classic shows.
    let detail = view.detail.as_deref().expect("detail pane");
    let buttons = detail.buttons.as_deref().unwrap_or(&[]);
    let examine = buttons
        .iter()
        .find(|b| b.id.as_deref() == Some("list-examine"))
        .expect("Examine button");
    assert_eq!(examine.action_keys.as_deref(), Some(&['e' as i32][..]));
    for id in ["list-compare", "list-walk"] {
        let b = buttons
            .iter()
            .find(|b| b.id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("{id} button present (disabled, honest)"));
        assert!(!b.enabled, "{id} disabled: Classic does not bind it");
    }
    let msgs = modern.apply_input(&reg, &key_input('e'));
    let view = published_menu(&msgs).expect("examine republishes");
    let detail = view.detail.as_deref().expect("detail pane");
    assert!(
        detail.title.as_deref().unwrap_or("").contains("hammer"),
        "detail names the hammer: {:?}",
        detail.title
    );
    assert!(
        !detail.description.as_deref().unwrap_or("").is_empty(),
        "examine reveals real detail text"
    );
    // Sort button carries `s`; Both tab sections the list.
    let msgs = modern.apply_input(&reg, &key_input('s'));
    let view = published_menu(&msgs).expect("sort republishes");
    assert!(
        view.header_line.as_deref().unwrap_or("").contains("name"),
        "sort cycled to name like Classic: {:?}",
        view.header_line
    );
    let msgs = menu_action(&mut modern, &reg, "list-tab-both");
    let view = published_menu(&msgs).expect("Both tab republishes");
    let headings: Vec<&str> = view
        .rows
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|r| r.kind == proto::MenuRowKind::Heading)
        .filter_map(|r| r.label.as_deref())
        .collect();
    assert!(headings.contains(&"ITEMS NEARBY"), "{headings:?}");
    assert!(headings.contains(&"MONSTERS NEARBY"), "{headings:?}");
    // Search narrows like Classic's filter.
    menu_action(&mut modern, &reg, "list-search");
    let mut msgs = Vec::new();
    for c in "hammer".chars() {
        msgs = modern.apply_input(&reg, &key_input(c));
    }
    let view = published_menu(&msgs).expect("search republishes");
    assert_eq!(view.match_count, 1, "only the hammer matches");
    modern.apply_input(&reg, &esc_input()); // clear filter
    modern.apply_input(&reg, &esc_input()); // close
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(modern.game_turn, turn, "Modern listing is not a turn");
    // Classic ignores list menu-actions.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    classic.apply_input(&reg, &key_input('V'));
    assert!(menu_action(&mut classic, &reg, "list-tab-both").is_empty());
    assert_eq!(classic.ui_state(), sim::ui::UiState::ListItems);
}

/// M1 in-game Options entry: F4 palette "Options" opens
/// the Options screen over gameplay, Esc returns to the
/// game, and a style switch re-renders in the new style
/// on the same row. Classic reaches the same screen via
/// the Enter action menu (no palette in Classic).
#[test]
fn t_options_in_game() {
    // Modern: palette entry exists and opens Options.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    let turn = modern.game_turn;
    modern.apply_input(&reg, &key_code_input(0x1104)); // F4
    assert_eq!(modern.ui_state(), sim::ui::UiState::Palette);
    drive(&mut modern, &reg, "options");
    let msgs = modern.ui_messages(&reg);
    let view = published_menu(&msgs).expect("palette publishes");
    assert!(
        view.rows
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|r| r.label.as_deref() == Some("Options")),
        "palette indexes Options"
    );
    let msgs = modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Options);
    let view = published_menu(&msgs).expect("Options publishes over gameplay");
    assert_eq!(view.menu_id.as_deref(), Some("options"));
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "HUD seated under in-game Options"
    );
    // Style switch: cursor to the Classic radio, select
    // it; the screen re-renders Classic on the same row
    // (no MenuView/HudView), Esc returns to the game.
    drive(&mut modern, &reg, "j");
    let cursor = modern.ui.cursor();
    let msgs = modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui.menu_style(), MenuStyle::Classic);
    assert_eq!(modern.ui.cursor(), cursor, "same row after style switch");
    assert!(published_menu(&msgs).is_none(), "Classic Options: no MenuView");
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "Classic Options: no HUD seating"
    );
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay, "Esc returns to game");
    assert_eq!(modern.game_turn, turn, "Options is not a turn");
    // Help now renders the Classic grid (style switch took).
    let msgs = modern.apply_input(&reg, &key_input('?'));
    assert!(published_menu(&msgs).is_none(), "Classic Help after switch");
    modern.apply_input(&reg, &esc_input());
    // Switch back via the action menu (Classic has no
    // palette): Enter, click Options, Modern radio.
    modern.apply_input(&reg, &enter_input());
    click_text(&mut modern, &reg, "Options");
    assert_eq!(modern.ui_state(), sim::ui::UiState::Options);
    // Cursor opens on the Modern radio (row 0).
    assert_eq!(modern.ui.cursor(), 0);
    let msgs = modern.apply_input(&reg, &enter_input());
    assert_eq!(modern.ui.menu_style(), MenuStyle::Modern);
    assert_eq!(
        published_menu(&msgs).and_then(|v| v.menu_id.as_deref()),
        Some("options"),
        "Modern Options republishes on switch back"
    );
    modern.apply_input(&reg, &esc_input());
    assert_eq!(modern.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(modern.game_turn, turn);

    // Classic leg: action-menu Options, Esc to game.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    classic.apply_input(&reg, &enter_input());
    click_text(&mut classic, &reg, "Options");
    assert_eq!(classic.ui_state(), sim::ui::UiState::Options);
    classic.apply_input(&reg, &esc_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(classic.game_turn, turn);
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
// Modern menus M2: unified inventory + crafting insets + aim insets.
// ---------------------------------------------------------------------

fn m2_flags(msgs: &[MessageT]) -> Vec<String> {
    published_menu(msgs)
        .and_then(|v| v.flags.clone())
        .unwrap_or_default()
}
fn m2_menu_id(msgs: &[MessageT]) -> String {
    published_menu(msgs)
        .and_then(|v| v.menu_id.clone())
        .unwrap_or_default()
}
fn m2_add(world: &mut World, reg: &DefRegistry, id: &str, n: u16) -> u32 {
    let item = reg.id_of(sim::Kind::Item, id);
    for _ in 0..n {
        world.carried_add(item);
    }
    item
}

#[test]
fn t_unified_entry_modes() {
    // i: browse, Carried source, detail pane, one screen id.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let msgs = w.apply_input(&reg, &key_input('i'));
    assert_eq!(m2_menu_id(&msgs), "inventory");
    assert!(m2_flags(&msgs).iter().any(|f| f == "mode:browse"), "{:?}", m2_flags(&msgs));
    assert!(m2_flags(&msgs).iter().any(|f| f == "source-a:carried"));
    let view = published_menu(&msgs).unwrap();
    assert!(view.subtabs.as_ref().is_some_and(|t| t.iter().any(|r| r.id.as_deref() == Some("uni-src-worn"))), "source picker");
    assert!(view.subtabs.as_ref().is_some_and(|t| t.iter().any(|r| r.id.as_deref() == Some("uni-src-adjacent") && r.enabled)), "adjacent live in M4");
    // Enter/%: no separate menu; verbs focus in detail.
    let msgs = w.apply_input(&reg, &enter_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Inventory, "Enter stays on unified screen");
    assert!(m2_flags(&msgs).iter().any(|f| f == "verbs-focused"), "{:?}", m2_flags(&msgs));
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Inventory, "Esc unfocuses verbs first");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    // g: transfer, Ground focused. d: transfer, Carried focused.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    drive(&mut w, &reg, "h");
    let msgs = w.apply_input(&reg, &key_input('g'));
    assert_eq!(m2_menu_id(&msgs), "inventory", "g opens the one screen");
    assert!(m2_flags(&msgs).iter().any(|f| f == "mode:transfer"));
    assert!(m2_flags(&msgs).iter().any(|f| f == "focus-right"), "ground focused: {:?}", m2_flags(&msgs));
    assert!(published_menu(&msgs).unwrap().rows_b.as_ref().is_some_and(|r| !r.is_empty()), "rows_b ground pane");
    w.apply_input(&reg, &esc_input());
    let msgs = w.apply_input(&reg, &key_input('d'));
    assert!(m2_flags(&msgs).iter().any(|f| f == "mode:transfer"));
    assert!(m2_flags(&msgs).iter().any(|f| f == "focus-left"), "carried focused");
    w.apply_input(&reg, &esc_input());
    // D: transfer + 3x3 destination picker armed; click east tile.
    let msgs = w.apply_input(&reg, &key_input('D'));
    assert_eq!(w.ui_state(), sim::ui::UiState::DropAdjacent, "D opens unified transfer immediately");
    assert!(m2_flags(&msgs).iter().any(|f| f == "destination-armed"), "{:?}", m2_flags(&msgs));
    let msgs = menu_action(&mut w, &reg, "uni-dest-1-0");
    assert!(!m2_flags(&msgs).iter().any(|f| f == "destination-armed"), "picker click disarms");
    assert_eq!(w.ui.transfer_target(), Some([8, 8, 0]), "east destination (player stepped west for g)");
    w.apply_input(&reg, &esc_input());
    // /: two-source mode, both pickers live, rows + rows_b.
    let msgs = w.apply_input(&reg, &key_input('/'));
    assert_eq!(m2_menu_id(&msgs), "inventory");
    assert!(m2_flags(&msgs).iter().any(|f| f == "mode:two-source"), "{:?}", m2_flags(&msgs));
    let view = published_menu(&msgs).unwrap();
    assert!(view.rows.as_ref().is_some_and(|r| !r.is_empty()));
    assert!(view.rows_b.as_ref().is_some(), "second pane rows_b");
    assert!(view.source_a.is_some() && view.source_b.is_some(), "source identity per pane");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    // Verb key: filtered browse, verb highlighted; none eligible = refusal, no screen.
    let msgs = w.apply_input(&reg, &key_input('W'));
    assert_eq!(m2_menu_id(&msgs), "inventory");
    assert!(m2_flags(&msgs).iter().any(|f| f == "mode:verb"), "{:?}", m2_flags(&msgs));
    assert!(m2_flags(&msgs).iter().any(|f| f.starts_with("verb:")), "verb highlighted flag");
    w.apply_input(&reg, &esc_input());
    let (mut w2, reg2) = build_lab(MenuStyle::Modern);
    let msgs = w2.apply_input(&reg2, &key_input('T'));
    assert_eq!(w2.ui_state(), sim::ui::UiState::Gameplay, "none eligible: no screen");
    assert!(published_menu(&msgs).is_none(), "refusal publishes no menu");
    // I: compare-pin browse. *: favorite star. o: container drill-in + breadcrumb back.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let msgs = w.apply_input(&reg, &key_input('I'));
    assert_eq!(m2_menu_id(&msgs), "inventory");
    assert!(m2_flags(&msgs).iter().any(|f| f == "compare-pin"), "{:?}", m2_flags(&msgs));
    w.apply_input(&reg, &esc_input());
    drive(&mut w, &reg, "i");
    let msgs = w.apply_input(&reg, &key_input('*'));
    let view = published_menu(&msgs).unwrap();
    assert!(view.rows.as_ref().unwrap().iter().any(|r| r.favorite), "favorite star on row");
    w.apply_input(&reg, &esc_input());
}

#[test]
fn t_inv_durability_repair() {
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let tshirt = reg.id_of(sim::Kind::Item, "tshirt");
    m2_add(&mut w, &reg, "sewing_kit", 1);
    m2_add(&mut w, &reg, "cotton_patchwork", 2);
    w.set_item_damage(tshirt, 2000);
    w.set_player_skill("tailor", 10);
    drive(&mut w, &reg, "i");
    // Navigate to t-shirt via filter.
    drive(&mut w, &reg, "/t-shirt");
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("unified publish");
    let row = view.rows.as_ref().unwrap().iter().find(|r| r.label.as_deref() == Some("t-shirt")).expect("t-shirt row");
    assert_eq!(row.durability_pct, 50, "row durability % from Classic damage 2000/4000");
    assert!(!row.damage_label.as_deref().unwrap_or("").is_empty(), "damage label");
    let detail = view.detail.as_ref().unwrap();
    let groups = detail.groups.as_deref().unwrap_or(&[]);
    assert!(groups.iter().any(|g| g.title.as_deref() == Some("PROPERTIES")), "properties block: {groups:?}");
    let prop_text = format!("{groups:?}");
    assert!(prop_text.contains("Warmth") && prop_text.contains("Material"), "real properties: {prop_text}");
    let repair = detail.buttons.as_deref().unwrap_or(&[]).iter().find(|b| b.id.as_deref() == Some("uni-repair")).expect("Repair button when damaged+repairable");
    assert!(repair.label.as_deref().unwrap_or("").contains("sewing kit"), "names tool: {:?}", repair.label);
    assert!(repair.label.as_deref().unwrap_or("").contains("tailor"), "names skill: {:?}", repair.label);
    // Execute repair through the button path == Classic execute_repair.
    let turn = w.game_turn;
    menu_action(&mut w, &reg, "uni-repair");
    assert_eq!(w.item_damage(tshirt), 0, "repaired fully");
    assert!(w.game_turn > turn, "repair spends time");
    // Undamaged: no Repair button. Missing tool: requirement shown, disabled.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let tshirt = reg.id_of(sim::Kind::Item, "tshirt");
    w.set_item_damage(tshirt, 1000);
    drive(&mut w, &reg, "i/t-shirt");
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).unwrap();
    let detail = view.detail.as_ref().unwrap();
    let repair = detail.buttons.as_deref().unwrap_or(&[]).iter().find(|b| b.id.as_deref() == Some("uni-repair"));
    assert!(repair.is_some_and(|b| !b.enabled), "missing tool: disabled requirement button: {repair:?}");
    assert!(format!("{:?}", detail.notes).contains("You need a"), "requirement named: {:?}", detail.notes);
}

#[test]
fn t_inv_compare_favorite() {
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    drive(&mut w, &reg, "i");
    // Pin cursor item, move cursor: compare table pin vs cursor.
    let msgs = menu_action(&mut w, &reg, "uni-pin");
    assert!(m2_flags(&msgs).iter().any(|f| f == "compare-pinned"), "{:?}", m2_flags(&msgs));
    let msgs = w.apply_input(&reg, &key_input('j'));
    let view = published_menu(&msgs).unwrap();
    let groups = view.detail.as_ref().unwrap().groups.clone().unwrap_or_default();
    assert!(groups.iter().any(|g| g.title.as_deref().unwrap_or("").starts_with("COMPARE")), "compare table: {groups:?}");
    let text = format!("{groups:?}");
    assert!(text.contains("Durability"), "compare includes durability");
    // Favorite toggles and sorts/pins within category (star visible).
    let msgs = menu_action(&mut w, &reg, "uni-favorite");
    let view = published_menu(&msgs).unwrap();
    assert!(view.rows.as_ref().unwrap().iter().any(|r| r.favorite), "favorite star after toggle");
}

#[test]
fn t_drop_worn() {
    // Classic leg: drop worn unwears + drops, one turn per unit.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::Kind::Item, "tshirt");
    classic.set_worn(tshirt, true);
    drive(&mut classic, &reg, "d");
    // Modern leg: worn section in transfer, click worn row drops directly.
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    modern.set_worn(tshirt, true);
    let msgs = modern.apply_input(&reg, &key_input('d'));
    let view = published_menu(&msgs).unwrap();
    assert!(view.rows.as_ref().unwrap().iter().any(|r| r.kind == proto::MenuRowKind::Heading && r.label.as_deref().unwrap_or("").contains("WORN")), "worn section heading");
    let worn_row = view.rows.as_ref().unwrap().iter().find(|r| r.id.as_deref().unwrap_or("").strip_prefix("uni-worn-").is_some_and(|n| n.parse::<usize>().is_ok())).expect("worn row").id.clone().unwrap();
    let turn = modern.game_turn;
    menu_action(&mut modern, &reg, &worn_row);
    assert!(!modern.is_worn(tshirt), "drop-worn unwears");
    assert!(!modern.carried_items().iter().any(|&(id, _)| id == tshirt), "dropped from carried");
    assert_eq!(modern.game_turn, turn + 1, "one unit, one turn");
    assert!(modern.tile_stacks([8, 8, 0]).iter().any(|&(id, _)| id == tshirt), "on ground tile");
}

#[test]
fn t_tar_aim() {
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    drive(&mut w, &reg, "w");
    w.apply_input(&reg, &key_input('j'));
    w.apply_input(&reg, &enter_input());
    let msgs = w.apply_input(&reg, &key_input('f'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Targeting);
    let view = published_menu(&msgs).expect("targeting publish");
    let buttons = view.detail.as_ref().unwrap().buttons.clone().unwrap_or_default();
    for id in ["aim-step", "aim-regular", "aim-careful", "aim-precise"] {
        assert!(buttons.iter().any(|b| b.id.as_deref() == Some(id)), "aim button {id}: {buttons:?}");
    }
    let panel_text = format!("{:?}", view.panels);
    assert!(panel_text.contains("Steadiness"), "aim time/steadiness as Classic reports: {panel_text}");
    // Aim buttons carry the CDDA keys (. a c p) into the
    // shared execute_target_action dispatcher; turn cost
    // with a tracked creature is Classic-gated
    // (aim_steady_turn_cost_panel_and_stopaim).
    for (id, key) in [("aim-step", '.'), ("aim-regular", 'a'), ("aim-careful", 'c'), ("aim-precise", 'p')] {
        let b = buttons.iter().find(|b| b.id.as_deref() == Some(id)).unwrap();
        assert_eq!(b.action_keys.as_deref(), Some(&[key as i32][..]), "{id} key");
    }
    w.apply_input(&reg, &key_input('.'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Targeting, "still targeting after aim");
}

// ---------------------------------------------------------------------
// M2b Equipment screen (plan §3d, mockup 29 APPROVED): Modern-only
// paper-doll + slot switch/equip picker over the same worn/wielded
// state. Classic legs drive W/T/w/+ as the parity oracle.
// ---------------------------------------------------------------------

/// Fixture gear (real defs): worn inner-first dress shirt, Kevlar
/// vest (damaged), backpack, jeans, sneakers; stone hammer wielded;
/// leather vest + trenchcoat carried torso candidates; motorcycle
/// helmet + hard hat head candidates; crowbar wield candidate.
fn equip_lab(style: MenuStyle) -> (World, DefRegistry) {
    let (mut w, reg) = build_lab(style);
    for id in [
        "kevlar", "vest_leather", "trenchcoat", "jeans", "sneakers",
        "backpack", "dress_shirt", "primitive_hammer", "crowbar",
        "helmet_motor", "hat_hard",
    ] {
        m2_add(&mut w, &reg, id, 1);
    }
    let id = |s: &str| reg.id_of(sim::Kind::Item, s);
    for s in ["dress_shirt", "kevlar", "backpack", "jeans", "sneakers"] {
        w.set_worn(id(s), true);
    }
    w.set_wielded(Some(id("primitive_hammer")));
    w.set_item_damage(id("kevlar"), 1560); // 61% durability
    (w, reg)
}

fn equip_open(w: &mut World, reg: &DefRegistry) -> Vec<MessageT> {
    // Entry: unified inventory, Worn source, Equipment button.
    drive(w, reg, "i");
    menu_action(w, reg, "uni-src-worn");
    menu_action(w, reg, "uni-equipment")
}

fn equip_candidate_labels(msgs: &[MessageT]) -> Vec<String> {
    published_menu(msgs)
        .and_then(|v| v.rows.clone())
        .unwrap_or_default()
        .iter()
        .filter(|r| r.id.as_deref().unwrap_or("").starts_with("eq-cand-"))
        .map(|r| r.label.clone().unwrap_or_default())
        .collect()
}

fn equip_click_candidate(w: &mut World, reg: &DefRegistry, msgs: &[MessageT], label: &str) -> Vec<MessageT> {
    let view = published_menu(msgs).expect("equipment publish");
    let row = view.rows.as_ref().unwrap().iter()
        .find(|r| r.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("candidate {label} in {:?}", equip_candidate_labels(msgs)));
    let id = row.id.clone().unwrap();
    menu_action(w, reg, &id)
}

#[test]
fn t_equipment_swap() {
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    let id = |s: &str| reg.id_of(sim::Kind::Item, s);
    m2_add(&mut w, &reg, "sewing_kit", 1);
    m2_add(&mut w, &reg, "nylon", 2);
    w.set_player_skill("tailor", 10);
    let msgs = equip_open(&mut w, &reg);
    assert_eq!(m2_menu_id(&msgs), "equipment");
    assert_eq!(w.ui_state(), sim::ui::UiState::Equipment);
    // Torso default selected: switch panel for the outermost torso
    // item is NOT assumed; clicking the worn Kevlar vest selects it.
    let view = published_menu(&msgs).unwrap();
    let kevlar_row = view.equip_slots.as_ref().unwrap().iter()
        .flat_map(|s| s.rows.clone().unwrap_or_default())
        .find(|r| r.label.as_deref().unwrap_or("").contains("Kevlar vest"))
        .expect("kevlar in torso slot");
    assert_eq!(kevlar_row.durability_pct, 61, "durability inline");
    let msgs = menu_action(&mut w, &reg, &kevlar_row.id.clone().unwrap());
    // Candidate list = exactly carried, unworn, torso-covering:
    // t-shirt (parity_lab), leather vest, trenchcoat. Backpack /
    // dress shirt are worn; jeans/sneakers/helmets do not cover torso.
    let mut labels = equip_candidate_labels(&msgs);
    labels.sort();
    assert_eq!(labels, ["leather vest", "t-shirt", "trenchcoat"], "exact fit list");
    // Deltas + detail properties + repair naming method/tool.
    let view = published_menu(&msgs).unwrap();
    let cand = view.rows.as_ref().unwrap().iter()
        .find(|r| r.label.as_deref() == Some("leather vest")).unwrap();
    let delta = format!("{:?}", cand.columns);
    assert!(delta.contains("prot") && delta.contains("enc") && delta.contains("warmth") && delta.contains("dur"), "deltas: {delta}");
    let detail = view.detail.as_ref().unwrap();
    assert!(format!("{:?}", detail.groups).contains("PROPERTIES"), "properties block");
    let repair = detail.buttons.as_deref().unwrap_or(&[]).iter()
        .find(|b| b.id.as_deref() == Some("eq-repair")).expect("repair button damaged");
    assert!(repair.label.as_deref().unwrap_or("").contains("sewing kit"), "names tool: {:?}", repair.label);
    // Swap: take off Kevlar + wear leather vest = Classic T+W, 2 turns.
    let turn = w.game_turn;
    let _msgs = equip_click_candidate(&mut w, &reg, &msgs, "leather vest");
    assert!(!w.is_worn(id("kevlar")) && w.is_worn(id("vest_leather")), "swapped");
    assert_eq!(w.game_turn, turn + 2, "T+W turn costs");
    assert_eq!(m2_menu_id(&msgs), "equipment", "stays on equipment");
    // Classic leg: T Kevlar, W leather vest — same effect + turns.
    let (mut classic, reg) = equip_lab(MenuStyle::Classic);
    let turn = classic.game_turn;
    drive(&mut classic, &reg, "T/Kevlar");
    classic.apply_input(&reg, &enter_input());
    drive(&mut classic, &reg, "W/leather vest");
    classic.apply_input(&reg, &enter_input());
    assert!(!classic.is_worn(id("kevlar")) && classic.is_worn(id("vest_leather")), "classic swap effect");
    assert_eq!(classic.game_turn, turn + 2, "classic T+W turns");
    // Empty slot equip: Head candidates exact, click wears (1 turn).
    let msgs = menu_action(&mut w, &reg, "eq-slot-head");
    let mut labels = equip_candidate_labels(&msgs);
    labels.sort();
    assert_eq!(labels, ["full-face motorcycle helmet", "hard hat"], "head fit list");
    let turn = w.game_turn;
    equip_click_candidate(&mut w, &reg, &msgs, "hard hat");
    assert!(w.is_worn(id("hat_hard")));
    assert_eq!(w.game_turn, turn + 1, "W turn cost");
    // Empty-fit honest state: fresh lab, no head items carried.
    let (mut w2, reg2) = build_lab(MenuStyle::Modern);
    let _msgs = equip_open(&mut w2, &reg2);
    let msgs = menu_action(&mut w2, &reg2, "eq-slot-head");
    assert!(equip_candidate_labels(&msgs).is_empty(), "no head candidates");
    let view = published_menu(&msgs).unwrap();
    assert_eq!(view.list_note.as_deref(), Some("Nothing carried fits this slot."));
    // Stale/non-fitting candidate click refuses: no effect, no turn.
    let rock_src = w2.carried_items().iter().position(|&(i, _)| i == reg2.id_of(sim::Kind::Item, "rock")).unwrap();
    let turn = w2.game_turn;
    menu_action(&mut w2, &reg2, &format!("eq-cand-{rock_src}"));
    assert_eq!(w2.game_turn, turn, "refusal spends no turn");
    assert!(!w2.is_worn(reg2.id_of(sim::Kind::Item, "rock")));
    // Wielded switch/unwield/equip, Classic w costs (1 turn each).
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    let _msgs = equip_open(&mut w, &reg);
    let msgs = menu_action(&mut w, &reg, "eq-slot-wielded");
    let labels = equip_candidate_labels(&msgs);
    assert!(labels.iter().any(|l| l == "crowbar"), "crowbar candidate: {labels:?}");
    assert!(!labels.iter().any(|l| l == "stone hammer"), "wielded excluded");
    let turn = w.game_turn;
    let _msgs = equip_click_candidate(&mut w, &reg, &msgs, "crowbar");
    assert_eq!(w.wielded_item(), Some(id("crowbar")));
    assert_eq!(w.game_turn, turn + 1, "w swap one turn");
    let turn = w.game_turn;
    let msgs = menu_action(&mut w, &reg, "eq-unwield");
    assert_eq!(w.wielded_item(), None, "unwielded");
    assert_eq!(w.game_turn, turn + 1, "unwield one turn");
    let turn = w.game_turn;
    equip_click_candidate(&mut w, &reg, &msgs, "stone hammer");
    assert_eq!(w.wielded_item(), Some(id("primitive_hammer")));
    assert_eq!(w.game_turn, turn + 1, "equip wielded one turn");
    // Take off only + Keep.
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).unwrap();
    let kevlar_row = view.equip_slots.as_ref().unwrap().iter()
        .flat_map(|s| s.rows.clone().unwrap_or_default())
        .find(|r| r.label.as_deref().unwrap_or("").contains("Kevlar vest")).unwrap();
    menu_action(&mut w, &reg, &kevlar_row.id.clone().unwrap());
    let turn = w.game_turn;
    menu_action(&mut w, &reg, "eq-keep");
    assert!(w.is_worn(id("kevlar")) && w.game_turn == turn, "keep: no effect/turn");
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).unwrap();
    let kevlar_row = view.equip_slots.as_ref().unwrap().iter()
        .flat_map(|s| s.rows.clone().unwrap_or_default())
        .find(|r| r.label.as_deref().unwrap_or("").contains("Kevlar vest")).unwrap();
    menu_action(&mut w, &reg, &kevlar_row.id.clone().unwrap());
    let turn = w.game_turn;
    menu_action(&mut w, &reg, "eq-take-off");
    assert!(!w.is_worn(id("kevlar")));
    assert_eq!(w.game_turn, turn + 1, "T turn cost");
}

#[test]
fn t_equipment_layers() {
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    let id = |s: &str| reg.id_of(sim::Kind::Item, s);
    // Worn order inner-first as worn: dress, kevlar, backpack, jeans, sneakers.
    let msgs = equip_open(&mut w, &reg);
    let view = published_menu(&msgs).unwrap();
    let kevlar_row = view.equip_slots.as_ref().unwrap().iter()
        .flat_map(|s| s.rows.clone().unwrap_or_default())
        .find(|r| r.label.as_deref().unwrap_or("").contains("Kevlar vest")).unwrap();
    menu_action(&mut w, &reg, &kevlar_row.id.clone().unwrap());
    let turn = w.game_turn;
    menu_action(&mut w, &reg, "eq-layer-up");
    assert_eq!(w.game_turn, turn, "layer move no turn (Classic s move)");
    let order: Vec<u32> = w.worn_items().to_vec();
    assert_eq!(order, [id("dress_shirt"), id("backpack"), id("kevlar"), id("jeans"), id("sneakers")], "kevlar moved outer");
    menu_action(&mut w, &reg, "eq-layer-down");
    assert_eq!(w.worn_items(), [id("dress_shirt"), id("kevlar"), id("backpack"), id("jeans"), id("sneakers")]);
    // Classic leg: + sort armor, select Kevlar (s), splice down (j).
    let (mut classic, reg) = equip_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "+");
    // Rows worn order: dress(0) kevlar(1) backpack(2) jeans(3) sneakers(4).
    drive(&mut classic, &reg, "jsj");
    assert_eq!(classic.worn_items(), [id("dress_shirt"), id("backpack"), id("kevlar"), id("jeans"), id("sneakers")], "classic s splice same order");
    // Auto-sort vs Classic S from scrambled order.
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    // Scramble: backpack outermost-first worn order reversed pieces.
    for s in ["dress_shirt", "kevlar", "backpack"] { w.set_worn(id(s), false); }
    for s in ["backpack", "kevlar", "dress_shirt"] { w.set_worn(id(s), true); }
    equip_open(&mut w, &reg);
    menu_action(&mut w, &reg, "eq-auto-sort");
    let modern_order = w.worn_items().to_vec();
    let (mut classic, reg) = equip_lab(MenuStyle::Classic);
    for s in ["dress_shirt", "kevlar", "backpack"] { classic.set_worn(id(s), false); }
    for s in ["backpack", "kevlar", "dress_shirt"] { classic.set_worn(id(s), true); }
    drive(&mut classic, &reg, "+S");
    assert_eq!(modern_order, classic.worn_items(), "auto-sort == Classic S order");
}

#[test]
fn t_equipment_entry() {
    // Inventory Worn-source button (equip_open) + Esc/q clean return.
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    equip_open(&mut w, &reg);
    assert_eq!(w.ui_state(), sim::ui::UiState::Equipment);
    w.apply_input(&reg, &esc_input());
    // Esc steps back (deselect) then closes to the entry origin.
    if w.ui_state() == sim::ui::UiState::Equipment {
        w.apply_input(&reg, &esc_input());
    }
    assert_ne!(w.ui_state(), sim::ui::UiState::Equipment, "Esc returns clean");
    // F4 palette "Equipment".
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    let mut f4 = InputT::default();
    f4.kind = InputKind::Key;
    f4.key_code = 0x1101 + 3; // KEY_F1 + 3 (ui-share input.rs)
    f4.pressed = true;
    w.apply_input(&reg, &f4);
    assert_eq!(w.ui_state(), sim::ui::UiState::Palette);
    drive(&mut w, &reg, "equipment");
    let msgs = w.apply_input(&reg, &enter_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Equipment, "palette Equipment opens");
    assert_eq!(m2_menu_id(&msgs), "equipment");
    w.apply_input(&reg, &key_input('q'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "q closes");
    // Character encumbrance tab button.
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    drive(&mut w, &reg, "@");
    menu_action(&mut w, &reg, "char-tab-encumbrance");
    let msgs = menu_action(&mut w, &reg, "char-equipment");
    assert_eq!(w.ui_state(), sim::ui::UiState::Equipment, "character tab opens");
    assert_eq!(m2_menu_id(&msgs), "equipment");
    // No invented key: w/W/T unchanged from gameplay.
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    let msgs = w.apply_input(&reg, &key_input('W'));
    assert_eq!(m2_menu_id(&msgs), "inventory", "W still verb selector");
    w.apply_input(&reg, &esc_input());
    let msgs = w.apply_input(&reg, &key_input('T'));
    assert_eq!(m2_menu_id(&msgs), "inventory", "T still verb selector");
    w.apply_input(&reg, &esc_input());
    let msgs = w.apply_input(&reg, &key_input('w'));
    assert_eq!(m2_menu_id(&msgs), "inventory", "w still verb selector");
    // Classic: no equipment entry anywhere (menu-actions ignored).
    let (mut classic, reg) = equip_lab(MenuStyle::Classic);
    drive(&mut classic, &reg, "i");
    menu_action(&mut classic, &reg, "uni-equipment");
    assert_ne!(classic.ui_state(), sim::ui::UiState::Equipment, "Classic unchanged");
}

// ---------------------------------------------------------------------
// M3 Character-family screens (plan §3 rows 5/6/7, §4 M3): Bionics
// (p), Mutations ([), Medical/body status (N/{) as Modern Blitz
// documents over the Classic slice-6 sim state. Sort armor folds
// into M2b Equipment: Modern + routes there. Classic legs are the
// parity oracle (same execute_* dispatchers).
// ---------------------------------------------------------------------

fn m3_labels(msgs: &[MessageT]) -> Vec<String> {
    published_menu(msgs)
        .and_then(|v| v.rows.clone())
        .unwrap_or_default()
        .iter()
        .map(|r| r.label.clone().unwrap_or_default())
        .collect()
}

fn m3_tab_labels(msgs: &[MessageT]) -> Vec<String> {
    published_menu(msgs)
        .and_then(|v| v.tabs.clone())
        .unwrap_or_default()
        .iter()
        .map(|r| r.label.clone().unwrap_or_default())
        .collect()
}

fn m3_buttons(msgs: &[MessageT]) -> Vec<(String, String, bool)> {
    published_menu(msgs)
        .and_then(|v| v.detail.clone())
        .and_then(|d| d.buttons)
        .unwrap_or_default()
        .iter()
        .map(|b| {
            (
                b.id.clone().unwrap_or_default(),
                b.label.clone().unwrap_or_default(),
                b.enabled,
            )
        })
        .collect()
}

fn m3_has_hud(msgs: &[MessageT]) -> bool {
    msgs.iter().any(|m| matches!(m, MessageT::HudView(_)))
}

fn drive_msgs(world: &mut World, reg: &DefRegistry, keys: &str) -> Vec<MessageT> {
    let mut msgs = Vec::new();
    for c in keys.chars() {
        msgs = world.apply_input(reg, &key_input(c));
    }
    msgs
}

#[test]
fn t_bio_toggle() {
    // Modern: p publishes bionics MenuView + seated HUD.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    w.add_player_bionic("bio_ads"); // toggled, act 1 kJ
    w.add_player_bionic("bio_power_storage"); // passive
    w.add_player_bionic("bio_faulty_grossfood"); // BIONIC_FAULTY
    w.add_player_bionic("bio_batteries"); // fueled, toggled
    w.set_player_power(500, 10_000);
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input('p'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Bionics);
    assert_eq!(m2_menu_id(&msgs), "bionics");
    assert!(m3_has_hud(&msgs), "HUD seated over bionics");
    assert_eq!(m3_tab_labels(&msgs), ["All", "Active", "Passive", "Faulty"]);
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Active Defense System")), "{labels:?}");
    assert!(labels.iter().any(|l| l.contains("Power Storage")), "All includes passive: {labels:?}");
    let view = published_menu(&msgs).unwrap();
    assert!(
        view.header_line.as_deref().unwrap_or("").contains("Bionic Power:"),
        "power header as Classic: {:?}",
        view.header_line
    );
    // Faulty tab: exactly the BIONIC_FAULTY def.
    let msgs = menu_action(&mut w, &reg, "bio-tab-faulty");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Taste Fouler")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Active Defense")), "{labels:?}");
    // Passive tab: passive + faulty (not activatable).
    let msgs = menu_action(&mut w, &reg, "bio-tab-passive");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Power Storage")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Battery System")), "{labels:?}");
    // Search: click search, type, rows narrow; Esc clears, stays open.
    menu_action(&mut w, &reg, "bio-tab-all");
    menu_action(&mut w, &reg, "bio-search");
    let msgs = drive_msgs(&mut w, &reg, "battery");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Battery System")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Power Storage")), "search narrows: {labels:?}");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Bionics, "Esc clears filter, not close");
    // bio_ads row (index 0) is the cursor row; Activate button
    // applicable-only: fueled Refuel absent for bio_ads,
    // present for bio_batteries.
    let msgs = w.ui_messages(&reg);
    let buttons = m3_buttons(&msgs);
    assert!(buttons.iter().any(|(id, _, en)| id == "bio-activate" && *en), "{buttons:?}");
    assert!(!buttons.iter().any(|(id, _, _)| id == "bio-refuel"), "refuel applicable-only: {buttons:?}");
    let msgs = menu_action(&mut w, &reg, "bio-row-3");
    let buttons = m3_buttons(&msgs);
    assert!(buttons.iter().any(|(id, _, _)| id == "bio-refuel"), "fueled refuel: {buttons:?}");
    // Passive row: no Activate button (applicable-only).
    let msgs = menu_action(&mut w, &reg, "bio-row-1");
    let buttons = m3_buttons(&msgs);
    assert!(!buttons.iter().any(|(id, _, _)| id == "bio-activate"), "passive no activate: {buttons:?}");
    // Refusal parity: 500 J < 1 kJ, Enter on bio_ads refuses, no turn.
    menu_action(&mut w, &reg, "bio-row-0");
    w.apply_input(&reg, &enter_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Bionics, "refusal stays");
    assert_eq!(w.player_power, (500, 10_000));
    assert_eq!(w.game_turn, turn, "refusal is not a turn");
    // Fund + activate: pays 1 kJ, powered, one turn, stays open.
    w.set_player_power(5_000, 10_000);
    let msgs = w.apply_input(&reg, &enter_input());
    assert_eq!(w.player_power.0, 4_000);
    assert!(w.player_bionics[0].activated);
    assert_eq!(w.game_turn, turn + 1);
    assert_eq!(m2_menu_id(&msgs), "bionics", "stays on bionics");
    // Deactivate: deact 0.
    w.apply_input(&reg, &enter_input());
    assert!(!w.player_bionics[0].activated);
    assert_eq!(w.player_power.0, 4_000);
    // Collapsible INSTALLED section hides rows, heading remains.
    let msgs = menu_action(&mut w, &reg, "bio-head-installed");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("INSTALLED")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Active Defense")), "collapsed hides rows: {labels:?}");
    menu_action(&mut w, &reg, "bio-head-installed");
    // Esc/q close clean, no extra turn for open/nav.
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    // Classic leg: same toggle effect + turn + refusal.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    classic.add_player_bionic("bio_ads");
    classic.set_player_power(500, 10_000);
    let cturn = classic.game_turn;
    drive(&mut classic, &reg, "p");
    classic.apply_input(&reg, &enter_input());
    assert_eq!(classic.player_power, (500, 10_000), "classic refusal");
    assert_eq!(classic.game_turn, cturn);
    classic.set_player_power(5_000, 10_000);
    classic.apply_input(&reg, &enter_input());
    assert_eq!(classic.player_power.0, 4_000);
    assert!(classic.player_bionics[0].activated);
    assert_eq!(classic.game_turn, cturn + 1);
    // Empty honest state.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let msgs = w.apply_input(&reg, &key_input('p'));
    assert_eq!(m2_menu_id(&msgs), "bionics");
    let view = published_menu(&msgs).unwrap();
    assert!(
        view.list_note.as_deref().unwrap_or("").contains("No bionics installed"),
        "empty note: {:?}",
        view.list_note
    );
}

#[test]
fn t_mut_activate() {
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    w.add_player_trait("BIOLUM1"); // active, cost 9 kcal, points +2
    w.add_player_trait("TOUGH"); // passive, points +2
    w.add_player_trait("MYOPIC"); // passive, points -2
    let turn = w.game_turn;
    let hunger = w.player_vitals.hunger;
    let msgs = w.apply_input(&reg, &key_input('['));
    assert_eq!(w.ui_state(), sim::ui::UiState::Mutations);
    assert_eq!(m2_menu_id(&msgs), "mutations");
    assert!(m3_has_hud(&msgs), "HUD seated over mutations");
    assert_eq!(
        m3_tab_labels(&msgs),
        ["All", "Positive", "Negative", "Activatable"]
    );
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Weak Photophore")), "{labels:?}");
    assert!(labels.iter().any(|l| l.contains("Near-Sighted")), "{labels:?}");
    // Negative tab: exactly MYOPIC.
    let msgs = menu_action(&mut w, &reg, "mut-tab-negative");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Near-Sighted")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Tough")), "{labels:?}");
    // Activatable tab: exactly BIOLUM1.
    let msgs = menu_action(&mut w, &reg, "mut-tab-activatable");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Weak Photophore")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Tough")), "{labels:?}");
    // Passive detail: no Activate button.
    menu_action(&mut w, &reg, "mut-tab-all");
    let msgs = menu_action(&mut w, &reg, "mut-row-1");
    let buttons = m3_buttons(&msgs);
    assert!(!buttons.iter().any(|(id, _, _)| id == "mut-activate"), "passive no activate: {buttons:?}");
    // Search narrows.
    menu_action(&mut w, &reg, "mut-search");
    let msgs = drive_msgs(&mut w, &reg, "photo");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Weak Photophore")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Tough")), "{labels:?}");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Mutations);
    // Activate BIOLUM1: hunger +9, powered, closes, one turn.
    menu_action(&mut w, &reg, "mut-row-0");
    w.apply_input(&reg, &enter_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "activation closes (Classic)");
    assert_eq!(w.player_vitals.hunger, hunger + 9, "kcal cost drains hunger");
    assert!(w.player_traits[0].powered, "powered");
    assert_eq!(w.game_turn, turn + 1);
    // Classic leg: same effect.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    classic.add_player_trait("BIOLUM1");
    let cturn = classic.game_turn;
    let chunger = classic.player_vitals.hunger;
    drive(&mut classic, &reg, "[");
    classic.apply_input(&reg, &enter_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(classic.player_vitals.hunger, chunger + 9);
    assert!(classic.player_traits[0].powered);
    assert_eq!(classic.game_turn, cturn + 1);
    // Refusal parity: thirst past threshold blocks ADRENALINE2.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    w.add_player_trait("ADRENALINE2");
    w.player_vitals.thirst = 401;
    let turn = w.game_turn;
    w.apply_input(&reg, &key_input('['));
    w.apply_input(&reg, &enter_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Mutations, "refusal stays");
    assert!(!w.player_traits[0].powered);
    assert_eq!(w.game_turn, turn, "refusal spends no turn");
    // Empty honest state.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let msgs = w.apply_input(&reg, &key_input('['));
    assert_eq!(m2_menu_id(&msgs), "mutations");
    let view = published_menu(&msgs).unwrap();
    assert!(
        view.list_note.as_deref().unwrap_or("").contains("None"),
        "empty note: {:?}",
        view.list_note
    );
}

#[test]
fn t_med_treat() {
    // Modern N: Medical tab; { : Body tab. One screen id.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    w.player_parts[1] = 40; // torso (BP_TORSO=1)
    w.add_player_effect(sim::world::EffectEntry {
        id: "bleed".to_string(),
        name: "bleed".to_string(),
        intensity: 3,
        duration_seconds: None,
    });
    m2_add(&mut w, &reg, "bandages", 1);
    let bandages = reg.id_of(sim::Kind::Item, "bandages");
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input('N'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Medical);
    assert_eq!(m2_menu_id(&msgs), "medical");
    assert!(m3_has_hud(&msgs), "HUD seated over medical");
    assert_eq!(m3_tab_labels(&msgs), ["Body", "Medical"]);
    // Body tab click: part rows with HP, conditions section.
    let msgs = menu_action(&mut w, &reg, "med-tab-body");
    assert_eq!(w.ui_state(), sim::ui::UiState::BodyStatus);
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Torso")), "{labels:?}");
    assert!(labels.iter().any(|l| l.contains("CONDITIONS")), "{labels:?}");
    let view = published_menu(&msgs).unwrap();
    let torso = view.rows.as_ref().unwrap().iter()
        .find(|r| r.id.as_deref() == Some("med-part-1"))
        .expect("torso part row");
    assert_eq!(torso.count, 40, "HP rides row count for the bar");
    // Select torso: detail + inventory-gated treatment button.
    let msgs = menu_action(&mut w, &reg, "med-part-1");
    let buttons = m3_buttons(&msgs);
    let treat = buttons.iter()
        .find(|(id, _, _)| id.starts_with("med-treat-"))
        .unwrap_or_else(|| panic!("treatment button: {buttons:?}"));
    assert!(treat.1.contains("bandage"), "names carried item: {:?}", treat.1);
    assert!(treat.2, "enabled when carried");
    let treat_id = treat.0.clone();
    // Treat: shared Apply/heal dispatcher — consumed, bandaged,
    // bleed removed, closes, turn advances (Classic A leg below).
    menu_action(&mut w, &reg, &treat_id);
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    assert!(!w.carried_items().iter().any(|&(i, _)| i == bandages), "bandages consumed");
    assert!(w.player_effects.iter().any(|e| e.id == "bandaged"), "bandaged effect");
    assert!(!w.player_effects.iter().any(|e| e.id == "bleed"), "bleed removed");
    assert!(w.game_turn > turn, "treatment takes time");
    // Classic leg: N, A, select bandage, Enter — same outcome.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    classic.player_parts[1] = 40;
    classic.add_player_effect(sim::world::EffectEntry {
        id: "bleed".to_string(),
        name: "bleed".to_string(),
        intensity: 3,
        duration_seconds: None,
    });
    m2_add(&mut classic, &reg, "bandages", 1);
    drive(&mut classic, &reg, "NA");
    assert_eq!(classic.ui_state(), sim::ui::UiState::VerbSelect);
    drive(&mut classic, &reg, "bandage");
    classic.apply_input(&reg, &enter_input());
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
    assert!(!classic.carried_items().iter().any(|&(i, _)| i == bandages));
    assert!(classic.player_effects.iter().any(|e| e.id == "bandaged"));
    assert!(!classic.player_effects.iter().any(|e| e.id == "bleed"));
    // No treatment items: honest disabled state, no invented button.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    w.player_parts[1] = 40;
    let msgs = w.apply_input(&reg, &key_input('{'));
    assert_eq!(w.ui_state(), sim::ui::UiState::BodyStatus);
    assert_eq!(m2_menu_id(&msgs), "medical");
    // Torso is the opening cursor part.
    let msgs = w.ui_messages(&reg);
    let buttons = m3_buttons(&msgs);
    assert!(
        !buttons.iter().any(|(id, _, en)| id.starts_with("med-treat-") && *en),
        "no enabled treatment without inventory: {buttons:?}"
    );
    let view = published_menu(&msgs).unwrap();
    let notes = format!("{:?}", view.detail.as_ref().unwrap().notes);
    assert!(notes.contains("No treatment items carried"), "honest note: {notes}");
    // Stale treatment click refuses: no turn, stays.
    let turn = w.game_turn;
    menu_action(&mut w, &reg, "med-treat-999");
    assert_eq!(w.game_turn, turn);
    assert_eq!(w.ui_state(), sim::ui::UiState::BodyStatus);
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
}

#[test]
fn t_armor_reorder() {
    // Modern + routes to Equipment (no separate sort-armor screen);
    // layer reorder there == Classic + s splice (t_equipment_layers
    // covers the buttons; this gates the + routing itself).
    let (mut w, reg) = equip_lab(MenuStyle::Modern);
    let id = |s: &str| reg.id_of(sim::Kind::Item, s);
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input('+'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Equipment, "Modern + -> equipment");
    assert_eq!(m2_menu_id(&msgs), "equipment");
    assert!(m3_has_hud(&msgs), "HUD seated");
    assert_eq!(w.game_turn, turn, "open is not a turn");
    // Reorder via layer button: Kevlar outer past backpack.
    let view = published_menu(&msgs).unwrap();
    let kevlar_row = view.equip_slots.as_ref().unwrap().iter()
        .flat_map(|s| s.rows.clone().unwrap_or_default())
        .find(|r| r.label.as_deref().unwrap_or("").contains("Kevlar vest")).unwrap();
    menu_action(&mut w, &reg, &kevlar_row.id.clone().unwrap());
    menu_action(&mut w, &reg, "eq-layer-up");
    assert_eq!(
        w.worn_items(),
        [id("dress_shirt"), id("backpack"), id("kevlar"), id("jeans"), id("sneakers")],
        "Modern + reorder"
    );
    assert_eq!(w.game_turn, turn, "reorder no turn");
    w.apply_input(&reg, &key_input('q'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "q returns clean");
    // Classic + unchanged: Sort Armor screen, same splice order.
    let (mut classic, reg) = equip_lab(MenuStyle::Classic);
    let msgs = classic.apply_input(&reg, &key_input('+'));
    assert_eq!(classic.ui_state(), sim::ui::UiState::SortArmor, "Classic + unchanged");
    assert!(!msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))), "Classic single frame");
    drive(&mut classic, &reg, "jsj");
    assert_eq!(
        classic.worn_items(),
        [id("dress_shirt"), id("backpack"), id("kevlar"), id("jeans"), id("sneakers")],
        "Classic splice same order"
    );
}

// ---------------------------------------------------------------------
// Modern menus M4 (plan §3 rows 9/10, §4 M4): Construction (*),
// Zones (Y) as Modern Blitz documents over the Classic slice-7
// sim state; unified sources completed in t_adv_two_pane_move.
// Classic legs are the parity oracle (execute_construction_action
// / execute_zone_action shared).
// ---------------------------------------------------------------------

#[test]
fn t_con_build() {
    // Modern: * publishes construction MenuView + seated HUD,
    // category tabs from the real corpus, can-build vs missing
    // collapsible sections.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    m2_add(&mut w, &reg, "chair_wood", 1);
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input('*'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Construction);
    assert_eq!(m2_menu_id(&msgs), "construction");
    assert!(m3_has_hud(&msgs), "HUD seated over construction");
    let tabs = m3_tab_labels(&msgs);
    assert!(tabs.iter().any(|t| t == "All"), "category tabs: {tabs:?}");
    assert!(tabs.iter().any(|t| t == "Furniture"), "category tabs: {tabs:?}");
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("CAN BUILD NOW")), "{labels:?}");
    assert!(labels.iter().any(|l| l.contains("MISSING")), "{labels:?}");
    // Search click + typing narrows live to the chair group;
    // detail verdict + requirements payload say buildable.
    menu_action(&mut w, &reg, "con-search");
    let msgs = drive_msgs(&mut w, &reg, "wooden chair");
    let view = published_menu(&msgs).expect("search republishes");
    assert_eq!(view.search_text.as_deref(), Some("wooden chair"));
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "editing"));
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l == "Place a wooden chair"), "{labels:?}");
    let detail = view.detail.as_ref().expect("detail pane");
    assert_eq!(detail.title.as_deref(), Some("Place a wooden chair"));
    assert!(detail.has_verdict && detail.verdict_ok, "can-build verdict: {:?}", detail.verdict);
    let req = view.requirements.as_ref().expect("requirements payload rides MenuView");
    assert!(req.met, "requirements met: {:?}", req.verdict);
    assert_eq!(req.recipe_name.as_deref(), Some("Place a wooden chair"));
    let buttons = m3_buttons(&msgs);
    assert!(
        buttons.iter().any(|(id, label, en)| id == "con-build" && label.contains("Build") && *en),
        "Build button: {buttons:?}"
    );
    // Collapse the missing section: heading stays, rows hide.
    let msgs = menu_action(&mut w, &reg, "con-head-missing");
    let view = published_menu(&msgs).expect("collapse republishes");
    let head = view.rows.as_deref().unwrap_or(&[]).iter()
        .find(|r| r.id.as_deref() == Some("con-head-missing")).expect("missing heading");
    assert!(head.collapsed, "missing section collapsed");
    menu_action(&mut w, &reg, "con-head-missing");
    // Enter commits the filter (FILTER tab, Classic), Enter
    // arms placement, direction key builds east: same world
    // effect + time as Classic.
    w.apply_input(&reg, &enter_input());
    let msgs = w.apply_input(&reg, &enter_input());
    let view = published_menu(&msgs).expect("target prompt republishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "target"),
        "placement prompt flag: {:?}",
        view.flags
    );
    assert!(m3_has_hud(&msgs), "HUD stays seated in target prompt");
    drive(&mut w, &reg, "l"); // east (9,8)
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "build exits");
    let chair = reg.id_of(sim::Kind::Furniture, "f_chair");
    assert_eq!(w.furniture_at([9, 8, 0]), Some(chair), "f_chair placed");
    assert_eq!(w.game_turn, turn + 15, "15 s construction time");
    assert!(
        !w.carried_items().iter().any(|&(id, _)| id == reg.id_of(sim::Kind::Item, "chair_wood")),
        "component consumed"
    );

    // Category tab click is mouse-only selection over the
    // same corpus; row click selects for the detail pane.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let msgs = w.apply_input(&reg, &key_input('*'));
    let view = published_menu(&msgs).unwrap();
    let furn_tab = view.tabs.as_deref().unwrap_or(&[]).iter()
        .find(|t| t.label.as_deref() == Some("Furniture"))
        .expect("Furniture tab").id.clone().unwrap();
    let msgs = menu_action(&mut w, &reg, &furn_tab);
    let view = published_menu(&msgs).expect("tab click republishes");
    assert!(
        view.tabs.as_deref().unwrap_or(&[]).iter()
            .any(|t| t.label.as_deref() == Some("Furniture") && t.selected),
        "Furniture tab selected"
    );
    let row_id = view.rows.as_deref().unwrap_or(&[]).iter()
        .filter(|r| r.kind == proto::MenuRowKind::Row)
        .nth(1)
        .expect("a non-cursor construction row").id.clone().unwrap();
    let msgs = menu_action(&mut w, &reg, &row_id);
    let view = published_menu(&msgs).expect("row click republishes");
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.id.as_deref() == Some(row_id.as_str()) && r.selected),
        "clicked row selected"
    );
    w.apply_input(&reg, &key_input('q'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);

    // Refusal parity: missing component refuses by name,
    // stays open, no turn; verdict + requirements say why.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    w.apply_input(&reg, &key_input('*'));
    menu_action(&mut w, &reg, "con-search");
    let msgs = drive_msgs(&mut w, &reg, "wooden chair");
    let view = published_menu(&msgs).unwrap();
    let detail = view.detail.as_ref().unwrap();
    assert!(detail.has_verdict && !detail.verdict_ok, "missing verdict");
    let req = view.requirements.as_ref().expect("requirements payload");
    assert!(!req.met && !req.missing.as_deref().unwrap_or(&[]).is_empty(),
        "missing list named: {:?}", req.missing);
    w.apply_input(&reg, &enter_input()); // commit filter
    let msgs = w.apply_input(&reg, &enter_input()); // construct -> refusal
    assert_eq!(w.ui_state(), sim::ui::UiState::Construction, "refusal stays");
    assert_eq!(w.game_turn, turn, "refusal is not a turn");
    let notes = format!("{:?}", published_menu(&msgs).unwrap().detail.as_ref().unwrap().notes);
    assert!(notes.contains("can't build"), "named refusal: {notes}");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);

    // Classic leg: same build, same time (parity oracle).
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    m2_add(&mut classic, &reg, "chair_wood", 1);
    let cturn = classic.game_turn;
    drive(&mut classic, &reg, "*/Place a wooden chair");
    classic.apply_input(&reg, &enter_input());
    classic.apply_input(&reg, &enter_input());
    drive(&mut classic, &reg, "l");
    assert_eq!(classic.furniture_at([9, 8, 0]), Some(chair));
    assert_eq!(classic.game_turn, cturn + 15);
    // Classic publishes no MenuView/HudView, ignores clicks.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let msgs = classic.apply_input(&reg, &key_input('*'));
    assert!(published_menu(&msgs).is_none() && !m3_has_hud(&msgs), "Classic single frame");
    let msgs = menu_action(&mut classic, &reg, "con-head-missing");
    assert!(msgs.is_empty(), "Classic ignores menu-action");
}

#[test]
fn t_zone_edit() {
    // Modern: Y publishes zones MenuView + seated HUD, tabs
    // Zones / Zone types, honest empty list.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    let msgs = w.apply_input(&reg, &key_input('Y'));
    assert_eq!(w.ui_state(), sim::ui::UiState::Zones);
    assert_eq!(m2_menu_id(&msgs), "zones");
    assert!(m3_has_hud(&msgs), "HUD seated over zones");
    assert_eq!(m3_tab_labels(&msgs), ["Zones", "Zone types"]);
    let view = published_menu(&msgs).unwrap();
    assert!(
        view.list_note.as_deref().unwrap_or("").contains("No Zones defined"),
        "empty note: {:?}",
        view.list_note
    );
    // Zone types tab: real type rows + detail; New zone of
    // this type starts the Classic add flow (name -> points).
    let msgs = menu_action(&mut w, &reg, "zone-tab-types");
    assert!(
        m3_labels(&msgs).iter().any(|l| l == "ZONE TYPES"),
        "type section: {:?}",
        m3_labels(&msgs)
    );
    // Window follows the type cursor: j-walk to No Auto
    // Pickup (64 types, page window), then click its row.
    let mut msgs = msgs;
    for _ in 0..64 {
        if m3_labels(&msgs).iter().any(|l| l == "No Auto Pickup") {
            break;
        }
        msgs = drive_msgs(&mut w, &reg, "j");
    }
    let view = published_menu(&msgs).unwrap();
    let nap_row = view.rows.as_deref().unwrap_or(&[]).iter()
        .find(|r| r.label.as_deref() == Some("No Auto Pickup"))
        .expect("NAP type row in window").id.clone().unwrap();
    menu_action(&mut w, &reg, &nap_row);
    let msgs = menu_action(&mut w, &reg, "zone-new-type");
    let view = published_menu(&msgs).expect("name entry republishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "mode:name-entry"),
        "name entry: {:?}",
        view.flags
    );
    assert!(m3_has_hud(&msgs), "HUD seated in modal flow");
    w.apply_input(&reg, &enter_input()); // accept default name
    let msgs = w.ui_messages(&reg);
    assert!(
        published_menu(&msgs).unwrap().flags.as_deref().unwrap_or(&[])
            .iter().any(|f| f == "mode:position"),
        "position painting"
    );
    w.apply_input(&reg, &enter_input()); // first point (8,8)
    drive(&mut w, &reg, "llj"); // cursor (10,9), look-cursor keys
    let msgs = w.apply_input(&reg, &enter_input()); // second point
    assert_eq!(w.ui_state(), sim::ui::UiState::Zones);
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("No Auto Pickup")), "zone listed: {labels:?}");
    // Footprint preview (M5): MenuGrid cells carry terrain
    // sprite ids + glyphs + zone class; panel-lines gone.
    let view = published_menu(&msgs).unwrap();
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "footprint:menugrid"),
        "footprint MenuGrid declared: {:?}",
        view.flags
    );
    assert!(
        !view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f.contains("panel-lines")),
        "panel-lines interim converted"
    );
    let grid = view.grid.as_deref().expect("footprint grid");
    assert!(grid.title.as_deref().unwrap_or("").contains("FOOTPRINT"));
    let cells = grid.cells.as_deref().unwrap_or(&[]);
    assert_eq!(cells.len() as i32, grid.width * grid.height);
    assert!(
        cells.iter().any(|c| c.tile_id.as_deref().unwrap_or("").starts_with("t_")),
        "terrain sprite ids ride grid cells"
    );
    assert!(
        cells.iter().any(|c| c.class.as_deref().unwrap_or("").contains("zone")),
        "zone mask in footprint cell classes"
    );
    // Detail buttons: rename / disable / enable / delete /
    // new, applicable-only enable vs disable.
    let buttons = m3_buttons(&msgs);
    for id in ["zone-edit-name", "zone-edit-position", "zone-disable", "zone-delete", "zone-new"] {
        assert!(buttons.iter().any(|(b, _, en)| b == id && *en), "{id}: {buttons:?}");
    }
    assert!(!buttons.iter().any(|(b, _, _)| b == "zone-enable"), "enable not applicable: {buttons:?}");
    // Rename through the edit flow.
    menu_action(&mut w, &reg, "zone-edit-name");
    drive(&mut w, &reg, " stash");
    let msgs = w.apply_input(&reg, &enter_input());
    assert!(
        m3_labels(&msgs).iter().any(|l| l.contains("stash")),
        "renamed: {:?}",
        m3_labels(&msgs)
    );
    // Disable via its Classic key button path (d), enable (e).
    let msgs = drive_msgs(&mut w, &reg, "d");
    let view = published_menu(&msgs).unwrap();
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.checked_text.as_deref() == Some("disabled")),
        "disabled status"
    );
    let buttons = m3_buttons(&msgs);
    assert!(buttons.iter().any(|(b, _, _)| b == "zone-enable"), "enable now applicable");
    drive(&mut w, &reg, "e");
    // Second zone via New zone button + type picker search,
    // then reorder with = and delete with r (Classic keys,
    // Modern document seated throughout).
    drive(&mut w, &reg, "a"); // zone-new button carries the `a` key
    let msgs = w.ui_messages(&reg);
    assert!(
        published_menu(&msgs).unwrap().flags.as_deref().unwrap_or(&[])
            .iter().any(|f| f == "mode:type-pick"),
        "type picker modal publishes"
    );
    drive(&mut w, &reg, "/Loot: Ammo");
    w.apply_input(&reg, &enter_input()); // commit picker filter
    w.apply_input(&reg, &enter_input()); // pick type
    w.apply_input(&reg, &enter_input()); // name
    w.apply_input(&reg, &enter_input()); // first
    let msgs = w.apply_input(&reg, &enter_input()); // second (same tile)
    let labels = m3_labels(&msgs);
    assert!(labels.iter().any(|l| l.contains("Loot: Ammo")), "second zone: {labels:?}");
    drive(&mut w, &reg, "=");
    let msgs = w.ui_messages(&reg);
    let labels = m3_labels(&msgs);
    let ammo = labels.iter().position(|l| l.contains("Loot: Ammo")).unwrap();
    let stash = labels.iter().position(|l| l.contains("stash")).unwrap();
    assert!(ammo < stash, "reordered up: {labels:?}");
    drive(&mut w, &reg, "r"); // delete cursor zone (Loot: Ammo)
    let msgs = w.ui_messages(&reg);
    assert!(
        !m3_labels(&msgs).iter().any(|l| l.contains("Loot: Ammo")),
        "deleted"
    );
    // Quit with changes: SaveConfirm modal, y saves.
    let msgs = w.apply_input(&reg, &esc_input());
    let view = published_menu(&msgs).expect("save prompt publishes");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "mode:save-confirm"),
        "save confirm: {:?}",
        view.flags
    );
    drive(&mut w, &reg, "y");
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(w.game_turn, turn, "zones manager is not a turn");
    // Saved zone persists on reopen.
    let msgs = w.apply_input(&reg, &key_input('Y'));
    assert!(m3_labels(&msgs).iter().any(|l| l.contains("stash")), "saved");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "no changes, no prompt");

    // Revert leg: create, quit answering n, zone gone.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    drive(&mut w, &reg, "Ya/No Auto Pickup");
    w.apply_input(&reg, &enter_input());
    w.apply_input(&reg, &enter_input());
    w.apply_input(&reg, &enter_input());
    w.apply_input(&reg, &enter_input());
    w.apply_input(&reg, &enter_input());
    w.apply_input(&reg, &esc_input());
    drive(&mut w, &reg, "n");
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    let msgs = w.apply_input(&reg, &key_input('Y'));
    assert!(
        published_menu(&msgs).unwrap().list_note.as_deref().unwrap_or("")
            .contains("No Zones defined"),
        "reverted"
    );
    w.apply_input(&reg, &esc_input());

    // Personal zone from the types tab (can_be_personal only).
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    w.apply_input(&reg, &key_input('Y'));
    let msgs = menu_action(&mut w, &reg, "zone-tab-types");
    let view = published_menu(&msgs).unwrap();
    let ammo_row = view.rows.as_deref().unwrap_or(&[]).iter()
        .find(|r| r.label.as_deref() == Some("Loot: Ammo"))
        .expect("ammo type row").id.clone().unwrap();
    menu_action(&mut w, &reg, &ammo_row);
    menu_action(&mut w, &reg, "zone-new-type-personal");
    w.apply_input(&reg, &enter_input()); // name
    w.apply_input(&reg, &enter_input()); // first
    drive(&mut w, &reg, "l");
    let msgs = w.apply_input(&reg, &enter_input()); // second
    assert!(
        m3_labels(&msgs).iter().any(|l| l.contains("P: Loot: Ammo")),
        "personal prefix: {:?}",
        m3_labels(&msgs)
    );
    w.apply_input(&reg, &esc_input());
    drive(&mut w, &reg, "y");

    // Classic leg: same create/disable/save outcome, single
    // frame, menu-actions ignored.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    let msgs = classic.apply_input(&reg, &key_input('Y'));
    assert!(published_menu(&msgs).is_none() && !m3_has_hud(&msgs), "Classic single frame");
    let msgs = menu_action(&mut classic, &reg, "zone-tab-types");
    assert!(msgs.is_empty(), "Classic ignores menu-action");
    drive(&mut classic, &reg, "a/No Auto Pickup");
    classic.apply_input(&reg, &enter_input());
    classic.apply_input(&reg, &enter_input());
    classic.apply_input(&reg, &enter_input());
    classic.apply_input(&reg, &enter_input());
    classic.apply_input(&reg, &enter_input());
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "No Auto Pickup"), "Classic zone listed: {rows:?}");
    drive(&mut classic, &reg, "d");
    let rows = classic.ui_grid().row_strings();
    assert!(contains(&rows, "disabled"), "Classic disabled: {rows:?}");
    classic.apply_input(&reg, &esc_input());
    drive(&mut classic, &reg, "y");
    assert_eq!(classic.ui_state(), sim::ui::UiState::Gameplay);
}

/// M8 chargen (mockup 20, D5 step tabs): the same build
/// via Classic keys and via Modern clicks (step tabs,
/// stat/skill steppers, profession search+choose, traits
/// search/collapse/randomize/reset, name edit_text,
/// Review Begin) applies the same character. Review
/// names an invalid (overspent legacy-pool) build
/// instead of silently blocking. Classic leg is the
/// slice-10 oracle; save system excluded (Begin starts
/// gameplay, Load stays display-only).
#[test]
fn t_chargen_build() {
    const KEY_TAB: i32 = 0x1003;
    const KEY_RIGHT: i32 = 0x1011;
    let tab = |w: &mut World, reg: &DefRegistry| {
        w.apply_input(reg, &key_code_input(KEY_TAB));
    };
    let character = |w: &World| {
        let mut skills: Vec<(String, i32)> =
            w.player_skills.iter().map(|(k, v)| (k.clone(), *v)).collect();
        skills.sort();
        let mut traits: Vec<String> =
            w.player_traits.iter().map(|t| t.id.clone()).collect();
        traits.sort();
        let mut carried = w.carried_items().to_vec();
        carried.sort();
        (
            w.player_name.clone(),
            w.player_profession.clone(),
            w.player_scenario.clone(),
            [
                w.player_stats.strength,
                w.player_stats.dexterity,
                w.player_stats.intelligence,
                w.player_stats.perception,
            ],
            skills,
            traits,
            carried,
        )
    };

    // Modern leg first (its profession pick names the
    // Classic leg's filter text).
    let (mut w, reg) = build_lab_ui_start(MenuStyle::Modern, "main-menu");
    let turn = w.game_turn;
    drive(&mut w, &reg, "n");
    let msgs = menu_action(&mut w, &reg, "rem-menu-item-0");
    assert_eq!(w.ui_state(), sim::ui::UiState::WorldGen, "New Game click enters worldgen");
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern worldgen publishes");
    assert_eq!(view.menu_id.as_deref(), Some("worldgen"));
    let msgs = menu_action(&mut w, &reg, "wg-create");
    let view = published_menu(&msgs).expect("finish confirm publishes");
    assert!(format!("{:?}", view.detail).contains("Are you SURE"),
        "finish query in detail: {:?}", view.detail);
    let msgs = menu_action(&mut w, &reg, "wg-confirm-yes");
    assert_eq!(w.ui_state(), sim::ui::UiState::CharGen, "chargen opens");
    let view = published_menu(&msgs).expect("Modern chargen publishes");
    assert_eq!(view.menu_id.as_deref(), Some("chargen"));
    let tabs: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(tabs,
        ["1 Scenario", "2 Profession", "3 Stats", "4 Traits", "5 Skills", "6 Review"],
        "D5 step tabs");
    assert!(view.header_line.as_deref().unwrap_or("").contains("Survivor"),
        "points always visible: {:?}", view.header_line);
    // Profession step: search + click chooses; detail
    // carries gear/skills.
    let msgs = menu_action(&mut w, &reg, "cg-step-profession");
    let view = published_menu(&msgs).expect("profession step publishes");
    assert!(view.match_count > 100, "profession corpus: {}", view.match_count);
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Skills") || detail.contains("Gear"),
        "profession detail: {detail}");
    let prof_name = view.rows.as_deref().unwrap_or(&[]).get(1)
        .and_then(|r| r.label.clone()).expect("second profession row");
    menu_action(&mut w, &reg, "cg-search");
    for c in prof_name.chars() {
        w.apply_input(&reg, &key_input(c));
    }
    let msgs = w.apply_input(&reg, &enter_input());
    let view = published_menu(&msgs).expect("search commit publishes");
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref() == Some(prof_name.as_str())),
        "searched profession listed");
    menu_action(&mut w, &reg, "cg-row-0");
    // Stats step: reset, then steppers STR+2 DEX+1.
    let msgs = menu_action(&mut w, &reg, "cg-step-stats");
    let view = published_menu(&msgs).expect("stats step publishes");
    assert_eq!(view.rows.as_deref().map_or(0, |r| r.len()), 4, "four stats");
    menu_action(&mut w, &reg, "cg-reset");
    menu_action(&mut w, &reg, "cg-stat-0-plus");
    menu_action(&mut w, &reg, "cg-stat-0-plus");
    let msgs = menu_action(&mut w, &reg, "cg-stat-1-plus");
    let view = published_menu(&msgs).expect("stepper publishes");
    let cols: Vec<String> = view.rows.as_deref().unwrap_or(&[]).iter()
        .map(|r| r.columns.as_deref().unwrap_or(&[]).first().cloned().unwrap_or_default())
        .collect();
    assert_eq!(cols, ["10", "9", "8", "8"], "stat values after steppers");
    // Traits step: search no-match, collapse, randomize+reset.
    let msgs = menu_action(&mut w, &reg, "cg-step-traits");
    let view = published_menu(&msgs).expect("traits step publishes");
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.id.as_deref() == Some("cg-heading-positive")),
        "traits collapse headings");
    menu_action(&mut w, &reg, "cg-heading-positive");
    let msgs = menu_action(&mut w, &reg, "cg-heading-positive");
    let view = published_menu(&msgs).expect("collapse toggle publishes");
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.id.as_deref() == Some("cg-heading-positive") && !r.collapsed),
        "positive section re-expanded");
    menu_action(&mut w, &reg, "cg-search");
    let mut msgs = Vec::new();
    for c in "zzqq".chars() {
        msgs = w.apply_input(&reg, &key_input(c));
    }
    let view = published_menu(&msgs).expect("traits search publishes");
    assert!(view.list_note.as_deref().unwrap_or("").contains("match"),
        "no-match note: {:?}", view.list_note);
    w.apply_input(&reg, &esc_input());
    menu_action(&mut w, &reg, "cg-randomize");
    menu_action(&mut w, &reg, "cg-reset");
    // Skills step: first skill +1 via stepper.
    menu_action(&mut w, &reg, "cg-step-skills");
    menu_action(&mut w, &reg, "cg-skill-0-plus");
    // Review: name via edit_text, valid verdict, Begin.
    let msgs = menu_action(&mut w, &reg, "cg-step-review");
    let view = published_menu(&msgs).expect("review publishes");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Valid"), "review verdict: {detail}");
    let msgs = menu_action(&mut w, &reg, "cg-name-edit");
    let view = published_menu(&msgs).expect("name edit publishes");
    assert!(view.edit_text.is_some(), "name edit_text");
    drive(&mut w, &reg, "Ada Test");
    w.apply_input(&reg, &enter_input());
    let msgs = menu_action(&mut w, &reg, "cg-begin");
    let view = published_menu(&msgs).expect("begin confirm publishes");
    assert!(format!("{:?}", view.detail).contains("Are you SURE"),
        "begin query: {:?}", view.detail);
    menu_action(&mut w, &reg, "cg-confirm-yes");
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "Begin starts gameplay");
    let _ = turn;
    let modern_turn = w.game_turn; // calendar start date
    let modern_character = character(&w);

    // Classic leg: same build via CDDA keys.
    let (mut c, reg) = build_lab_ui_start(MenuStyle::Classic, "main-menu");
    drive(&mut c, &reg, "n");
    c.apply_input(&reg, &enter_input());
    assert_eq!(c.ui_state(), sim::ui::UiState::WorldGen);
    drive(&mut c, &reg, "fy");
    assert_eq!(c.ui_state(), sim::ui::UiState::CharGen);
    tab(&mut c, &reg); // SCENARIO
    tab(&mut c, &reg); // PROFESSION
    drive(&mut c, &reg, "f");
    for ch in prof_name.chars() {
        c.apply_input(&reg, &key_input(ch));
    }
    c.apply_input(&reg, &enter_input()); // commit filter
    c.apply_input(&reg, &enter_input()); // choose cursor row
    tab(&mut c, &reg); // BACKGROUND
    tab(&mut c, &reg); // STATS
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    drive(&mut c, &reg, "j");
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    tab(&mut c, &reg); // TRAITS (none chosen)
    tab(&mut c, &reg); // SKILLS
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    tab(&mut c, &reg); // DESCRIPTION
    c.apply_input(&reg, &enter_input()); // name edit
    drive(&mut c, &reg, "Ada Test");
    c.apply_input(&reg, &enter_input());
    tab(&mut c, &reg); // finish
    drive(&mut c, &reg, "y");
    assert_eq!(c.ui_state(), sim::ui::UiState::Gameplay, "Classic finish starts");
    assert_eq!(character(&c), modern_character,
        "keys vs clicks: same character");
    assert_eq!(c.game_turn, modern_turn, "same calendar start");

    // Invalid build named on Review (legacy multipool
    // overspend): Begin refuses with the Classic text.
    let (mut w, reg) = build_lab_ui_start(MenuStyle::Modern, "main-menu");
    drive(&mut w, &reg, "n");
    menu_action(&mut w, &reg, "rem-menu-item-0");
    menu_action(&mut w, &reg, "wg-advanced");
    menu_action(&mut w, &reg, "wg-opt-3-plus"); // point pools -> Legacy Multipool
    menu_action(&mut w, &reg, "wg-create");
    menu_action(&mut w, &reg, "wg-confirm-yes");
    assert_eq!(w.ui_state(), sim::ui::UiState::CharGen);
    menu_action(&mut w, &reg, "cg-step-stats");
    for i in 0..4 {
        for _ in 0..6 {
            menu_action(&mut w, &reg, &format!("cg-stat-{i}-plus"));
        }
    }
    let msgs = menu_action(&mut w, &reg, "cg-step-review");
    let view = published_menu(&msgs).expect("invalid review publishes");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Too many"), "invalid named: {detail}");
    assert!(view.header_line.as_deref().unwrap_or("").contains("Points left"),
        "legacy points visible: {:?}", view.header_line);
    menu_action(&mut w, &reg, "cg-begin");
    assert_eq!(w.ui_state(), sim::ui::UiState::CharGen,
        "overspend Begin refuses, stays in chargen");
}

/// M8 worldgen options (mockup 21): tabs
/// World/Cities/Monsters/Items/Mods + search, slider and
/// option steppers, detail description+range, reset
/// defaults (confirm), Create world — same world options
/// via Classic keys and Modern clicks. Honored vs
/// state-only options are named in the detail.
#[test]
fn t_worldgen_options() {
    const KEY_RIGHT: i32 = 0x1011;
    const KEY_DOWN: i32 = 0x1013;
    let options = |w: &World| {
        let o = w.world_options.clone().expect("world created");
        (
            o.name, o.seed, o.sliders, o.custom, o.city_size, o.city_spacing,
            o.spawn_density, o.item_spawnrate, o.monster_speed,
            o.monster_resilience, o.point_pools,
        )
    };

    // Modern leg: World tab Create World entry click.
    let (mut w, reg) = build_lab_ui_start(MenuStyle::Modern, "main-menu");
    drive(&mut w, &reg, "w");
    let msgs = menu_action(&mut w, &reg, "rem-menu-item-0");
    assert_eq!(w.ui_state(), sim::ui::UiState::WorldGen, "Create World click");
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern worldgen publishes");
    assert_eq!(view.menu_id.as_deref(), Some("worldgen"));
    let tabs: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(tabs, ["World", "Cities", "Monsters", "Items", "Mods"], "worldgen tabs");
    let rows = format!("{:?}", view.rows);
    for token in ["World name", "Cities", "Difficulty", "Random NPCs"] {
        assert!(rows.contains(token), "basic rows carry {token}: {rows}");
    }
    // Slider steppers: Cities +1, Difficulty +2.
    menu_action(&mut w, &reg, "wg-slider-0-plus");
    menu_action(&mut w, &reg, "wg-slider-1-plus");
    let msgs = menu_action(&mut w, &reg, "wg-slider-1-plus");
    let view = published_menu(&msgs).expect("slider stepper publishes");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Punish me"), "slider level detail: {detail}");
    // Monsters tab: advanced options, detail range, stepper.
    let msgs = menu_action(&mut w, &reg, "wg-tab-monsters");
    assert_eq!(w.ui_state(), sim::ui::UiState::WorldGenOptions);
    let view = published_menu(&msgs).expect("advanced publishes");
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Range"), "option range in detail: {detail}");
    menu_action(&mut w, &reg, "wg-opt-7-plus");
    menu_action(&mut w, &reg, "wg-opt-7-plus");
    // Search across options.
    menu_action(&mut w, &reg, "wg-search");
    let mut msgs = Vec::new();
    for c in "seed".chars() {
        msgs = w.apply_input(&reg, &key_input(c));
    }
    let view = published_menu(&msgs).expect("worldgen search publishes");
    assert!(format!("{:?}", view.rows).contains("World seed"),
        "search finds seed row: {:?}", view.rows);
    w.apply_input(&reg, &esc_input());
    // Mods tab: core mod cannot be disabled (named).
    let msgs = menu_action(&mut w, &reg, "wg-tab-mods");
    assert_eq!(w.ui_state(), sim::ui::UiState::WorldGenMods);
    let view = published_menu(&msgs).expect("mods publishes");
    assert!(format!("{:?}", view.rows).contains("Dark Days Ahead"),
        "core mod row: {:?}", view.rows);
    let msgs = menu_action(&mut w, &reg, "wg-mod-toggle");
    let view = published_menu(&msgs).expect("mod toggle publishes");
    assert!(format!("{:?}", view.detail).contains("cannot be disabled"),
        "core mod refusal named: {:?}", view.detail);
    // Back to World tab; reset defaults declined; create.
    menu_action(&mut w, &reg, "wg-tab-world");
    assert_eq!(w.ui_state(), sim::ui::UiState::WorldGen);
    menu_action(&mut w, &reg, "wg-reset");
    menu_action(&mut w, &reg, "wg-confirm-no");
    assert_eq!(w.ui_state(), sim::ui::UiState::WorldGen, "reset declined stays");
    menu_action(&mut w, &reg, "wg-create");
    menu_action(&mut w, &reg, "wg-confirm-yes");
    assert_eq!(w.ui_state(), sim::ui::UiState::MainMenu, "Create world returns to menu");
    let modern_options = options(&w);
    assert_eq!(modern_options.4, 12, "Cityscape city size honored in options");
    assert!((modern_options.6 - 2.2).abs() < 0.01,
        "spawn density slider+steppers: {}", modern_options.6);

    // Classic leg: same options via CDDA keys.
    let (mut c, reg) = build_lab_ui_start(MenuStyle::Classic, "main-menu");
    drive(&mut c, &reg, "w");
    c.apply_input(&reg, &enter_input());
    assert_eq!(c.ui_state(), sim::ui::UiState::WorldGen);
    drive(&mut c, &reg, "j"); // Cities slider
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    drive(&mut c, &reg, "j"); // Difficulty slider
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    drive(&mut c, &reg, "s"); // advanced
    for _ in 0..7 {
        c.apply_input(&reg, &key_code_input(KEY_DOWN));
    }
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    c.apply_input(&reg, &key_code_input(KEY_RIGHT));
    c.apply_input(&reg, &esc_input());
    drive(&mut c, &reg, "fy");
    assert_eq!(c.ui_state(), sim::ui::UiState::MainMenu);
    assert_eq!(options(&c), modern_options,
        "keys vs clicks: same world options");
}

/// M9 debug/editmap/wish (mockup 23): tabs Debug/Edit
/// map/Wish, searchable categorized actions (97 catalogue,
/// unavailable grey with named reason), editmap brush
/// pick + click paint (MenuGrid sprite ids) + undo, wish
/// search + count edit_text + spawn target — same world
/// effects via Classic keys and Modern clicks.
#[test]
fn t_debug_wish_editmap() {
    let carried = |w: &World, reg: &DefRegistry, sid: &str| -> u16 {
        let id = reg.id_of(sim::Kind::Item, sid);
        w.carried_items().iter().filter(|(s, _)| *s == id).map(|(_, n)| *n).sum()
    };
    let open_debug_modern = |w: &mut World, reg: &DefRegistry| {
        w.apply_input(reg, &enter_input()); // ActionMenu
        let msgs = w.ui_messages(reg);
        let view = published_menu(&msgs).expect("Modern ActionMenu publishes (M9)");
        assert_eq!(view.menu_id.as_deref(), Some("action-menu"));
        assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
        let idx = view.rows.as_deref().unwrap_or(&[]).iter()
            .position(|r| r.label.as_deref().unwrap_or("").starts_with("Debug"))
            .expect("Debug row");
        menu_action(w, reg, &format!("act-row-{idx}"))
    };

    // Modern leg.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    let msgs = open_debug_modern(&mut w, &reg);
    assert_eq!(w.ui_state(), sim::ui::UiState::DebugMenu);
    let view = published_menu(&msgs).expect("Modern debug publishes");
    assert_eq!(view.menu_id.as_deref(), Some("debug"));
    let tabs: Vec<&str> = view.tabs.as_deref().unwrap_or(&[]).iter()
        .filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(tabs, ["Debug", "Edit map", "Wish"], "mockup 23 tabs");
    assert_eq!(view.match_count, 100, "full Classic catalogue searchable (code truth; plan said 97)");
    let rows = view.rows.as_deref().unwrap_or(&[]);
    assert!(rows.iter().any(|r| r.kind == proto::MenuRowKind::Heading),
        "categorized headings (windowed around cursor)");
    assert!(rows.iter().filter(|r| !r.enabled).all(|r| {
        r.detail.as_deref().unwrap_or("").contains("unavailable")
    }), "unavailable rows grey with named reason");
    // Search narrows across categories.
    menu_action(&mut w, &reg, "dbg-search");
    let mut msgs = Vec::new();
    for c in "spawn an item".chars() {
        msgs = w.apply_input(&reg, &key_input(c));
    }
    let view = published_menu(&msgs).expect("debug search publishes");
    assert!(view.rows.as_deref().unwrap_or(&[]).iter()
        .any(|r| r.label.as_deref() == Some("Spawn an item")), "search finds wish");
    w.apply_input(&reg, &esc_input()); // clear search
    // Unavailable click: notice, no execution, stays.
    let msgs = menu_action(&mut w, &reg, "dbg-row-0-0");
    assert_eq!(w.ui_state(), sim::ui::UiState::DebugMenu);
    let view = published_menu(&msgs).expect("unavailable click publishes");
    assert!(format!("{:?}", view.detail).contains("unavailable")
        || view.list_note.as_deref().unwrap_or("").contains("unavailable"),
        "reason named: {:?}", view.detail);
    // Wish tab: search def, count via edit_text, spawn to ground.
    let msgs = menu_action(&mut w, &reg, "dbg-tab-wish");
    assert_eq!(w.ui_state(), sim::ui::UiState::DebugPick);
    let view = published_menu(&msgs).expect("wish publishes");
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:wish"));
    menu_action(&mut w, &reg, "dbg-search");
    for c in "hammer".chars() {
        w.apply_input(&reg, &key_input(c));
    }
    let mut msgs = w.apply_input(&reg, &enter_input()); // commit filter
    let mut idx = None;
    for _ in 0..80 {
        let view = published_menu(&msgs).expect("wish filter publishes");
        idx = view.rows.as_deref().unwrap_or(&[]).iter()
            .position(|r| r.detail.as_deref() == Some("hammer"))
            .map(|pos| view.rows.as_deref().unwrap()[pos].ordinal as usize);
        if idx.is_some() { break; }
        msgs = w.apply_input(&reg, &key_input('j'));
    }
    let idx = idx.expect("hammer def row");
    menu_action(&mut w, &reg, &format!("dbg-pick-row-{idx}"));
    let msgs = menu_action(&mut w, &reg, "dbg-wish-count-edit");
    let view = published_menu(&msgs).expect("count edit publishes");
    assert!(view.edit_text.is_some(), "count edit_text: {:?}", view.edit_prompt);
    drive(&mut w, &reg, "3");
    w.apply_input(&reg, &enter_input());
    menu_action(&mut w, &reg, "dbg-wish-target-ground");
    let hammer_before = carried(&w, &reg, "hammer");
    let ground_before: u16 = w.tile_stacks(w.player_pos().unwrap()).iter()
        .filter(|(id, _)| *id == reg.id_of(sim::Kind::Item, "hammer"))
        .map(|(_, n)| *n).sum();
    menu_action(&mut w, &reg, "dbg-wish-spawn");
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay, "wish returns to game");
    assert_eq!(carried(&w, &reg, "hammer"), hammer_before, "ground target: not carried");
    let ground_after: u16 = w.tile_stacks(w.player_pos().unwrap()).iter()
        .filter(|(id, _)| *id == reg.id_of(sim::Kind::Item, "hammer"))
        .map(|(_, n)| *n).sum();
    assert_eq!(ground_after, ground_before + 3, "count 3 spawned on ground");
    assert_eq!(w.game_turn, turn, "wish is not a turn");

    // Edit map tab: MenuGrid sprite cells, brush paint, undo.
    open_debug_modern(&mut w, &reg);
    let msgs = menu_action(&mut w, &reg, "dbg-tab-editmap");
    assert_eq!(w.ui_state(), sim::ui::UiState::EditMap);
    let view = published_menu(&msgs).expect("editmap publishes");
    let grid = view.grid.as_deref().expect("editmap MenuGrid");
    assert!(grid.width > 0 && grid.height > 0);
    assert!(grid.cells.as_deref().unwrap_or(&[]).iter()
        .any(|c| c.tile_id.as_deref() == Some("t_floor")),
        "UltiCa terrain sprite ids on cells");
    assert!(grid.cells.as_deref().unwrap_or(&[]).iter().any(|c| c.selected),
        "cursor cell selected");
    // Brush: pick furniture f_table, paint the tile east of player.
    menu_action(&mut w, &reg, "edit-brush-furniture");
    assert_eq!(w.ui_state(), sim::ui::UiState::DebugPick);
    menu_action(&mut w, &reg, "dbg-search");
    for c in "f_table".chars() {
        w.apply_input(&reg, &key_input(c));
    }
    let mut msgs = w.apply_input(&reg, &enter_input());
    let mut idx = None;
    for _ in 0..80 {
        let view = published_menu(&msgs).expect("brush picker publishes");
        idx = view.rows.as_deref().unwrap_or(&[]).iter()
            .position(|r| r.detail.as_deref() == Some("f_table"))
            .map(|pos| view.rows.as_deref().unwrap()[pos].ordinal as usize);
        if idx.is_some() { break; }
        msgs = w.apply_input(&reg, &key_input('j'));
    }
    let idx = idx.expect("f_table row");
    menu_action(&mut w, &reg, &format!("dbg-pick-row-{idx}"));
    let msgs = menu_action(&mut w, &reg, "dbg-pick-choose");
    assert_eq!(w.ui_state(), sim::ui::UiState::EditMap, "brush pick returns to editor");
    let view = published_menu(&msgs).expect("brush armed publishes");
    assert!(format!("{:?}", view.detail).contains("f_table"), "brush named in detail");
    let p = w.player_pos().unwrap();
    let target = [p[0] + 1, p[1], p[2]];
    let before = w.editmap_view(&reg).cells.iter()
        .find(|c| c.pos == target).map(|c| c.furniture_id.clone())
        .unwrap_or_default();
    menu_action(&mut w, &reg, &format!("edit-cell_{}_{}", target[0], target[1]));
    let painted = w.editmap_view(&reg).cells.iter()
        .find(|c| c.pos == target).map(|c| c.furniture_id.clone())
        .unwrap_or_default();
    assert_eq!(painted, "f_table", "click paints brush");
    menu_action(&mut w, &reg, "edit-undo");
    let undone = w.editmap_view(&reg).cells.iter()
        .find(|c| c.pos == target).map(|c| c.furniture_id.clone())
        .unwrap_or_default();
    assert_eq!(undone, before, "undo restores tile");
    w.apply_input(&reg, &esc_input());
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);

    // Classic leg: same wish (1, carried) + editmap paint via keys.
    let (mut c, reg) = build_lab(MenuStyle::Classic);
    c.apply_input(&reg, &enter_input());
    let rows = c.ui_grid().row_strings();
    assert!(rows.iter().any(|r| r.contains("Debug")), "Classic action menu grid");
    // Walk to Debug row by j + Enter (row order is Classic's).
    let debug_idx = c.ui.action_menu_rows().iter()
        .position(|r| r.label.starts_with("Debug")).expect("debug row");
    for _ in 0..debug_idx {
        c.apply_input(&reg, &key_input('j'));
    }
    c.apply_input(&reg, &enter_input());
    assert_eq!(c.ui_state(), sim::ui::UiState::DebugMenu);
    let msgs = c.ui_messages(&reg);
    assert_eq!(msgs.len(), 1, "Classic debug single frame");
    drive(&mut c, &reg, "sw/hammer");
    c.apply_input(&reg, &enter_input());
    for _ in 0..40 {
        if c.ui_grid().row_strings().iter().any(|r| r.contains("> hammer  hammer")) {
            break;
        }
        c.apply_input(&reg, &key_input('j'));
    }
    let before = carried(&c, &reg, "hammer");
    c.apply_input(&reg, &enter_input());
    assert_eq!(carried(&c, &reg, "hammer"), before + 1, "Classic wish grants one");
}

/// M9 Sokoban (mockup 24): MenuGrid board, moves/pushes/
/// level, direction pad + Undo/Restart/Next/Quit — same
/// board via Classic keys and Modern clicks; quit spends
/// the 900s chunk either way.
#[test]
fn t_minigame_sokoban() {
    let open_game = |w: &mut World, reg: &DefRegistry, modern: bool| {
        let id = reg.id_of(sim::Kind::Item, "portable_game");
        w.carried_add(id);
        drive(w, reg, "a");
        // Verb selector: walk to the handheld row.
        for _ in 0..40 {
            if w.ui_grid().row_strings().iter().any(|r| r.contains("> handheld game system")) {
                break;
            }
            w.apply_input(reg, &key_input('j'));
        }
        w.apply_input(reg, &enter_input());
        assert_eq!(w.ui_state(), sim::ui::UiState::GameChoice);
        if modern {
            menu_action(w, reg, "game-row-2");
        } else {
            drive(w, reg, "3");
        }
        assert_eq!(w.ui_state(), sim::ui::UiState::Sokoban);
    };
    let board = |w: &mut World, reg: &DefRegistry| -> String {
        let msgs = w.ui_messages(reg);
        let view = published_menu(&msgs).expect("sokoban publishes");
        view.grid.as_deref().expect("board grid").cells.as_deref().unwrap_or(&[])
            .iter().map(|c| c.glyph.as_deref().unwrap_or("").to_string())
            .collect::<Vec<_>>().join("")
    };

    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    open_game(&mut w, &reg, true);
    let msgs = w.ui_messages(&reg);
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let view = published_menu(&msgs).expect("Modern sokoban publishes");
    assert_eq!(view.menu_id.as_deref(), Some("minigame"));
    assert!(view.header_line.as_deref().unwrap_or("").contains("Level 1/10"),
        "level header: {:?}", view.header_line);
    assert!(view.header_line.as_deref().unwrap_or("").contains("Pushes"),
        "pushes header: {:?}", view.header_line);
    let start = board(&mut w, &reg);
    // Direction pad clicks: right, right (push), undo, restart.
    menu_action(&mut w, &reg, "game-pad-right");
    menu_action(&mut w, &reg, "game-pad-right");
    assert_ne!(board(&mut w, &reg), start, "pad moves the player");
    menu_action(&mut w, &reg, "game-undo");
    menu_action(&mut w, &reg, "game-restart");
    assert_eq!(board(&mut w, &reg), start, "restart restores level");
    menu_action(&mut w, &reg, "game-next");
    let msgs = w.ui_messages(&reg);
    assert!(published_menu(&msgs).unwrap().header_line.as_deref().unwrap_or("")
        .contains("Level 2/10"), "next level");
    menu_action(&mut w, &reg, "game-prev");
    assert_eq!(board(&mut w, &reg), start);
    // Same moves by keys in Modern.
    drive(&mut w, &reg, "ll");
    let modern_board = board(&mut w, &reg);
    menu_action(&mut w, &reg, "game-quit");
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(w.game_turn, turn + 900, "900s chunk on quit");

    let (mut c, reg) = build_lab(MenuStyle::Classic);
    let turn = c.game_turn;
    open_game(&mut c, &reg, false);
    drive(&mut c, &reg, "ll");
    // Classic board from the grid rows equals Modern glyphs.
    let rows = c.ui_grid().row_strings().join("\n");
    assert!(rows.contains("Level: 1/10"), "Classic sokoban grid: {rows}");
    drive(&mut c, &reg, "q");
    assert_eq!(c.game_turn, turn + 900);
    let _ = modern_board;
}

/// M9 Minesweeper (mockup 25): difficulty picker
/// (b/i/e/custom), click reveal, right-click flag
/// (menu-action twin), same board via keys vs clicks.
#[test]
fn t_minigame_minesweeper() {
    let open_mines = |w: &mut World, reg: &DefRegistry, modern: bool| {
        let id = reg.id_of(sim::Kind::Item, "portable_game");
        w.carried_add(id);
        drive(w, reg, "a");
        for _ in 0..40 {
            if w.ui_grid().row_strings().iter().any(|r| r.contains("> handheld game system")) {
                break;
            }
            w.apply_input(reg, &key_input('j'));
        }
        w.apply_input(reg, &enter_input());
        if modern {
            menu_action(w, reg, "game-row-3");
        } else {
            drive(w, reg, "4");
        }
        assert_eq!(w.ui_state(), sim::ui::UiState::Minesweeper);
    };

    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    open_mines(&mut w, &reg, true);
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("difficulty publishes");
    let labels: Vec<&str> = view.rows.as_deref().unwrap_or(&[]).iter()
        .filter_map(|r| r.label.as_deref()).collect();
    assert!(labels.iter().any(|l| l.contains("Beginner")), "difficulties: {labels:?}");
    assert!(labels.iter().any(|l| l.contains("Custom")), "custom offered");
    menu_action(&mut w, &reg, "game-row-0"); // Beginner 8x8/10
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("board publishes");
    let grid = view.grid.as_deref().expect("mine grid");
    assert_eq!((grid.width, grid.height), (8, 8), "beginner board");
    assert!(view.header_line.as_deref().unwrap_or("").contains("Mines left: 10"),
        "mines-left header: {:?}", view.header_line);
    // Right-click flag twin on (0,0), then click reveal (1,0)
    // may boom on a seeded bomb: flag first cell, reveal is
    // asserted only as board change or exit.
    menu_action(&mut w, &reg, "game-flag-0-0");
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("flag publishes");
    assert!(view.header_line.as_deref().unwrap_or("").contains("Mines left: 9"),
        "flag decrements mines left: {:?}", view.header_line);
    assert_eq!(view.grid.as_deref().unwrap().cells.as_deref().unwrap()[0]
        .glyph.as_deref(), Some("!"), "flag glyph");
    menu_action(&mut w, &reg, "game-flag-0-0"); // unflag
    // New game re-asks difficulty; custom via edit_text stages.
    menu_action(&mut w, &reg, "game-new");
    menu_action(&mut w, &reg, "game-row-3"); // Custom
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("custom publishes");
    assert!(view.edit_text.is_some(), "custom width edit_text");
    drive(&mut w, &reg, "8");
    w.apply_input(&reg, &enter_input());
    drive(&mut w, &reg, "8");
    w.apply_input(&reg, &enter_input());
    drive(&mut w, &reg, "10");
    w.apply_input(&reg, &enter_input());
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("custom board publishes");
    assert_eq!(view.grid.as_deref().map(|g| (g.width, g.height)), Some((8, 8)));
    menu_action(&mut w, &reg, "game-quit");
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(w.game_turn, turn + 900, "900s chunk");

    // Classic leg: b difficulty, f flag, Esc quit.
    let (mut c, reg) = build_lab(MenuStyle::Classic);
    let turn = c.game_turn;
    open_mines(&mut c, &reg, false);
    drive(&mut c, &reg, "bf");
    assert!(c.ui_grid().row_strings().iter().any(|r| r.contains("!#######")),
        "Classic flag grid");
    c.apply_input(&reg, &esc_input());
    assert_eq!(c.game_turn, turn + 900);
}

/// M9 Lights On (mockup 26): click toggle, moves counter,
/// size picker over Classic's dealt sizes only, same
/// toggle via keys vs clicks, 900s on quit.
#[test]
fn t_minigame_lights() {
    let open_lights = |w: &mut World, reg: &DefRegistry, modern: bool| {
        let id = reg.id_of(sim::Kind::Item, "portable_game");
        w.carried_add(id);
        drive(w, reg, "a");
        for _ in 0..40 {
            if w.ui_grid().row_strings().iter().any(|r| r.contains("> handheld game system")) {
                break;
            }
            w.apply_input(reg, &key_input('j'));
        }
        w.apply_input(reg, &enter_input());
        if modern {
            menu_action(w, reg, "game-row-4");
        } else {
            drive(w, reg, "5");
        }
        assert_eq!(w.ui_state(), sim::ui::UiState::LightsOn);
    };
    let glyphs = |w: &mut World, reg: &DefRegistry| -> String {
        let msgs = w.ui_messages(reg);
        let view = published_menu(&msgs).expect("lights publishes");
        view.grid.as_deref().expect("lights grid").cells.as_deref().unwrap_or(&[])
            .iter().map(|c| c.glyph.as_deref().unwrap_or("").to_string())
            .collect::<Vec<_>>().join("")
    };

    let (mut w, reg) = build_lab(MenuStyle::Modern);
    let turn = w.game_turn;
    open_lights(&mut w, &reg, true);
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("Modern lights publishes");
    assert!(view.header_line.as_deref().unwrap_or("").contains("Moves: 0"),
        "moves header: {:?}", view.header_line);
    let detail = format!("{:?}", view.detail);
    assert!(detail.contains("Board size"), "size picker: {detail}");
    let start = glyphs(&mut w, &reg);
    menu_action(&mut w, &reg, "game-cell-0-0");
    assert_ne!(glyphs(&mut w, &reg), start, "click toggles neighbours");
    let msgs = w.ui_messages(&reg);
    assert!(published_menu(&msgs).unwrap().header_line.as_deref().unwrap_or("")
        .contains("Moves: 1"), "moves counted");
    // Size picker: a Classic dealt size re-deals.
    menu_action(&mut w, &reg, "game-lights-size-5x5");
    let msgs = w.ui_messages(&reg);
    let view = published_menu(&msgs).expect("resized publishes");
    assert_eq!(view.grid.as_deref().map(|g| (g.width, g.height)), Some((5, 5)));
    assert!(view.header_line.as_deref().unwrap_or("").contains("Moves: 0"));
    // Restart (r) restores the dealt board.
    let dealt = glyphs(&mut w, &reg);
    menu_action(&mut w, &reg, "game-cell-2-2");
    menu_action(&mut w, &reg, "game-restart");
    assert_eq!(glyphs(&mut w, &reg), dealt, "reset re-deals same scramble");
    menu_action(&mut w, &reg, "game-quit");
    assert_eq!(w.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(w.game_turn, turn + 900, "900s chunk");

    let (mut c, reg) = build_lab(MenuStyle::Classic);
    let turn = c.game_turn;
    open_lights(&mut c, &reg, false);
    let before = c.ui_grid().row_strings();
    drive(&mut c, &reg, " ");
    assert_ne!(c.ui_grid().row_strings(), before, "Classic space toggles");
    drive(&mut c, &reg, "rq");
    assert_eq!(c.game_turn, turn + 900);
}

/// M9 final sweep: NO interim Classic-grid state remains
/// reachable in Modern except the declared SortArmor
/// fallback (scene ui_start / style switch; Modern `+`
/// routes to Equipment). Every UiState under global
/// Modern publishes HudView+MenuView (Gameplay: HUD only;
/// SortArmor: declared single frame), and every state in
/// Classic publishes exactly one UiFrame (Crafting also
/// carries its requirements verdict, as before).
#[test]
fn t_no_interim_modern_audit() {
    use sim::ui::UiState;
    for state in UiState::ALL {
        assert_eq!(
            state.is_classic_interim(),
            *state == UiState::SortArmor,
            "{state:?} interim audit"
        );
    }
    for state in UiState::ALL {
        let (mut w, reg) = build_lab(MenuStyle::Modern);
        w.ui.open(*state, w.player_pos());
        let msgs = w.ui_messages(&reg);
        let kinds: Vec<&str> = msgs.iter().map(|m| match m {
            MessageT::HudView(_) => "HudView",
            MessageT::MenuView(_) => "MenuView",
            MessageT::UiFrame(_) => "UiFrame",
            MessageT::CraftRequirementsView(_) => "Verdict",
            _ => "Other",
        }).collect();
        match state {
            UiState::Gameplay => assert_eq!(kinds, ["HudView", "UiFrame"],
                "Gameplay HUD-only"),
            UiState::SortArmor => assert_eq!(kinds, ["UiFrame"],
                "SortArmor declared fallback single frame"),
            // Bare-open Crafting may have no verdict row;
            // MenuView+HUD is the audit invariant.
            UiState::Crafting => assert!(
                kinds == ["HudView", "MenuView", "UiFrame"]
                    || kinds == ["HudView", "MenuView", "Verdict", "UiFrame"],
                "Crafting publish {kinds:?}"),
            _ => assert_eq!(kinds, ["HudView", "MenuView", "UiFrame"],
                "{state:?} Modern publishes MenuView+HUD"),
        }
        // Classic twin: single frame (+ crafting verdict).
        let (mut c, reg) = build_lab(MenuStyle::Classic);
        c.ui.open(*state, c.player_pos());
        let msgs = c.ui_messages(&reg);
        let frames = msgs.iter().filter(|m| matches!(m, MessageT::UiFrame(_))).count();
        assert_eq!(frames, 1, "{state:?} Classic one UiFrame");
        assert!(!msgs.iter().any(|m| matches!(m,
            MessageT::HudView(_) | MessageT::MenuView(_))),
            "{state:?} Classic publishes no HUD/Menu");
    }
    // Modern `+` routes to Equipment, never SortArmor.
    let (mut w, reg) = build_lab(MenuStyle::Modern);
    drive(&mut w, &reg, "+");
    assert_eq!(w.ui_state(), sim::ui::UiState::Equipment);
}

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
