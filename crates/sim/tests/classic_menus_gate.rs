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

// ---- Classic-menus slice 2: crafting/inventory polish ----

fn carried_count(world: &World, reg: &DefRegistry, sid: &str) -> u16 {
    let id = reg.id_of(sim::defs::Kind::Item, sid);
    world
        .carried_items()
        .iter()
        .filter(|(s, _)| *s == id)
        .map(|(_, n)| *n)
        .sum()
}

/// Batch crafting (CRA-08, CDDA CYCLE_BATCH `b`): `b`
/// toggles batch mode — the list becomes 1x..50x copies of
/// the selected recipe (crafting_gui.cpp), cursor+1 is the
/// batch size, detail components/time scale, Enter crafts
/// the whole batch (components, result count, linear time
/// — defs carry no batch_time_factors, declared), `b`
/// again returns to the recipe list. Insufficient
/// components for the full batch refuse with the scaled
/// need named, nothing consumed, no turn. Modern leg
/// (interim): `b` works through the shared handler and
/// execution scales, but no Modern batch widget/label is
/// added (grid detail values scale; payload has no Batch).
#[test]
fn batch_crafting_cycles_scales_and_refuses() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    drive(&mut world, &reg, "b");
    assert!(contains(&world, "1x pebble"), "batch list: {:?}", rows(&world));
    assert!(contains(&world, "Batch: x1"), "batch detail: {:?}", rows(&world));
    drive(&mut world, &reg, "jj");
    assert!(contains(&world, "Batch: x3"), "batch x3: {:?}", rows(&world));
    assert!(
        contains(&world, "3 rock (have 8)"),
        "scaled components: {:?}",
        rows(&world)
    );
    assert!(contains(&world, "3 minutes"), "scaled time: {:?}", rows(&world));
    assert_eq!(world.game_turn, turn, "batch selection is not a turn");
    world.apply_input(&reg, &code(KEY_ENTER)); // craft x3
    assert_eq!(world.game_turn, turn + 180, "linear batch time 3x60s");
    assert_eq!(carried_count(&world, &reg, "rock"), 0, "3 rocks consumed");
    assert_eq!(carried_count(&world, &reg, "pebble"), 3, "3 pebbles produced");
    assert!(
        world.messages.last().is_some_and(|m| m.text.contains("x3")),
        "batch message: {:?}",
        world.messages.last().map(|m| &m.text)
    );
    assert_eq!(state(&world), "Crafting", "menu stays open after batch");
    // b exits batch mode back to the recipe list.
    drive(&mut world, &reg, "b");
    assert!(!contains(&world, "3x pebble"), "batch list gone: {:?}", rows(&world));
    assert!(contains(&world, "pebble"), "recipe list back: {:?}", rows(&world));

    // Refusal: batch 9 needs 9 rock, have 8 (3 carried + 5 ground).
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    let carried = world.carried_items().to_vec();
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "bjjjjjjjj"); // batch x9
    assert!(contains(&world, "Batch: x9"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.game_turn, turn, "batch refusal spends no time");
    assert_eq!(world.carried_items(), carried.as_slice(), "nothing consumed");
    assert!(
        world.messages.last().is_some_and(|m| m.text.contains("9 rock")),
        "refusal names scaled need: {:?}",
        world.messages.last().map(|m| &m.text)
    );
    assert_eq!(state(&world), "Crafting");

    // Modern interim leg: b + cursor + Enter scales the
    // craft through the shared handler; no batch widget.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let turn = world.game_turn;
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &code(KEY_ENTER));
    let msgs = world.apply_input(&reg, &key('b'));
    assert!(
        !format!("{msgs:?}").contains("Batch"),
        "no Modern batch widget in payload"
    );
    drive(&mut world, &reg, "jj");
    assert!(!contains(&world, "Batch:"), "no Modern batch label: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.game_turn, turn + 180, "Modern batch execution scales");
    assert_eq!(carried_count(&world, &reg, "pebble"), 3);
}

