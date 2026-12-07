//! Menu-redesign mockup gate (plan
//! ~/workspace/your_files/menu-redesign-plan-2026-12-07.md §6):
//! ONE mockup that passes unit tests — a real Modern inventory
//! grid rendered by the sim, not a hand-drawn PNG.
//!
//! The gate is dual-drive equivalence plus Modern-only grid
//! assertions. It compares world effects and UI outcomes
//! between Classic and Modern, never pixels or layout: the
//! styles are supposed to look different.
//!
//! Failing-first: written before any `MenuStyle` existed, so
//! the Modern leg fails (no Modern renderer) until the
//! implementation lands. Classic is the parity oracle and is
//! never edited to match Modern.

use std::path::PathBuf;

use proto::{InputKind, InputT, MessageT, UiFrameT, UiMode};
use sim::ui::MenuStyle;
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;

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
/// marker (both styles draw `"> {invlet} {name}"`).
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
    LABELS
        .into_iter()
        .filter(|label| contains(rows, label))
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
    // Invlets: the first row carries `a`.
    assert!(contains(&rows, "a Glock"), "invlet 'a' on the first row");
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
