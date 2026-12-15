//! Classic-menus slice 1 gate: Help (searchable
//! keybindings), List items/monsters (`V`), and the
//! in-game Options home (Enter action menu + Modern
//! palette entry), all Classic-first.
//!
//! Interim Modern rule (documented in ui.rs): the new
//! Classic states have NO Modern renderer and NO MenuView
//! publish yet, so under global Modern they render the
//! Classic grid with no HudView seating/suppression. The
//! Modern legs below assert exactly that, explicitly —
//! they are not Modern-equivalence claims.

use std::path::PathBuf;

use proto::{InputKind, InputT, MessageT};
use sim::ui::MenuStyle;
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
const KEY_TAB: i32 = 0x1003;
const KEY_F4: i32 = 0x1101 + 3;
const KEY_KEYPAD_0: i32 = 0x1200;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

fn key(c: char) -> InputT {
    code(c as i32)
}
fn code(key_code: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = key_code;
    input.pressed = true;
    input
}

fn build_lab(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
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

fn rows(world: &World) -> Vec<String> {
    world.ui_grid().row_strings()
}
fn contains(world: &World, token: &str) -> bool {
    rows(world).iter().any(|r| r.contains(token))
}
fn state(world: &World) -> String {
    format!("{:?}", world.ui_state())
}
fn drive(world: &mut World, reg: &DefRegistry, keys: &str) {
    for c in keys.chars() {
        world.apply_input(reg, &key(c));
    }
}
fn click_text(world: &mut World, reg: &DefRegistry, token: &str) {
    let grid = rows(world);
    let layout = world.ui.layout();
    for (r, row) in grid.iter().enumerate() {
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
    panic!("click_text: {token:?} not in grid: {grid:?}");
}
fn wheel(world: &mut World, reg: &DefRegistry, delta: i32) {
    let mut input = InputT::default();
    input.kind = InputKind::Wheel;
    input.wheel_delta = delta;
    input.pressed = true;
    world.apply_input(reg, &input);
}

/// Help opens on BOTH CDDA bindings: `?` is the global
/// HELP_KEYBINDINGS action (registered in DEFAULTMODE,
/// game.cpp) and `0`/KEYPAD_0 is DEFAULTMODE `help`.
/// Search is the FILTER pattern (`/` or `f`, type, Enter
/// commits, Esc while editing clears the filter — CDDA
/// input_context display_menu), `r` resets, Esc/`q` close
/// when not editing. No turn anywhere.
#[test]
fn help_opens_searches_and_closes_without_a_turn() {
    for opener in [key('?'), key('0'), code(KEY_KEYPAD_0)] {
        let (mut world, reg) = build_lab(MenuStyle::Classic);
        let turn = world.game_turn;
        world.apply_input(&reg, &opener);
        assert_eq!(state(&world), "Help", "opener {opener:?}");
        assert!(contains(&world, "Keybindings"), "{:?}", rows(&world));
        assert!(contains(&world, "List all items"), "real CDDA rows: {:?}", rows(&world));
        // Filter: / opens entry, typing filters live.
        drive(&mut world, &reg, "/inventory");
        assert!(contains(&world, "Open inventory"), "{:?}", rows(&world));
        assert!(!contains(&world, "List all items"), "filtered out: {:?}", rows(&world));
        // Enter commits; q then closes (not editing).
        world.apply_input(&reg, &code(KEY_ENTER));
        assert_eq!(state(&world), "Help");
        drive(&mut world, &reg, "q");
        assert_eq!(state(&world), "Gameplay");
        assert_eq!(world.game_turn, turn, "help is never a turn");
    }
    // Esc while editing clears the filter and stays open
    // (CDDA HELP_KEYBINDINGS filter status); Esc again closes.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "?/inventory");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Help", "Esc in filter entry clears, stays");
    assert!(contains(&world, "List all items"), "filter cleared: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    // Navigation + wheel + click move the cursor, no turn.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "?jj");
    assert_eq!(world.ui.cursor(), 2);
    wheel(&mut world, &reg, 1);
    assert_eq!(world.ui.cursor(), 3, "wheel moves help cursor");
    click_text(&mut world, &reg, "Move north");
    assert_ne!(world.ui.cursor(), 3, "click selects a help row");
    assert_eq!(world.game_turn, turn);
}

/// List items (`V`, DEFAULTMODE listitems; also LOOK
/// LIST_ITEMS): real visible ground stacks + monsters,
/// Tab switches items/monsters, `s` cycles CDDA sort
/// modes, `e` examines (detail), filter works, Esc/q
/// close (back to Look when opened from Look). No turn.
#[test]
fn list_items_shows_real_visible_stacks_and_monsters() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "V");
    assert_eq!(state(&world), "ListItems", "{:?}", rows(&world));
    // parity_lab ground row west of the player (8,8):
    // hammer (7,8), 9mm (6,8), apple (5,8), rock (4,8).
    for name in ["hammer", "apple", "rock"] {
        assert!(contains(&world, name), "{name} listed: {:?}", rows(&world));
    }
    assert!(contains(&world, "distance"), "sort mode shown: {:?}", rows(&world));
    // Sort cycle: distance -> name (apple first).
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "name"), "{:?}", rows(&world));
    let grid = rows(&world);
    let apple = grid.iter().position(|r| r.contains("apple")).unwrap();
    let rock = grid.iter().position(|r| r.contains("rock")).unwrap();
    assert!(apple < rock, "name sort orders rows: {grid:?}");
    // Examine shows real detail for the cursor row.
    drive(&mut world, &reg, "e");
    assert!(contains(&world, "apple"), "{:?}", rows(&world));
    // Filter narrows to the hammer.
    drive(&mut world, &reg, "/hammer");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "hammer"));
    assert!(!contains(&world, "apple"), "filtered: {:?}", rows(&world));
    drive(&mut world, &reg, "r");
    assert!(contains(&world, "apple"), "r resets filter: {:?}", rows(&world));
    // Tab to monsters (zombie is outdoors; may or may not
    // be visible — the tab itself must render honestly).
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "Monsters"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "Items"), "{:?}", rows(&world));
    // Navigate + wheel + click.
    drive(&mut world, &reg, "j");
    wheel(&mut world, &reg, 1);
    click_text(&mut world, &reg, "hammer");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "listing is never a turn");

    // From Look, V opens the list and Esc returns to Look
    // (CDDA look_around LIST_ITEMS continues the look loop).
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, ";V");
    assert_eq!(state(&world), "ListItems");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "LookAround");
}