/// Compare items (INV-15/CRA-12): DEFAULTMODE `I` picks
/// two carried items; Crafting `I` compares the recipe
/// result to a carried item; Inventory `I` compares the
/// cursor item to a picked item (task-directed extension —
/// CDDA has no INVENTORY COMPARE binding; declared).
/// Side-by-side real def fields; fields defs lack are
/// named, not invented. Esc returns to the origin menu
/// with its cursor intact. No turn.
#[test]
fn compare_items_from_gameplay_inventory_and_crafting() {
    // DEFAULTMODE I: select two, compare, Esc to Gameplay.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "I");
    assert_eq!(state(&world), "CompareSelect", "{:?}", rows(&world));
    assert!(
        contains(&world, "Select two items to compare them."),
        "CDDA hint: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_ENTER)); // first item
    assert_eq!(state(&world), "CompareSelect", "second pick pending");
    drive(&mut world, &reg, "j");
    world.apply_input(&reg, &code(KEY_ENTER)); // second item
    assert_eq!(state(&world), "Compare", "{:?}", rows(&world));
    for token in ["Weight:", "Volume:", "Category:", "not in defs"] {
        assert!(contains(&world, token), "compare shows {token}: {:?}", rows(&world));
    }
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "compare is never a turn");

    // Inventory I: cursor item vs picked item; Esc returns
    // to Inventory with the cursor intact.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "ijj");
    let cursor = world.ui.cursor();
    drive(&mut world, &reg, "I");
    assert_eq!(state(&world), "CompareSelect", "{:?}", rows(&world));
    assert!(
        contains(&world, "Select item to compare with."),
        "CDDA hint: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Compare", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Inventory");
    assert_eq!(world.ui.cursor(), cursor, "inventory cursor intact");

    // Crafting I: recipe result vs carried item.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    let cursor = world.ui.cursor();
    drive(&mut world, &reg, "I");
    assert_eq!(state(&world), "CompareSelect", "{:?}", rows(&world));
    assert!(contains(&world, "pebble"), "result named: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Compare", "{:?}", rows(&world));
    assert!(contains(&world, "pebble"), "result column: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Crafting");
    assert_eq!(world.ui.cursor(), cursor, "crafting cursor intact");

    // Interim Modern: I opens the Classic compare states,
    // no MenuView/HudView publish.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key('I'));
    assert_eq!(state(&world), "CompareSelect");
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
        "no MenuView for interim compare"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "no HudView seating for interim compare"
    );
}

/// Inventory favorite (INV-16, CDDA INVENTORY
/// TOGGLE_FAVORITE `*`): marker on the Classic row,
/// favorites pin first within their category group
/// (bounded form of CDDA's favorite-first sort), session
/// state surviving close/reopen. Modern: `*` toggles the
/// shared set, no Modern marker element (interim).
#[test]
fn inventory_favorite_marker_pin_and_persistence() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let apple = reg.id_of(sim::defs::Kind::Item, "apple");
    world.carried_add(apple); // food group: cracker, then apple
    drive(&mut world, &reg, "i");
    let row_of = |world: &World, token: &str| {
        rows(world).iter().position(|r| r.contains(token)).unwrap()
    };
    assert!(
        row_of(&world, "cracker") < row_of(&world, "apple"),
        "source order before favorite: {:?}",
        rows(&world)
    );
    click_text(&mut world, &reg, "apple");
    drive(&mut world, &reg, "*");
    let grid = rows(&world);
    let apple_row = grid.iter().find(|r| r.contains("apple")).unwrap();
    assert!(apple_row.contains('*'), "favorite marker: {apple_row:?}");
    assert!(
        row_of(&world, "apple") < row_of(&world, "cracker"),
        "favorite pins first in group: {grid:?}"
    );
    // Persists across close/reopen (session state).
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "i");
    let grid = rows(&world);
    assert!(
        grid.iter().find(|r| r.contains("apple")).unwrap().contains('*'),
        "marker persists on reopen: {grid:?}"
    );
    assert!(row_of(&world, "apple") < row_of(&world, "cracker"), "pin persists");
    // Toggle off restores order and clears the marker.
    click_text(&mut world, &reg, "apple");
    drive(&mut world, &reg, "*");
    let grid = rows(&world);
    assert!(
        !grid.iter().find(|r| r.contains("apple")).unwrap().contains('*'),
        "marker cleared: {grid:?}"
    );
    assert!(row_of(&world, "cracker") < row_of(&world, "apple"), "order restored");

    // Modern: * toggles the shared set; the marker is
    // Classic-only until a Modern presentation is approved.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let apple = reg.id_of(sim::defs::Kind::Item, "apple");
    world.carried_add(apple);
    drive(&mut world, &reg, "i");
    click_text(&mut world, &reg, "apple");
    drive(&mut world, &reg, "*");
    assert!(
        !contains(&world, "* apple"),
        "no Modern favorite marker element: {:?}",
        rows(&world)
    );
    world.ui.set_menu_style(MenuStyle::Classic);
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "i");
    let grid = rows(&world);
    assert!(
        grid.iter().find(|r| r.contains("apple")).unwrap().contains('*'),
        "Modern * toggled the shared favorite set: {grid:?}"
    );
}

/// Related recipes (CRA-10, CDDA RELATED_RECIPES `L`):
/// recipes producing the selected recipe's components
/// (COMPONENTS) and recipes using its result (RESULTS),
/// CDDA's peek_related_recipe shape. Enter jumps the
/// crafting cursor to that recipe; Esc returns with the
/// cursor intact. No turn.
#[test]
fn related_recipes_list_and_jump() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    let cursor = world.ui.cursor();
    drive(&mut world, &reg, "L");
    assert_eq!(state(&world), "RelatedRecipes", "{:?}", rows(&world));
    assert!(contains(&world, "Related recipes"), "{:?}", rows(&world));
    assert!(contains(&world, "COMPONENTS"), "{:?}", rows(&world));
    assert!(contains(&world, "RESULTS"), "{:?}", rows(&world));
    assert!(contains(&world, "gravel"), "pebble consumer listed: {:?}", rows(&world));
    // Esc returns, cursor intact.
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Crafting");
    assert_eq!(world.ui.cursor(), cursor, "cursor intact after Esc");
    // Reopen, pick gravel, Enter jumps to its recipe.
    drive(&mut world, &reg, "L");
    click_text(&mut world, &reg, "gravel");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Crafting", "{:?}", rows(&world));
    assert!(
        contains(&world, "Result: gravel"),
        "cursor jumped to gravel recipe: {:?}",
        rows(&world)
    );
    assert_eq!(world.game_turn, turn, "related navigation is not a turn");
}

/// Drop worn directly (DRO-06): the Classic multidrop
/// selector marks worn rows and dropping one unwears +
/// drops it at the normal drop turn cost. Modern transfer
/// screen is unchanged (still opens, worn marker as
/// before).
#[test]
fn drop_worn_directly_from_classic_selector() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    drive(&mut world, &reg, "W");
    click_text(&mut world, &reg, "t-shirt");
    world.apply_input(&reg, &code(KEY_ENTER)); // wear
    assert!(world.is_worn(tshirt), "t-shirt worn");
    let turn = world.game_turn;
    drive(&mut world, &reg, "d");
    assert_eq!(state(&world), "Drop");
    let grid = rows(&world);
    assert!(
        grid.iter().any(|r| r.contains("t-shirt") && r.contains("(worn)")),
        "worn row marked in multidrop: {grid:?}"
    );
    click_text(&mut world, &reg, "t-shirt (worn)");
    world.apply_input(&reg, &code(KEY_ENTER)); // drop it
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn + 1, "same turn cost as a drop");
    assert!(!world.is_worn(tshirt), "dropping unwears");
    assert_eq!(carried_count(&world, &reg, "tshirt"), 0, "no longer carried");
    let pos = world.player_pos().unwrap();
    assert!(
        world.tile_stacks(pos).iter().any(|&(id, n)| id == tshirt && n >= 1),
        "worn item on the ground: {:?}",
        world.tile_stacks(pos)
    );

    // Modern transfer unchanged: opens with the worn row.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    world.set_worn(tshirt, true);
    drive(&mut world, &reg, "d");
    assert_eq!(state(&world), "Drop");
    assert!(contains(&world, "t-shirt"), "transfer lists worn: {:?}", rows(&world));
    assert!(contains(&world, "[worn]"), "transfer worn marker: {:?}", rows(&world));
}