/// Enter is CDDA's action_menu. Categories open entry
/// lists; entries execute through the same key paths;
/// Options is reachable in-game and Esc returns to
/// Gameplay (not stranded in MainMenu). No turn for
/// opening/navigating/Options.
#[test]
fn action_menu_executes_and_options_returns_to_gameplay() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "ActionMenu", "{:?}", rows(&world));
    assert!(contains(&world, "Actions"), "{:?}", rows(&world));
    assert!(contains(&world, "Options"), "{:?}", rows(&world));
    assert!(contains(&world, "Help"), "{:?}", rows(&world));
    // Click Options: opens Options; Esc returns to Gameplay.
    click_text(&mut world, &reg, "Options");
    assert_eq!(state(&world), "Options", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "in-game Options returns to Gameplay");
    assert_eq!(world.game_turn, turn);
    // Category -> entry execution: Look category, then
    // "List all items" entry opens ListItems.
    world.apply_input(&reg, &code(KEY_ENTER));
    click_text(&mut world, &reg, "Look");
    assert!(contains(&world, "List all items"), "{:?}", rows(&world));
    click_text(&mut world, &reg, "List all items");
    assert_eq!(state(&world), "ListItems");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    // Keyboard execution: Enter, navigate to Help, Enter.
    world.apply_input(&reg, &code(KEY_ENTER));
    for _ in 0..16 {
        let grid = rows(&world);
        if grid.iter().any(|r| r.contains('>') && r.contains("Help")) {
            break;
        }
        drive(&mut world, &reg, "j");
    }
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Help", "{:?}", rows(&world));
    assert_eq!(world.game_turn, turn, "action menu/help cost no turn");
}

/// Options origin tracking: from MainMenu Settings it
/// returns to MainMenu; from the Modern palette it
/// returns to Gameplay.
#[test]
fn options_origin_is_tracked() {
    // MainMenu origin (existing path, pinned).
    let (mut world, reg) = build_lab_ui_start(MenuStyle::Classic, "main-menu");
    // Settings tab (t), Enter on Options entry.
    drive(&mut world, &reg, "t");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Options", "{:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "MainMenu", "MainMenu origin returns to MainMenu");

    // Palette origin (Modern): F4, type options, Enter.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let turn = world.game_turn;
    world.apply_input(&reg, &code(KEY_F4));
    assert_eq!(state(&world), "Palette");
    drive(&mut world, &reg, "options");
    assert!(contains(&world, "Options"), "palette indexes Options: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Options", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "palette Options returns to Gameplay");
    assert_eq!(world.game_turn, turn);
}

/// Interim Modern: new Classic states render the Classic
/// grid under global Modern and publish NO MenuView and
/// NO HudView (no HUD seating/suppression) until their
/// Modern slices land.
#[test]
fn interim_modern_renders_classic_grid_without_publish() {
    for opener in [key('?'), key('V'), code(KEY_ENTER)] {
        let (mut world, reg) = build_lab(MenuStyle::Modern);
        let msgs = world.apply_input(&reg, &opener);
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
            "no MenuView for interim Classic state {opener:?}: {msgs:?}"
        );
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "no HudView seating for interim Classic state {opener:?}"
        );
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::UiFrame(_))),
            "Classic grid frame still publishes"
        );
    }
    // Same grid text Classic vs Modern for Help.
    let (mut classic, reg) = build_lab(MenuStyle::Classic);
    classic.apply_input(&reg, &key('?'));
    let (mut modern, reg) = build_lab(MenuStyle::Modern);
    modern.apply_input(&reg, &key('?'));
    assert_eq!(rows(&classic), rows(&modern), "interim: identical Classic grid");
}