// ---- Classic-menus slice 2b: durability / repair / properties ----

fn add_item(world: &mut World, reg: &DefRegistry, sid: &str, n: u16) -> u32 {
    let id = reg.id_of(sim::defs::Kind::Item, sid);
    assert_ne!(id, 0, "{sid} in defs");
    for _ in 0..n {
        world.carried_add(id);
    }
    id
}

/// Durability display + item properties (Joey 2026-12-15):
/// per-stack raw damage 0..=4000 (CDDA itype damage_max),
/// level = clamp(1+4*dmg/4000) (itype::damage_level),
/// indicator + material dmg_adj wording (cotton level 3 =
/// "torn"), shown on Classic inventory rows, the
/// item-action detail, and compare — with real protection
/// (material resist x thickness, damage-reduced), warmth,
/// coverage, encumbrance, layer, material from the
/// imported defs/material table. Modern shows none of it
/// yet (mockup pending); the state is shared.
#[test]
fn durability_display_and_item_properties_classic() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    let jacket = add_item(&mut world, &reg, "jacket_leather", 1);
    world.set_item_damage(tshirt, 2000); // level 3
    world.set_item_damage(jacket, 1000); // level 2
    assert_eq!(sim::DefRegistry::damage_level(2000), 3);
    assert_eq!(
        reg.material("cotton").and_then(|m| m.repaired_with.as_deref()),
        Some("cotton_patchwork"),
        "material table imported"
    );
    drive(&mut world, &reg, "i");
    let grid = rows(&world);
    assert!(
        grid.iter().any(|r| r.contains("t-shirt") && r.contains("|.")),
        "condition indicator on Classic row: {grid:?}"
    );
    // Item-action detail for the t-shirt.
    click_text(&mut world, &reg, "t-shirt");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "ItemAction");
    for token in [
        "Condition:",
        "torn",
        "Material: Cotton",
        "Warmth: 5",
        "Layer: Close to skin",
        "Covers torso: coverage 90%",
        "Protection:",
        "bash",
    ] {
        assert!(contains(&world, token), "detail shows {token}: {:?}", rows(&world));
    }
    world.apply_input(&reg, &code(KEY_ESCAPE));
    // Compare jacket (cursor) vs t-shirt: real armor values
    // replace slice 2's "(not in defs)" armor footer.
    click_text(&mut world, &reg, "leather jacket");
    drive(&mut world, &reg, "I");
    assert_eq!(state(&world), "CompareSelect");
    click_text(&mut world, &reg, "t-shirt");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Compare", "{:?}", rows(&world));
    for token in ["Warmth: 25", "Layer: Outer", "encumbrance 8-12", "cut 2.6"] {
        assert!(contains(&world, token), "compare shows {token}: {:?}", rows(&world));
    }
    assert!(
        !contains(&world, "armor protection: not in defs"),
        "armor protection now real: {:?}",
        rows(&world)
    );

    // Modern interim: no condition marker / property
    // element in the Modern inventory; state is shared.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    world.set_item_damage(tshirt, 2000);
    drive(&mut world, &reg, "i");
    assert!(!contains(&world, "|."), "no Modern condition marker: {:?}", rows(&world));
    assert!(!contains(&world, "Warmth"), "no Modern property element: {:?}", rows(&world));
    assert_eq!(world.item_damage(tshirt), 2000, "shared state");
}

/// Damage source: combat hits on the player damage worn
/// armor covering the hit part (CDDA logistic chance);
/// unworn items take no condition damage; exceeding the
/// 4000 ceiling destroys one unit and unwears.
#[test]
fn combat_hits_damage_worn_armor() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    world.set_worn(tshirt, true);
    let pid = world.player_id.unwrap();
    for _ in 0..300 {
        if world.item_damage(tshirt) > 0 {
            break;
        }
        world.damage_entity(&reg, pid, 20);
    }
    assert!(world.item_damage(tshirt) > 0, "worn armor took condition damage");
    assert!(
        world.messages.iter().any(|m| m.text.contains("t-shirt")),
        "damage logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Control: not worn -> no condition damage.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    let pid = world.player_id.unwrap();
    for _ in 0..100 {
        world.damage_entity(&reg, pid, 20);
    }
    assert_eq!(world.item_damage(tshirt), 0, "unworn item undamaged");
    // Destruction at the ceiling.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    world.set_worn(tshirt, true);
    world.set_item_damage(tshirt, 4000);
    let pid = world.player_id.unwrap();
    for _ in 0..1000 {
        if carried_count(&world, &reg, "tshirt") == 0 {
            break;
        }
        world.damage_entity(&reg, pid, 20);
    }
    assert_eq!(carried_count(&world, &reg, "tshirt"), 0, "destroyed at ceiling");
    assert!(!world.is_worn(tshirt), "destruction unwears");
}

/// Repair success (CDDA Apply-the-tool flow): `a` on the
/// sewing kit opens "Repair what?" with CDDA's columns;
/// Enter runs the FULL attempt loop — components consumed
/// per damage step, condition restored to intact, time
/// spent, tool not consumed. Item-action activate (`a`)
/// reaches the same selector. Esc costs no turn.
#[test]
fn repair_success_consumes_material_and_time() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    add_item(&mut world, &reg, "sewing_kit", 1);
    add_item(&mut world, &reg, "cotton_patchwork", 2);
    world.set_item_damage(tshirt, 2000);
    world.set_player_skill("tailor", 10);
    let turn = world.game_turn;
    drive(&mut world, &reg, "a");
    assert_eq!(state(&world), "VerbSelect");
    click_text(&mut world, &reg, "sewing kit");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "RepairSelect", "{:?}", rows(&world));
    for token in ["Repair what?", "t-shirt", "cotton patch (2/1)", "success", "difficulty 1"] {
        assert!(contains(&world, token), "repair row shows {token}: {:?}", rows(&world));
    }
    assert_eq!(world.game_turn, turn, "opening repair is not a turn");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay", "{:?}", rows(&world));
    assert_eq!(world.item_damage(tshirt), 0, "fully repaired");
    assert_eq!(carried_count(&world, &reg, "cotton_patchwork"), 0, "one patch per step");
    assert_eq!(carried_count(&world, &reg, "sewing_kit"), 1, "tool not consumed");
    assert!(world.game_turn > turn, "repair spends time");
    assert!(
        world.messages.iter().any(|m| m.text.contains("repair your t-shirt completely")),
        "CDDA completion line: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );

    // Item-action activate reaches the same selector; Esc
    // is free.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    add_item(&mut world, &reg, "sewing_kit", 1);
    add_item(&mut world, &reg, "cotton_patchwork", 1);
    world.set_item_damage(tshirt, 1000);
    let turn = world.game_turn;
    drive(&mut world, &reg, "i");
    click_text(&mut world, &reg, "sewing kit");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "ItemAction");
    drive(&mut world, &reg, "a");
    assert_eq!(state(&world), "RepairSelect", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "repair navigation is not a turn");
    assert_eq!(world.item_damage(tshirt), 1000, "nothing repaired");
}

/// Repair refusals, each named, no turn, nothing
/// consumed: undamaged (no candidates), missing material,
/// skill too low (zero success chance), wrong tool, and
/// material mismatch through the dispatcher.
#[test]
fn repair_refusals_are_named_and_free() {
    // Undamaged: CDDA's no-candidates line.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "sewing_kit", 1);
    let turn = world.game_turn;
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "sewing kit");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn);
    assert!(
        world.messages.last().is_some_and(|m| m.text.contains("no items that could be repaired")),
        "{:?}",
        world.messages.last().map(|m| &m.text)
    );

    // Missing material: row shows 0/1, Enter refuses in
    // place.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    add_item(&mut world, &reg, "sewing_kit", 1);
    world.set_item_damage(tshirt, 1000);
    world.set_player_skill("tailor", 10);
    let turn = world.game_turn;
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "sewing kit");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "RepairSelect");
    assert!(contains(&world, "cotton patch (0/1)"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "RepairSelect", "refusal stays in selector");
    assert_eq!(world.game_turn, turn, "refusal spends no time");
    assert_eq!(world.item_damage(tshirt), 1000);
    assert!(
        world.messages.last().is_some_and(|m| m.text.contains("don't have enough clean cotton patch")),
        "{:?}",
        world.messages.last().map(|m| &m.text)
    );

    // Skill too low: leather (difficulty 3) at level 4,
    // tailor 0 -> zero success chance.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let jacket = add_item(&mut world, &reg, "jacket_leather", 1);
    add_item(&mut world, &reg, "sewing_kit", 1);
    add_item(&mut world, &reg, "leather", 2);
    world.set_item_damage(jacket, 3000);
    let turn = world.game_turn;
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "sewing kit");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "RepairSelect", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "RepairSelect");
    assert_eq!(world.game_turn, turn);
    assert_eq!(carried_count(&world, &reg, "leather"), 2, "nothing consumed");
    assert!(
        world.messages.last().is_some_and(|m| m.text.contains("beyond your current level of expertise")),
        "{:?}",
        world.messages.last().map(|m| &m.text)
    );

    // Dispatcher refusals: wrong tool, material mismatch,
    // undamaged target.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    let hammer = add_item(&mut world, &reg, "hammer", 1);
    let welder = add_item(&mut world, &reg, "welder", 1);
    let kit = add_item(&mut world, &reg, "sewing_kit", 1);
    world.set_item_damage(tshirt, 1000);
    assert!(world.execute_repair(&reg, hammer, tshirt).is_none());
    assert!(world.messages.last().is_some_and(|m| m.text.contains("cannot repair items with")));
    assert!(world.execute_repair(&reg, welder, tshirt).is_none());
    assert!(world.messages.last().is_some_and(|m| m.text.contains("not made of any of")));
    world.set_item_damage(tshirt, 0);
    assert!(world.execute_repair(&reg, kit, tshirt).is_none());
    assert!(world.messages.last().is_some_and(|m| m.text.contains("cannot improve")));
}

/// Interim Modern repair: the shared Apply handler opens
/// the Classic repair selector under global Modern with
/// no MenuView/HudView publish, and execution works.
#[test]
fn interim_modern_repair_uses_classic_selector() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    add_item(&mut world, &reg, "sewing_kit", 1);
    add_item(&mut world, &reg, "cotton_patchwork", 1);
    world.set_item_damage(tshirt, 1000);
    world.set_player_skill("tailor", 10);
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "sewing kit");
    if state(&world) != "RepairSelect" {
        let msgs = world.apply_input(&reg, &code(KEY_ENTER));
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
            "no MenuView for interim repair"
        );
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "no HudView seating for interim repair"
        );
    }
    assert_eq!(state(&world), "RepairSelect", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.item_damage(tshirt), 0, "Modern-path repair executes");
}
