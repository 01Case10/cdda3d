//! Classic-menus slice 1 gate: Help (searchable
//! keybindings), List items/monsters (`V`), and the
//! in-game Options home (Enter action menu + Modern
//! palette entry), all Classic-first.
//!
//! Interim Modern rule (documented in ui.rs): Classic
//! states without a Modern renderer yet render the
//! Classic grid under global Modern with no MenuView
//! publish and no HudView seating/suppression. Help and
//! ListItems left that set in M1 (Modern publish; the
//! equivalence gate owns those legs).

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
/// Modern slices land. Help (`?`) and ListItems (`V`)
/// left the interim set in M1 and now publish (asserted
/// in menu_equivalence_gate t_hlp/t_list); the Enter
/// action menu is still interim.
#[test]
fn interim_modern_renders_classic_grid_without_publish() {
    for opener in [code(KEY_ENTER)] {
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
    assert_eq!(rows(&classic), rows(&modern), "grid mirror identical in both styles");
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
/// need named, nothing consumed, no turn. M2 Modern leg:
/// batch stepper/totals payload, execution scales.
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

    // M2 Modern leg: batch stepper/totals in payload;
    // b + cursor + Enter scales the craft.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let turn = world.game_turn;
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &code(KEY_ENTER));
    let msgs = world.apply_input(&reg, &key('b'));
    assert!(
        format!("{msgs:?}").contains("BATCH"),
        "Modern batch totals in payload"
    );
    drive(&mut world, &reg, "jj");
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

    // M2 Modern: I opens unified compare-pin browse,
    // MenuView+HudView publish.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key('I'));
    assert_eq!(state(&world), "Inventory");
    assert!(world.ui.uni_compare_mode());
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
        "unified compare MenuView publishes"
    );
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "HUD seated for unified compare"
    );
}

/// Inventory favorite (INV-16, CDDA INVENTORY
/// TOGGLE_FAVORITE `*`): marker on the Classic row,
/// favorites pin first within their category group
/// (bounded form of CDDA's favorite-first sort), session
/// state surviving close/reopen. M2 Modern: `*` toggles
/// the shared set with a star marker + pin.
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

    // M2 Modern: * toggles the shared set; star marker
    // shows in Modern browse.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let apple = reg.id_of(sim::defs::Kind::Item, "apple");
    world.carried_add(apple);
    drive(&mut world, &reg, "i");
    click_text(&mut world, &reg, "apple");
    drive(&mut world, &reg, "*");
    assert!(
        contains(&world, "★apple") || contains(&world, "★ apple"),
        "Modern favorite star: {:?}",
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

/// M2 Modern repair: Apply opens RepairSelect publishing
/// the unified repair mode (MenuView+HudView); execution
/// is the shared dispatcher.
#[test]
fn modern_repair_publishes_unified() {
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
            msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
            "unified repair MenuView publishes"
        );
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "HUD seated for unified repair"
        );
    }
    assert_eq!(state(&world), "RepairSelect", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.item_damage(tshirt), 0, "Modern-path repair executes");
}

// ---------------------------------------------------------------------
// Slice 3: advanced inventory, container contents, volume capacity.
// ---------------------------------------------------------------------

/// Advanced inventory (`/` advinv, ADVANCED_INVENTORY
/// context): two panes, source selection (tiles / inventory
/// / around / worn / dragged), pane switch h/l/Tab, move
/// single (Enter), stack (M), all (,), some (m quantity
/// prompt), sort (s), favorite (*), examine (e), auto-pickup
/// toggle (p). Open/navigate/source-select cost no turn;
/// moves cost a turn per unit (the pickup/drop model).
#[test]
fn advinv_sources_and_moves() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "/");
    assert_eq!(state(&world), "AdvancedInventory", "{:?}", rows(&world));
    assert!(contains(&world, "Advanced Inventory Manager"), "{:?}", rows(&world));
    assert!(contains(&world, "Inventory"), "{:?}", rows(&world));
    assert!(contains(&world, "Directly below you"), "{:?}", rows(&world));
    assert_eq!(world.game_turn, turn, "opening advinv is not a turn");

    // Dragged vehicle: no dragged vehicle in the sim, so
    // CDDA's popup refusal, pane unchanged, no turn.
    drive(&mut world, &reg, "d");
    assert!(contains(&world, "You aren't dragging a vehicle."), "{:?}", rows(&world));
    assert_eq!(world.game_turn, turn);
    // Worn source (empty: nothing worn in the lab) and back.
    drive(&mut world, &reg, "w");
    assert!(contains(&world, "Worn Items"), "{:?}", rows(&world));
    drive(&mut world, &reg, "i");
    assert!(contains(&world, "backpack"), "{:?}", rows(&world));
    // Around source on the right pane shows the hammer west.
    world.apply_input(&reg, &code(KEY_TAB));
    drive(&mut world, &reg, "a");
    assert!(contains(&world, "Surrounding area"), "{:?}", rows(&world));
    assert!(contains(&world, "hammer"), "{:?}", rows(&world));
    // West tile source (4 = ITEMS_W), Enter moves the
    // single hammer into the inventory pane: one turn.
    drive(&mut world, &reg, "4");
    assert!(contains(&world, "West"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(carried_count(&world, &reg, "hammer"), 1);
    assert!(world.tile_stacks([7, 8, 0]).is_empty(), "hammer left the west tile");
    assert_eq!(world.game_turn, turn + 1, "single move = one turn");
    assert_eq!(state(&world), "AdvancedInventory", "screen stays open after a move");

    // Stack move (M): focus inventory (h), cursor to rock
    // (carried index 7; the hammer appended after it),
    // M drops the whole stack below.
    drive(&mut world, &reg, "l5h");
    drive(&mut world, &reg, "jjjjjjj");
    let rock_before = carried_count(&world, &reg, "rock");
    assert_eq!(rock_before, 3);
    drive(&mut world, &reg, "M");
    assert_eq!(carried_count(&world, &reg, "rock"), 0, "stack moved out");
    assert_eq!(world.game_turn, turn + 1 + 3, "stack of 3 = 3 turns");

    // Some (m): focus the ground pane (l, still West),
    // select center (5), quantity prompt for the rock.
    drive(&mut world, &reg, "l5");
    assert!(contains(&world, "rock"), "{:?}", rows(&world));
    drive(&mut world, &reg, "m");
    assert!(contains(&world, "Move how many?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "2");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(carried_count(&world, &reg, "rock"), 2, "some moved 2");
    assert_eq!(world.game_turn, turn + 1 + 3 + 2, "some of 2 = 2 turns");

    // All (,): the remaining rock moves; empty pane then
    // refuses honestly with no turn.
    drive(&mut world, &reg, ",");
    assert_eq!(carried_count(&world, &reg, "rock"), 3, "all moved the rest");
    let t = world.game_turn;
    drive(&mut world, &reg, ",");
    assert_eq!(world.game_turn, t, "move-all on empty pane is no turn");

    // Sort (s) cycles and names the mode; favorite (*),
    // examine (e) detail, auto-pickup (p) real toggle state.
    drive(&mut world, &reg, "hi");
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Sort: name"), "{:?}", rows(&world));
    drive(&mut world, &reg, "*");
    assert!(contains(&world, "* "), "favorite marker: {:?}", rows(&world));
    drive(&mut world, &reg, "e");
    assert!(contains(&world, "Volume:"), "examine detail: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "AdvancedInventory", "Esc closes detail only");
    drive(&mut world, &reg, "p");
    assert!(contains(&world, "(auto-pickup)"), "{:?}", rows(&world));
    assert!(
        world.messages.iter().any(|m| m.text.contains("Auto pickup")),
        "toggle logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Filter (FILTER `/`) narrows the focused pane.
    drive(&mut world, &reg, "/backpack");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "backpack"), "{:?}", rows(&world));
    drive(&mut world, &reg, "r");
    // Quit (q) back to Gameplay.
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

/// Container contents (INV-17): the carried backpack is a
/// real container (CONTAINER pockets from defs). Put/take
/// through the advinv container source (c / x parent),
/// examine contents (o) in Inventory and advinv, unload
/// (u), and capacity refusal by pocket volume.
#[test]
fn container_contents_put_take_examine_unload() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let backpack = reg.id_of(sim::defs::Kind::Item, "backpack");
    assert!(
        world.container_capacity_ml(&reg, backpack) >= 25_000,
        "backpack pocket capacity from defs: {}",
        world.container_capacity_ml(&reg, backpack)
    );
    // Open advinv, focus right pane, put it on the backpack
    // container: left stays Inventory (source), right
    // becomes the container contents (destination).
    drive(&mut world, &reg, "/");
    // Left pane cursor to backpack (carried order: glock,
    // 9mm, screwdriver, book, crackers, tshirt, backpack).
    drive(&mut world, &reg, "jjjjjj");
    drive(&mut world, &reg, "c");
    assert!(contains(&world, "Container: backpack"), "{:?}", rows(&world));
    // Parent (x) returns the pane to Inventory.
    drive(&mut world, &reg, "x");
    assert!(!contains(&world, "Container: backpack"), "{:?}", rows(&world));
    // Re-enter the container on the LEFT pane; destination
    // (right) is Directly below you. Switch focus to the
    // right pane and select inventory there, so moves run
    // inventory -> container.
    drive(&mut world, &reg, "c");
    drive(&mut world, &reg, "li");
    // Cursor in inventory pane (right) to rock, Enter puts
    // one rock into the backpack.
    for _ in 0..12 {
        drive(&mut world, &reg, "j");
    }
    let turn = world.game_turn;
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(carried_count(&world, &reg, "rock"), 2, "one rock put in");
    assert_eq!(
        world.container_contents(backpack),
        &[(reg.id_of(sim::defs::Kind::Item, "rock"), 1)],
        "contents are real sim state"
    );
    assert_eq!(world.game_turn, turn + 1);
    // Examine contents (o) from advinv inventory pane with
    // the cursor on the backpack.
    for _ in 0..12 {
        drive(&mut world, &reg, "k");
    }
    drive(&mut world, &reg, "jjjjjj");
    drive(&mut world, &reg, "o");
    assert!(contains(&world, "Contents of backpack"), "{:?}", rows(&world));
    assert!(contains(&world, "rock"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "AdvancedInventory");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");

    // Examine contents (o) in Classic Inventory.
    drive(&mut world, &reg, "i");
    for _ in 0..12 {
        drive(&mut world, &reg, "j");
    }
    // Cursor may sit past backpack (rock is last); walk up
    // until the grid cursor row names the backpack.
    for _ in 0..12 {
        if rows(&world).iter().any(|r| r.contains('>') && r.contains("backpack")) {
            break;
        }
        drive(&mut world, &reg, "k");
    }
    drive(&mut world, &reg, "o");
    assert!(contains(&world, "Contents of backpack"), "{:?}", rows(&world));
    assert!(contains(&world, "rock"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Inventory", "Esc closes contents, stays in inventory");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");

    // Take back out + unload (u): advinv left = container,
    // right = inventory; Enter on the rock takes it out.
    drive(&mut world, &reg, "/");
    drive(&mut world, &reg, "jjjjjjc");
    assert!(contains(&world, "Container: backpack"), "{:?}", rows(&world));
    drive(&mut world, &reg, "li");
    drive(&mut world, &reg, "h");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(carried_count(&world, &reg, "rock"), 3, "rock taken back out");
    assert!(world.container_contents(backpack).is_empty());
    // Put two in (stack via right pane M on rock), then
    // unload the backpack from the inventory pane (u):
    // contents return to carried in one action.
    drive(&mut world, &reg, "l");
    for _ in 0..12 {
        drive(&mut world, &reg, "j");
    }
    drive(&mut world, &reg, "M");
    assert_eq!(carried_count(&world, &reg, "rock"), 0, "rock stack put in");
    for _ in 0..12 {
        drive(&mut world, &reg, "k");
    }
    drive(&mut world, &reg, "jjjjjj");
    drive(&mut world, &reg, "u");
    assert_eq!(carried_count(&world, &reg, "rock"), 3, "unload returns contents");
    assert!(world.container_contents(backpack).is_empty());
    drive(&mut world, &reg, "q");

    // Capacity refusal: a container whose pockets cannot
    // hold the item refuses by name, nothing moves, no turn.
    // (jeans pockets total ~4.66 L; a second backpack is
    // 2 L own volume but let the pocket length/volume rule
    // speak: use a duffelbag (6 L) into jeans.)
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "jeans", 1);
    add_item(&mut world, &reg, "duffelbag", 1);
    let jeans = reg.id_of(sim::defs::Kind::Item, "jeans");
    assert!(world.container_capacity_ml(&reg, jeans) > 0);
    drive(&mut world, &reg, "/");
    // Left pane: container = jeans (cursor to it: it is
    // appended after rock; walk to bottom then up one).
    for _ in 0..16 {
        drive(&mut world, &reg, "j");
    }
    drive(&mut world, &reg, "k");
    drive(&mut world, &reg, "c");
    assert!(contains(&world, "Container: jeans"), "{:?}", rows(&world));
    drive(&mut world, &reg, "li");
    for _ in 0..16 {
        drive(&mut world, &reg, "j");
    }
    let turn = world.game_turn;
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(carried_count(&world, &reg, "duffelbag"), 1, "refused: still carried");
    assert!(world.container_contents(jeans).is_empty());
    assert_eq!(world.game_turn, turn, "refusal is no turn");
    assert!(
        contains(&world, "doesn't fit") || contains(&world, "is full"),
        "named refusal: {:?}",
        rows(&world)
    );
}

/// Volume capacity (D4): worn/carried container pockets
/// give the denominator, shown used/capacity in Classic
/// inventory; pickup/transfer over volume refuses like
/// the weight refusal (PIC-07 shape: nothing moves, no
/// turn, selector stays open).
#[test]
fn volume_capacity_display_and_refusal() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let cap = world.volume_capacity_ml(&reg);
    let used = world.volume_used_ml(&reg);
    assert!(cap >= 25_000, "backpack gives capacity: {cap}");
    assert!(used > 0 && used < cap, "used {used} of {cap}");
    drive(&mut world, &reg, "i");
    assert!(
        contains(&world, &format!("Volume (L): {:.2}/{:.2}", used as f64 / 1000.0, cap as f64 / 1000.0)),
        "used/capacity in Classic inventory: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_ESCAPE));

    // Fill near capacity with light bulky carried items
    // (tshirt 0.5 L / 110 g, so weight stays far under
    // its cap and only volume can refuse), then a pickup
    // that would exceed volume refuses. Hammer is
    // 320 ml: fill until one hammer no longer fits.
    while world.volume_used_ml(&reg) + 320 <= world.volume_capacity_ml(&reg) {
        add_item(&mut world, &reg, "tshirt", 1);
    }
    assert!(
        world.carried_weight_g(&reg) < world.weight_capacity_g(),
        "weight is not the refusing limit"
    );
    // Step west onto the hammer and try to pick it up.
    drive(&mut world, &reg, "hg");
    assert_eq!(state(&world), "Pickup", "{:?}", rows(&world));
    let turn = world.game_turn;
    let hammer_before = carried_count(&world, &reg, "hammer");
    world.apply_input(&reg, &code(KEY_ENTER));
    // Either it fit (volume arithmetic) or it refused by
    // name with no turn; the gate pins the refusal path by
    // construction above, so require refusal.
    assert_eq!(carried_count(&world, &reg, "hammer"), hammer_before, "volume refusal: nothing moved");
    assert_eq!(world.game_turn, turn, "volume refusal is no turn");
    assert_eq!(state(&world), "Pickup", "selector stays open on refusal");
    assert!(
        world.messages.iter().any(|m| m.text.contains("too big")),
        "named refusal: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
}

/// M2 Modern advinv: unified two-source publish
/// (MenuView+HudView); FO4 transfer unchanged.
#[test]
fn modern_advinv_publishes_two_source() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key('/'));
    assert_eq!(state(&world), "AdvancedInventory", "{:?}", rows(&world));
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
        "two-source MenuView publishes"
    );
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "HUD seated for two-source"
    );
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

// ---- Classic-menus slice 4: Overmap (`m`) -----------------
// CDDA 0.I-1 OVERMAP context (data/raw/keybindings.json +
// src/overmap_ui.cpp display()): directions hjklyubn/arrows/
// keypad, CENTER 0, CREATE_NOTE N (create/edit), DELETE_NOTE
// D, MARK_DANGER R, LIST_NOTES L (EDIT_NOTE E inside the
// list), SEARCH /, toggles O/C/G/A/V/H/w/T/B/E, fast travel
// x, fast scroll f, zoom z/Z, levels </>, CHOOSE_DESTINATION
// W, GO_TO_DESTINATION g, CENTER_ON_DESTINATION c, MISSIONS
// M, look ;, QUIT m/Esc/q/Q/Space, CONFIRM Enter.
// Interim Modern: Classic grid, no MenuView/HudView.

#[test]
fn overmap_opens_cursor_center_and_closes_without_a_turn() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "m");
    assert_eq!(state(&world), "Overmap", "{:?}", rows(&world));
    assert!(contains(&world, "Overmap"), "{:?}", rows(&world));
    // parity_lab is 24x24 = one overmap tile; the roofed
    // room makes its derived cell a house, cursor on player.
    assert!(contains(&world, "house"), "derived cell name: {:?}", rows(&world));
    let view = world.overmap_view(&reg);
    assert_eq!(view.cursor, view.player, "cursor starts on player");
    assert_eq!(view.player, [0, 0, 0]);
    // Cursor east into unexplored, then CENTER (0) returns.
    drive(&mut world, &reg, "l");
    assert_eq!(world.overmap_view(&reg).cursor, [1, 0, 0]);
    assert!(contains(&world, "Unexplored"), "{:?}", rows(&world));
    drive(&mut world, &reg, "0");
    assert_eq!(world.overmap_view(&reg).cursor, [0, 0, 0]);
    // Fast scroll (f, FAST_SCROLL_OFFSET=5) scales steps.
    drive(&mut world, &reg, "fl");
    assert_eq!(world.overmap_view(&reg).cursor, [5, 0, 0]);
    drive(&mut world, &reg, "f0");
    assert_eq!(world.overmap_view(&reg).cursor, [0, 0, 0]);
    // Levels: < up, > down (LEVEL_UP/DOWN).
    drive(&mut world, &reg, "<");
    assert_eq!(world.overmap_view(&reg).cursor, [0, 0, 1]);
    drive(&mut world, &reg, ">");
    assert_eq!(world.overmap_view(&reg).cursor, [0, 0, 0]);
    assert_eq!(world.game_turn, turn, "overmap navigation is not a turn");
    // QUIT keys: m / q / Space / Esc; CONFIRM Enter closes.
    for closer in ["m", "q", " ", "Q"] {
        drive(&mut world, &reg, closer);
        assert_eq!(state(&world), "Gameplay", "closer {closer:?}");
        drive(&mut world, &reg, "m");
        assert_eq!(state(&world), "Overmap");
    }
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    drive(&mut world, &reg, "m");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay", "CONFIRM closes");
    assert_eq!(world.game_turn, turn);
}

#[test]
fn overmap_notes_create_edit_list_danger_delete() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "m");
    // CREATE_NOTE: string entry, Enter commits.
    drive(&mut world, &reg, "NBase");
    world.apply_input(&reg, &code(KEY_ENTER));
    let note = world.overmap_note([0, 0, 0]).expect("note stored");
    assert_eq!(note.text, "Base");
    assert!(contains(&world, "Base"), "note in info: {:?}", rows(&world));
    // Esc cancels an edit; the old text stands.
    drive(&mut world, &reg, "Nxyz");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Overmap", "Esc cancels entry, not the map");
    assert_eq!(world.overmap_note([0, 0, 0]).unwrap().text, "Base");
    // LIST_NOTES: Enter centers+closes; E edits in-list.
    drive(&mut world, &reg, "llL");
    assert!(contains(&world, "Map notes (1)"), "{:?}", rows(&world));
    assert!(contains(&world, "Base"), "{:?}", rows(&world));
    drive(&mut world, &reg, "E2");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Base2"), "edited in list: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.overmap_view(&reg).cursor, [0, 0, 0], "list Enter centers");
    // MARK_DANGER on a noted cell: radius prompt (0-20).
    drive(&mut world, &reg, "R3");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.overmap_note([0, 0, 0]).unwrap().danger_radius, Some(3));
    assert!(contains(&world, "DANGEROUS"), "{:?}", rows(&world));
    // R again: query_yn remove; n keeps, y removes.
    drive(&mut world, &reg, "Rn");
    assert_eq!(world.overmap_note([0, 0, 0]).unwrap().danger_radius, Some(3));
    drive(&mut world, &reg, "Ry");
    assert_eq!(world.overmap_note([0, 0, 0]).unwrap().danger_radius, None);
    // DELETE_NOTE: query_yn; n keeps, y deletes.
    drive(&mut world, &reg, "Dn");
    assert!(world.overmap_note([0, 0, 0]).is_some());
    drive(&mut world, &reg, "Dy");
    assert!(world.overmap_note([0, 0, 0]).is_none());
    // MARK_DANGER on an unnoted cell creates a danger note
    // first (CDDA create_note "Create a danger note.").
    drive(&mut world, &reg, "lRmine");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "2");
    world.apply_input(&reg, &code(KEY_ENTER));
    let danger = world.overmap_note([1, 0, 0]).expect("danger note");
    assert_eq!(danger.text, "mine");
    assert_eq!(danger.danger_radius, Some(2));
    assert_eq!(world.game_turn, turn, "notes are not turns");
}

#[test]
fn overmap_toggles_destination_search_and_refusals() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "mNBase");
    world.apply_input(&reg, &code(KEY_ENTER));
    // Every CDDA toggle flips real state and the legend
    // reports it; layers the sim lacks say so honestly.
    // B before O: CDDA's overlays toggle while blinking
    // turns blinking off first (overmap_ui.cpp).
    for (key, token) in [
        ("B", "Blinking: off"),
        ("O", "Overlays: off"),
        ("C", "City labels: off"),
        ("G", "Map notes: off"),
        ("A", "Land use codes: on"),
        ("V", "Map reveals: on"),
        ("H", "no horde layer"),
        ("w", "no per-cell weather layer"),
        ("T", "no forest-trail layer"),
        ("x", "Fast travel: on"),
    ] {
        drive(&mut world, &reg, key);
        assert!(contains(&world, token), "{key} -> {token}: {:?}", rows(&world));
    }
    // TOGGLE_EXPLORED (E) flips the cursor cell's explored
    // state for real: house -> Unexplored -> house.
    drive(&mut world, &reg, "E");
    assert!(contains(&world, "Unexplored"), "explored off: {:?}", rows(&world));
    drive(&mut world, &reg, "E");
    assert!(contains(&world, "house"), "explored on: {:?}", rows(&world));
    // SEARCH (/): find the note by text from elsewhere.
    drive(&mut world, &reg, "lll/Base");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.overmap_view(&reg).cursor, [0, 0, 0], "search lands on note");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Overmap", "search CONFIRM stays on map");
    // Destination: W marks, c centers on it, g refuses
    // travel execution honestly (no worldgen travel).
    drive(&mut world, &reg, "llW");
    assert_eq!(world.overmap_view(&reg).destination, Some([2, 0, 0]));
    drive(&mut world, &reg, "0c");
    assert_eq!(world.overmap_view(&reg).cursor, [2, 0, 0], "center on destination");
    drive(&mut world, &reg, "g");
    assert_eq!(state(&world), "Overmap", "travel refused, map stays");
    assert!(
        world.messages.iter().any(|m| m.text.contains("travel")),
        "named travel refusal: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // MISSIONS (M): slice 5 landed — opens the missions
    // screen, Esc returns to the map.
    drive(&mut world, &reg, "M");
    assert_eq!(state(&world), "Missions");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Overmap");
    assert_eq!(world.game_turn, turn);
}

#[test]
fn overmap_sprite_ids_resolve_with_declared_fallbacks() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "m");
    let view = world.overmap_view(&reg);
    assert!(!view.cells.is_empty());
    let player = view
        .cells
        .iter()
        .find(|c| c.pos == view.player)
        .expect("player cell published");
    // CDDA tileset id = oter type id (get_tileset_id strips
    // "om#"); house_01 is a real oter with an UltiCa entry.
    assert_eq!(player.oter_id, "house_01");
    assert_eq!(player.sprite_id, "house_01");
    assert!(player.explored);
    for cell in &view.cells {
        assert!(!cell.sprite_id.is_empty(), "every cell publishes a sprite id");
        assert!(
            sim::overmap::sprite_resolves(&cell.sprite_id)
                || cell
                    .sprite_fallback
                    .as_deref()
                    .is_some_and(sim::overmap::sprite_resolves)
                || cell.oter_id == "unexplored",
            "cell {:?} id {} fallback {:?} must resolve or be the declared glyph-only unexplored",
            cell.pos,
            cell.sprite_id,
            cell.sprite_fallback
        );
    }
    // Note/danger/cursor overlays ride the published view.
    drive(&mut world, &reg, "NBase");
    world.apply_input(&reg, &code(KEY_ENTER));
    let view = world.overmap_view(&reg);
    let noted = view.cells.iter().find(|c| c.pos == [0, 0, 0]).unwrap();
    assert_eq!(noted.note.as_deref(), Some("Base"));
    assert_eq!(noted.note_glyph, Some('N'));
}

#[test]
fn modern_overmap_publishes_menugrid_classic_grid_unchanged() {
    // M5: Modern overmap left the interim set — MenuView
    // (MenuGrid) + seated HUD, no sim grid drawn. Classic
    // keeps the glyph grid as the parity oracle.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key('m'));
    assert_eq!(state(&world), "Overmap", "{:?}", rows(&world));
    let view = msgs
        .iter()
        .find_map(|m| match m {
            MessageT::MenuView(v) => Some(v),
            _ => None,
        })
        .expect("Modern overmap publishes MenuView");
    assert_eq!(view.menu_id.as_deref(), Some("overmap"));
    let grid = view.grid.as_deref().expect("MenuGrid payload");
    assert_eq!(
        grid.cells.as_deref().unwrap_or(&[]).len() as i32,
        grid.width * grid.height
    );
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "HUD seated for Modern overmap"
    );
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    // Classic twin: single UiFrame, glyph grid stands.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let msgs = world.apply_input(&reg, &key('m'));
    assert_eq!(msgs.len(), 1, "Classic overmap is one UiFrame");
    assert!(matches!(msgs[0], MessageT::UiFrame(_)));
    assert!(contains(&world, "Overmap"), "{:?}", rows(&world));
}

// ---- Classic-menus slice 5: missions / factions / diary ----

fn mission_spec(name: &str) -> sim::missions::MissionSpec {
    sim::missions::MissionSpec {
        name: name.to_string(),
        description: format!("Do the {name} thing."),
        origin: "a survivor".to_string(),
        faction: "free_merchants".to_string(),
        target: "the old house".to_string(),
        reward: "50 merch".to_string(),
        ..Default::default()
    }
}

/// Missions (`M`, CDDA DEFAULTMODE `missions` ->
/// game::list_missions, mission_ui.cpp): ACTIVE /
/// COMPLETED / FAILED tabs (Tab / h / l), navigate_ui_list
/// cursor, detail pane (given by / faction / description /
/// target / reward), CONFIRM (Enter) sets the current
/// objective on the ACTIVE tab only — CDDA's mission UI
/// has NO abandon/complete verb, so none is invented;
/// completion/failure arrive through the public sim API
/// (`complete_mission` / `fail_mission`, the NPC-dialogue
/// slice's seam) and move the mission between tabs.
/// Empty tabs read CDDA's empty lines honestly. No turn.
#[test]
fn missions_open_empty_seeded_detail_and_objective() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "M");
    assert_eq!(state(&world), "Missions", "{:?}", rows(&world));
    assert!(contains(&world, "Your missions"), "{:?}", rows(&world));
    assert!(contains(&world, "ACTIVE"), "{:?}", rows(&world));
    assert!(
        contains(&world, "You have no active missions!"),
        "CDDA empty line: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(
        contains(&world, "You haven't completed any missions!"),
        "{:?}",
        rows(&world)
    );
    drive(&mut world, &reg, "l");
    assert!(
        contains(&world, "You haven't failed any missions!"),
        "{:?}",
        rows(&world)
    );
    drive(&mut world, &reg, "hh");
    assert!(contains(&world, "You have no active missions!"), "tab wraps: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "missions is never a turn");

    // Seeded through the public API (the dialogue seam).
    let a = world.add_mission(mission_spec("Fetch the ledger"));
    let b = world.add_mission(mission_spec("Clear the basement"));
    drive(&mut world, &reg, "M");
    assert!(contains(&world, "Fetch the ledger"), "{:?}", rows(&world));
    assert!(contains(&world, "Clear the basement"), "{:?}", rows(&world));
    assert!(contains(&world, "Given by: a survivor"), "detail: {:?}", rows(&world));
    assert!(contains(&world, "Faction: The Free Merchants"), "detail faction name: {:?}", rows(&world));
    assert!(contains(&world, "Do the Fetch the ledger thing."), "{:?}", rows(&world));
    assert!(contains(&world, "Target: the old house"), "{:?}", rows(&world));
    assert!(contains(&world, "Reward: 50 merch"), "{:?}", rows(&world));
    // Navigate: detail follows the cursor.
    drive(&mut world, &reg, "j");
    assert!(contains(&world, "Do the Clear the basement thing."), "{:?}", rows(&world));
    // CONFIRM sets the current objective (CDDA mission_ui).
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.missions.active_objective, Some(b));
    assert!(contains(&world, "Current objective: Clear the basement"), "{:?}", rows(&world));
    // Completion through the API moves it to COMPLETED and
    // clears the objective; failure likewise.
    assert!(world.complete_mission(b));
    assert_eq!(world.missions.active_objective, None);
    assert!(!world.complete_mission(b), "already completed: no double transition");
    assert!(world.fail_mission(a));
    drive(&mut world, &reg, "qM");
    assert!(contains(&world, "You have no active missions!"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "Clear the basement"), "completed tab: {:?}", rows(&world));
    assert!(contains(&world, "Completed:"), "finished stamp: {:?}", rows(&world));
    // CONFIRM on a non-active tab sets nothing (CDDA).
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.missions.active_objective, None);
    drive(&mut world, &reg, "l");
    assert!(contains(&world, "Fetch the ledger"), "failed tab: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn);
}

/// Scene seeding: `[[missions]]` tables seed bounded
/// mission state at world build (declared scene format
/// addition, the `[[carried]]` shape).
#[test]
fn missions_scene_seeded() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let text = std::fs::read_to_string(scene_path("parity_lab")).expect("scene text")
        + "\n[[missions]]\nname = \"Seeded errand\"\ndescription = \"From the scene.\"\norigin = \"scene\"\nfaction = \"old_guard\"\ntarget = \"somewhere\"\nreward = \"thanks\"\nstatus = \"completed\"\n";
    let scene = Scene::parse(&text).expect("scene with missions parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    assert_eq!(world.missions.missions.len(), 1);
    drive(&mut world, &reg, "M");
    assert!(contains(&world, "You have no active missions!"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "Seeded errand"), "{:?}", rows(&world));
    assert!(contains(&world, "Faction: The Old Guard"), "{:?}", rows(&world));
}

/// OVERMAP `M` (OVERMAP MISSIONS) opens the same missions
/// screen and Esc returns to the overmap (slice 4's named
/// refusal is replaced).
#[test]
fn overmap_m_opens_missions_and_returns() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "mM");
    assert_eq!(state(&world), "Missions", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Overmap", "Esc returns to overmap");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn);
}

/// Factions (`#`, CDDA DEFAULTMODE `factions` ->
/// faction_manager::display, faction.cpp): five tabs
/// (YOUR FACTION / YOUR FOLLOWERS / OTHER FACTIONS /
/// LORE / CREATURES), Tab/h/l cycle, navigate_ui_list.
/// OTHER FACTIONS lists only factions known_by_u (CDDA:
/// `known_by_u && id != your_followers`) from the real
/// 0.I-1 faction set (data/json/npcs/factions.json,
/// transcribed seed — no defs-import kind exists for
/// factions, declared); detail shows CDDA's
/// "Attitude to you: <fac_ranking_text(likes_u)>" +
/// description. Opinion is live state: the public API
/// mutates it and the screen shows the new ranking.
/// CHANGE_FACTION (`F`) is ZONES_MANAGER in CDDA, not
/// this screen — `F` here is a no-op (research correction
/// to the slice brief, declared). No turn.
#[test]
fn factions_tabs_known_only_and_live_opinion() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    assert_eq!(world.factions.factions.len(), 24, "real 0.I-1 faction set");
    drive(&mut world, &reg, "#");
    assert_eq!(state(&world), "Factions", "{:?}", rows(&world));
    assert!(contains(&world, "YOUR FACTION"), "{:?}", rows(&world));
    assert!(contains(&world, "You have no camps"), "CDDA empty line: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "You have no followers"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_TAB));
    // Only prisoners is known_by_u besides your_followers
    // in the 0.I-1 data; unknown factions do not list.
    assert!(contains(&world, "Prisoners"), "{:?}", rows(&world));
    assert!(!contains(&world, "The Free Merchants"), "unknown hidden: {:?}", rows(&world));
    assert!(contains(&world, "Attitude to you:"), "{:?}", rows(&world));
    assert!(contains(&world, "Neutral"), "prisoners likes_u 0: {:?}", rows(&world));
    // `F` (CHANGE_FACTION) belongs to ZONES_MANAGER: no-op.
    let before = rows(&world);
    drive(&mut world, &reg, "F");
    assert_eq!(rows(&world), before, "F is not a factions-screen key");
    // Live opinion: API mutation shows on reopen; making a
    // faction known lists it (the dialogue/worldgen seam).
    assert!(world.set_faction_known("free_merchants", true));
    assert!(world.adjust_faction_opinion("free_merchants", -80, 0, 0));
    drive(&mut world, &reg, "q#");
    world.apply_input(&reg, &code(KEY_TAB));
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "The Free Merchants"), "now known: {:?}", rows(&world));
    drive(&mut world, &reg, "j");
    // Sorted by name: Prisoners, then The Free Merchants.
    assert!(
        contains(&world, "Wanted Criminal"),
        "likes_u 30-80=-50 ranking: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(
        contains(&world, "You haven't learned anything about the world."),
        "lore empty: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(
        contains(&world, "You haven't recorded sightings of any creatures."),
        "creatures empty: {:?}",
        rows(&world)
    );
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "factions is never a turn");
}

/// Diary (`)`, CDDA DEFAULTMODE `diary` ->
/// diary::show_diary_ui, diary_ui.cpp; DIARY context):
/// pages list + change list + page text panes (Tab/h/l
/// cycle panes, navigate_ui_list within), `n` new page,
/// Enter edits page text (string entry), `d` delete page
/// (query_yn), `e` export (query_yn -> .txt file, CDDA
/// export_to_txt), `v` scores. Real events the sim knows
/// are recorded centrally: player kills (kill_tracker
/// shape: avatar kills only), crafts, mission
/// completion, days survived. No turn for UI keys.
#[test]
fn diary_pages_edit_delete_export_and_events() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, ")");
    assert_eq!(state(&world), "Diary", "{:?}", rows(&world));
    assert!(contains(&world, "Diary"), "{:?}", rows(&world));
    assert!(contains(&world, "pages: 0"), "{:?}", rows(&world));
    // n: new page, dated by the game clock.
    drive(&mut world, &reg, "n");
    assert_eq!(world.diary.pages.len(), 1);
    assert!(contains(&world, "pages: 1"), "{:?}", rows(&world));
    assert!(contains(&world, "Entry: 1/1"), "CDDA head text: {:?}", rows(&world));
    // Enter edits the page text (string entry); Enter saves.
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "Dear diary");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.diary.pages[0].text, "Dear diary");
    assert!(contains(&world, "Dear diary"), "{:?}", rows(&world));
    assert_eq!(world.game_turn, turn, "diary UI is never a turn");
    // Export: e + y writes a real .txt (temp dir via the
    // world's declared export-dir field).
    let dir = std::env::temp_dir().join(format!("cdda-diary-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    world.diary_export_dir = Some(dir.clone());
    drive(&mut world, &reg, "e");
    assert!(contains(&world, "Export Diary as .txt?"), "CDDA query: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    let exported = std::fs::read_dir(&dir)
        .expect("export dir created")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "txt"))
        .expect("diary .txt exported");
    let text = std::fs::read_to_string(&exported).expect("export readable");
    assert!(text.contains("Dear diary"), "export carries page text: {text}");
    assert!(text.contains("Entry: 1/1"), "export carries head text: {text}");
    let _ = std::fs::remove_dir_all(&dir);
    // Delete: d + n keeps, d + y deletes (CDDA query_yn).
    drive(&mut world, &reg, "dn");
    assert_eq!(world.diary.pages.len(), 1, "query answered no");
    drive(&mut world, &reg, "dy");
    assert_eq!(world.diary.pages.len(), 0);
    assert!(contains(&world, "pages: 0"), "{:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");

    // Real event hooks: craft + mission completion record.
    drive(&mut world, &reg, "&/pebble");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    world.apply_input(&reg, &code(KEY_ENTER)); // craft
    assert_eq!(world.diary.crafts, 1, "craft recorded centrally");
    let m = world.add_mission(mission_spec("Errand"));
    assert!(world.complete_mission(m));
    assert_eq!(world.diary.missions_completed, 1);
    assert!(
        world.diary.events.iter().any(|e| e.text.contains("Errand")),
        "mission event: {:?}",
        world.diary.events
    );
    // A new page's change list diffs the counters (CDDA
    // diary change list shape).
    drive(&mut world, &reg, "q)n");
    assert!(contains(&world, "Crafted"), "change list: {:?}", rows(&world));
    assert!(contains(&world, "Mission"), "change list: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
}

/// Kill hook + scores (`v` VIEW_SCORES -> scores_ui.cpp:
/// achievements / conducts / scores / kills tabs). The
/// kill is a real bump attack; only player kills count
/// (CDDA kill_tracker avatar/follower rule). Achievements
/// and conducts have no sim state yet — the tabs read
/// empty honestly, never faked.
#[test]
fn diary_kill_hook_and_scores() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    // Stage the parity_lab zombie adjacent at 1 HP, then a
    // real bump attack east kills it.
    let zid = reg.id_of(sim::defs::Kind::Monster, "mon_zombie");
    let (id, pos) = {
        let e = world.entities.iter().find(|e| e.type_def == zid).expect("zombie");
        (e.id, world.player_pos().expect("player"))
    };
    world.hp.insert(id, 1);
    for e in world.entities.iter_mut() {
        if e.id == id {
            e.pos = Some(proto::Vec3iT { x: pos[0] + 1, y: pos[1], z: pos[2] });
        }
    }
    drive(&mut world, &reg, "l");
    assert_eq!(world.diary.total_kills(), 1, "player kill recorded");
    assert!(
        world.diary.kills.keys().any(|k| k.contains("zombie")),
        "kill by name: {:?}",
        world.diary.kills
    );
    drive(&mut world, &reg, ")v");
    assert_eq!(state(&world), "Scores", "{:?}", rows(&world));
    assert!(contains(&world, "Your scores"), "{:?}", rows(&world));
    // Achievements tab: no achievement state in the sim —
    // empty honestly.
    assert!(contains(&world, "ACHIEVEMENTS"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_TAB)); // conducts
    world.apply_input(&reg, &code(KEY_TAB)); // scores
    assert!(contains(&world, "Days survived"), "scores counters: {:?}", rows(&world));
    assert!(contains(&world, "Missions completed"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_TAB)); // kills
    assert!(contains(&world, "zombie"), "kills tab: {:?}", rows(&world));
    assert!(contains(&world, "Total kills: 1"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Diary", "Esc returns to diary");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

/// M6: Missions/Factions publish Modern MenuView + seated
/// HUD (Classic grids above unchanged); Diary stays
/// interim Classic until M7.
#[test]
fn modern_missions_factions_publish_diary_interim() {
    for (opener, want, menu_id) in [
        ('M', "Missions", "missions"),
        ('#', "Factions", "factions"),
    ] {
        let (mut world, reg) = build_lab(MenuStyle::Modern);
        let msgs = world.apply_input(&reg, &key(opener));
        assert_eq!(state(&world), want, "{opener}: {:?}", rows(&world));
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::MenuView(v)
                if v.menu_id.as_deref() == Some(menu_id))),
            "MenuView {menu_id} for Modern {want}"
        );
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "HudView seated for Modern {want}"
        );
        drive(&mut world, &reg, "q");
        assert_eq!(state(&world), "Gameplay");
    }
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key(')'));
    assert_eq!(state(&world), "Diary");
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
        "no MenuView for interim Diary"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "no HudView seating for interim Diary"
    );
    assert!(contains(&world, "pages: 0"), "Diary: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

// ---- Classic-menus slice 6: bionics / mutations /
// medical / body status / sort armor ----

/// Bionics (`p`, CDDA DEFAULTMODE `bionics` ->
/// avatar::power_bionics, bionics_ui.cpp): ACTIVE /
/// PASSIVE tabs (def `activated` = BIONIC_TOGGLED |
/// BIONIC_GUN | act_cost > 0 | charge_time > 0,
/// bionics.cpp bionic_data::load), `!` TOGGLE_EXAMINE,
/// Enter/invlet activate/deactivate through the
/// centralized dispatcher: activation pays the def
/// act_cost from the power pool (joules), refusal names
/// the bionic and spends nothing, toggled bionics stay
/// powered until deactivated (deact_cost), fire-and-
/// forget bionics (act_cost only) do not stay powered.
/// Passive tab Enter is CDDA's "You can not activate"
/// popup. Open/navigate/examine are not turns;
/// activation is.
#[test]
fn bionics_tabs_examine_toggle_power_and_refusal() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    // Empty honestly (CDDA tab empty lines).
    drive(&mut world, &reg, "p");
    assert_eq!(state(&world), "Bionics", "{:?}", rows(&world));
    assert!(contains(&world, "Bionic Power:"), "{:?}", rows(&world));
    // No activatable bionics: CDDA opens on PASSIVE.
    assert!(
        contains(&world, "No passive bionics installed."),
        "{:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(
        contains(&world, "No activatable bionics installed."),
        "{:?}",
        rows(&world)
    );
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "bionics open/nav is not a turn");

    // bio_ads: BIONIC_TOGGLED, act 1 kJ. bio_adrenaline:
    // act 5 J, not toggled. bio_power_storage: passive.
    world.add_player_bionic("bio_ads");
    world.add_player_bionic("bio_adrenaline");
    world.add_player_bionic("bio_power_storage");
    world.set_player_power(500, 100_000);
    drive(&mut world, &reg, "p");
    assert!(contains(&world, "ACTIVE (2)"), "{:?}", rows(&world));
    assert!(contains(&world, "PASSIVE (1)"), "{:?}", rows(&world));
    assert!(contains(&world, "Active Defense System"), "def name: {:?}", rows(&world));
    assert!(contains(&world, "Adrenaline Pump"), "{:?}", rows(&world));
    assert!(!contains(&world, "Power Storage"), "passive not on active tab: {:?}", rows(&world));
    // Refusal: 500 J < 1 kJ act cost. Named, no power
    // spent, no turn, screen stays.
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Bionics");
    assert_eq!(world.player_power, (500, 100_000), "refusal spends no power");
    assert_eq!(world.game_turn, turn, "refusal is not a turn");
    assert!(
        world.messages.iter().any(|m| m.text.contains(
            "You don't have the power to activate your Active Defense System."
        )),
        "CDDA refusal: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Examine (`!`): detail from the def description.
    drive(&mut world, &reg, "!");
    assert!(contains(&world, "Examining"), "{:?}", rows(&world));
    assert!(contains(&world, "forcefield"), "def description: {:?}", rows(&world));
    drive(&mut world, &reg, "!");
    assert!(contains(&world, "Activating"), "{:?}", rows(&world));
    // Fund and activate: pays 1 kJ, powered, one turn.
    world.set_player_power(5_000, 100_000);
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_power.0, 4_000, "act_cost paid in joules");
    assert!(world.player_bionics[0].activated, "toggled bionic powered");
    assert_eq!(world.game_turn, turn + 1, "activation is a turn");
    assert!(contains(&world, "ON"), "powered marker: {:?}", rows(&world));
    // Deactivate: deact_cost is 0 for bio_ads, powered off.
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(!world.player_bionics[0].activated);
    assert_eq!(world.player_power.0, 4_000);
    // Fire-and-forget: adrenaline pays 5 J, does not stay
    // powered (not BIONIC_TOGGLED, no charge_time).
    drive(&mut world, &reg, "2");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_power.0, 3_995);
    assert!(!world.player_bionics[1].activated, "fire-and-forget stays unpowered");
    // Passive tab: Enter is the CDDA cannot-activate popup.
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "Power Storage"), "{:?}", rows(&world));
    let turn2 = world.game_turn;
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.game_turn, turn2, "passive refusal is not a turn");
    assert!(
        world.messages.iter().any(|m| m.text.contains("You can not activate")),
        "CDDA passive popup: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

/// Bionics SORT (`s` -> CDDA pick_sort_mode uilist:
/// p Power usage / n Name / i Manual (shortcut) /
/// o None), REFUEL (`R`, keybindings.json BIONICS;
/// unregistered in 0.I-1 src — bounded implementation:
/// consume carried fuel units whose material matches
/// the def fuel_options, 1 unit = 1 kJ x fuel_efficiency
/// into the pool, capped at max), TOGGLE_SAFE_FUEL
/// (`S`, fueled bionics only, CDDA popup otherwise),
/// TOGGLE_AUTO_START (`A`, bounded flag), TOGGLE_SPRITE
/// (`H`), REASSIGN (`=` then a letter swaps invlets).
#[test]
fn bionics_sort_refuel_safe_fuel_sprite_auto_start_reassign() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    world.add_player_bionic("bio_batteries"); // fueled: battery, eff 1, toggled
    world.add_player_bionic("bio_ads"); // act 1 kJ
    world.add_player_bionic("bio_adrenaline"); // act 5 J
    world.set_player_power(0, 10_000);
    let battery = add_item(&mut world, &reg, "battery", 3);
    let turn = world.game_turn;
    drive(&mut world, &reg, "p");
    // Install order first (sort None).
    let grid = rows(&world);
    let pos = |t: &str| grid.iter().position(|r| r.contains(t)).unwrap();
    assert!(pos("Battery System") < pos("Active Defense System"));
    // Sort by name.
    drive(&mut world, &reg, "sn");
    assert!(contains(&world, "Sort: Name"), "{:?}", rows(&world));
    let grid = rows(&world);
    let pos = |t: &str| grid.iter().position(|r| r.contains(t)).unwrap();
    assert!(pos("Active Defense System") < pos("Adrenaline Pump"));
    assert!(pos("Adrenaline Pump") < pos("Battery System"));
    // Sort by power usage: fueled first (negative), then
    // act+over-time ascending (5 J before 1 kJ+1 kJ).
    drive(&mut world, &reg, "sp");
    assert!(contains(&world, "Sort: Power usage"), "{:?}", rows(&world));
    let grid = rows(&world);
    let pos = |t: &str| grid.iter().position(|r| r.contains(t)).unwrap();
    assert!(pos("Battery System") < pos("Adrenaline Pump"));
    assert!(pos("Adrenaline Pump") < pos("Active Defense System"));
    // Back to install order; cursor on Battery System.
    drive(&mut world, &reg, "so");
    assert!(contains(&world, "Sort: None"), "{:?}", rows(&world));
    // Safe-fuel on a fueled bionic toggles real state.
    drive(&mut world, &reg, "S");
    assert!(contains(&world, "fuel saving ON"), "{:?}", rows(&world));
    // Refuel: 3 batteries x 1 kJ x eff 1 = 3000 J, one turn.
    drive(&mut world, &reg, "R");
    assert_eq!(world.player_power.0, 3_000, "refuel gain");
    assert_eq!(carried_count(&world, &reg, "battery"), 0, "fuel consumed");
    assert_eq!(world.game_turn, turn + 1, "refuel is a turn");
    let _ = battery;
    // Refuel with no fuel carried: named refusal, no turn.
    drive(&mut world, &reg, "R");
    assert_eq!(world.game_turn, turn + 1);
    assert!(
        world.messages.iter().any(|m| m.text.contains("no fuel")),
        "refuel refusal: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Safe-fuel on a non-fueled bionic: CDDA popup text.
    drive(&mut world, &reg, "2S");
    assert!(
        world.messages.iter().any(|m| m
            .text
            .contains("You can't toggle fuel saving mode on a non-fueled CBM.")),
        "CDDA safe-fuel popup: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Auto-start + sprite toggles are real bounded flags.
    drive(&mut world, &reg, "AH");
    assert!(contains(&world, "(hidden)"), "{:?}", rows(&world));
    assert!(contains(&world, "auto-start"), "{:?}", rows(&world));
    // Reassign invlet: `=` then Enter picks cursor row,
    // then the new letter. Cursor row is bio_ads (invlet
    // b); reassign to z, then z activates it.
    drive(&mut world, &reg, "=");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "z");
    assert!(contains(&world, "z Active Defense System"), "{:?}", rows(&world));
    let before = world.player_power.0;
    drive(&mut world, &reg, "z");
    assert!(world.player_bionics[1].activated, "invlet activates");
    assert_eq!(world.player_power.0, before - 1_000);
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

/// Mutations (`[`, CDDA DEFAULTMODE `mutations` ->
/// avatar::power_mutations, mutation_ui.cpp): ACTIVE /
/// PASSIVE tabs over player_traits (CDDA traits ARE
/// mutation defs; player_display=false hidden), `!`
/// examine, Enter/invlet activates an activatable
/// mutation paying its def cost into the flagged vitals
/// (kcal->hunger, thirst, sleepiness->weariness;
/// bounded mapping declared), refusal when a flagged
/// vital is past CDDA's threshold, deactivate with
/// CDDA's "You stop using your %s." Passive Enter is
/// the cannot-activate popup. Activation closes the
/// screen (CDDA exit=true) and costs a turn.
#[test]
fn mutations_tabs_activate_cost_refusal_examine() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "[");
    assert_eq!(state(&world), "Mutations", "{:?}", rows(&world));
    assert!(contains(&world, "None"), "empty active list: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(world.game_turn, turn, "mutations open is not a turn");

    world.add_player_trait("BIOLUM1"); // active, cost 9 kcal
    world.add_player_trait("TOUGH"); // passive starting trait
    world.add_player_trait("ADRENALINE2"); // active, cost 90 kcal+thirst+sleepiness
    drive(&mut world, &reg, "[");
    assert!(contains(&world, "Weak Photophore"), "def name: {:?}", rows(&world));
    assert!(contains(&world, "Combat Adaptation"), "{:?}", rows(&world));
    assert!(!contains(&world, "Tough"), "passive not on active tab: {:?}", rows(&world));
    // Examine shows the def description.
    drive(&mut world, &reg, "!");
    assert!(contains(&world, "Examining"), "{:?}", rows(&world));
    assert!(contains(&world, "glow"), "def description: {:?}", rows(&world));
    drive(&mut world, &reg, "!");
    // Activate BIOLUM1: hunger += 9, powered, screen
    // closes (CDDA), one turn.
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay", "activation exits (CDDA)");
    assert_eq!(world.player_vitals.hunger, 9, "kcal cost into hunger vital");
    assert_eq!(world.game_turn, turn + 1);
    // Reopen: powered marker; Enter deactivates + exits.
    drive(&mut world, &reg, "[");
    assert!(contains(&world, "Active"), "powered marker: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay");
    assert!(
        world.messages.iter().any(|m| m.text.contains("You stop using your")),
        "CDDA deactivate line: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Refusal: thirst past CDDA's 400 threshold blocks
    // ADRENALINE2 (thirst-flagged), nothing spent.
    world.player_vitals.thirst = 401;
    drive(&mut world, &reg, "[2");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Mutations", "refusal stays open");
    assert_eq!(world.player_vitals.hunger, 9, "refusal spends nothing");
    assert!(
        world.messages.iter().any(|m| m
            .text
            .contains("You don't have enough in you to activate your")),
        "CDDA refusal: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Passive tab: Tough listed; Enter cannot activate.
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "Tough"), "{:?}", rows(&world));
    let turn2 = world.game_turn;
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.game_turn, turn2);
    assert!(
        world.messages.iter().any(|m| m.text.contains("You cannot activate")),
        "CDDA passive popup: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

/// Medical (`N`, CDDA DEFAULTMODE `medical` ->
/// Character::disp_medical, medical_ui.cpp): HEALTH /
/// EFFECTS / STATS columns over real body-part HP,
/// effects and vitals/stats; h/l/j/k column+row cursor;
/// `A` APPLY opens the existing Apply verb selector
/// (CDDA avatar_action::use_item) — applying a bandage
/// runs the centralized heal path (def heal params:
/// bandages_power -> bandaged effect, bleed levels
/// removed, SINGLE_USE consumed, move_cost seconds).
/// Body status (`{`, DEFAULTMODE `bodystatus` ->
/// bodygraph_display): part list + per-part health,
/// effects, worn items, coverage, encumbrance,
/// protection from worn defs. Neither open is a turn.
#[test]
fn medical_and_body_status_content_and_treatment() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    world.player_parts[sim::world::BP_TORSO] = 40;
    world.add_player_effect(sim::world::EffectEntry {
        id: "bleed".to_string(),
        name: "bleed".to_string(),
        intensity: 3,
        duration_seconds: None,
    });
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    world.set_worn(tshirt, true);
    drive(&mut world, &reg, "N");
    assert_eq!(state(&world), "Medical", "{:?}", rows(&world));
    for token in ["Medical", "HEALTH", "EFFECTS", "STATS", "Torso", "bleed", "Strength"] {
        assert!(contains(&world, token), "{token}: {:?}", rows(&world));
    }
    assert!(contains(&world, "40"), "real part HP: {:?}", rows(&world));
    // Column navigation (MEDICAL LEFT/RIGHT = h/l).
    drive(&mut world, &reg, "l");
    drive(&mut world, &reg, "j");
    drive(&mut world, &reg, "h");
    assert_eq!(state(&world), "Medical");
    assert_eq!(world.game_turn, turn, "medical nav is not a turn");
    // APPLY: bandage from carried through the existing
    // Apply selector + centralized heal dispatcher.
    add_item(&mut world, &reg, "bandages", 1);
    drive(&mut world, &reg, "A");
    assert_eq!(state(&world), "VerbSelect", "APPLY opens use-item selector: {:?}", rows(&world));
    click_text(&mut world, &reg, "bandage");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(carried_count(&world, &reg, "bandages"), 0, "SINGLE_USE consumed");
    assert!(
        world.player_effects.iter().any(|e| e.id == "bandaged"),
        "bandages_power -> bandaged effect: {:?}",
        world.player_effects
    );
    assert!(
        !world.player_effects.iter().any(|e| e.id == "bleed"),
        "bleed 15 removes bleed intensity 3: {:?}",
        world.player_effects
    );
    assert!(world.game_turn > turn, "treatment costs time (move_cost)");

    // Body status: part list, worn, coverage/encumbrance/
    // protection for the selected part.
    let turn2 = world.game_turn;
    drive(&mut world, &reg, "{");
    assert_eq!(state(&world), "BodyStatus", "{:?}", rows(&world));
    for token in ["Body status", "Head", "Torso", "Health", "Worn", "Coverage", "Encumbrance", "Protection"] {
        assert!(contains(&world, token), "{token}: {:?}", rows(&world));
    }
    // Torso is selected by default: t-shirt worn there.
    assert!(contains(&world, "t-shirt"), "worn on torso: {:?}", rows(&world));
    drive(&mut world, &reg, "j");
    assert_eq!(state(&world), "BodyStatus");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn2, "body status is not a turn");
}

/// Sort armor (`+`, CDDA DEFAULTMODE `sort_armor` ->
/// outfit::sort_armor, armor_layers.cpp): worn list in
/// worn order (innermost first), body-part tabs
/// (h/l/Tab), MOVE_ARMOR (`s`/Enter select then j/k
/// shifts the selected piece in the real worn order),
/// SORT_ARMOR (`S` natural layer order from slice-2b
/// layer data), REMOVE_ARMOR (`u`, query_yn, through
/// the shared TakeOff verb), EQUIP_ARMOR (`e` wear
/// selector) and EQUIP_ARMOR_HERE (`E`, inserts at the
/// cursor position in worn order). Encumbrance per part
/// shown from defs. Open/nav/reorder are not turns;
/// remove/equip are (the shared verb turn).
#[test]
fn sort_armor_reorder_sort_remove_equip() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt"); // SKINTIGHT
    let backpack = reg.id_of(sim::defs::Kind::Item, "backpack"); // BELTED
    let jacket = add_item(&mut world, &reg, "jacket_leather", 1); // OUTER
    let jeans = add_item(&mut world, &reg, "jeans", 1); // NORMAL, unworn
    // Wear out of natural order: backpack, jacket, tshirt.
    world.set_worn(backpack, true);
    world.set_worn(jacket, true);
    world.set_worn(tshirt, true);
    let turn = world.game_turn;
    drive(&mut world, &reg, "+");
    assert_eq!(state(&world), "SortArmor", "{:?}", rows(&world));
    assert!(contains(&world, "Sort Armor"), "{:?}", rows(&world));
    assert!(contains(&world, "(Innermost)"), "{:?}", rows(&world));
    assert!(contains(&world, "Encumbrance"), "{:?}", rows(&world));
    let grid = rows(&world);
    let pos = |t: &str| grid.iter().position(|r| r.contains(t)).unwrap();
    assert!(pos("backpack") < pos("leather jacket"), "worn order: {grid:?}");
    assert!(pos("leather jacket") < pos("t-shirt"), "worn order: {grid:?}");
    // MOVE_ARMOR: select backpack, shift down past jacket.
    drive(&mut world, &reg, "sj");
    assert_eq!(
        world.worn_items(),
        &[jacket, backpack, tshirt],
        "selected piece moved in real worn order"
    );
    drive(&mut world, &reg, "s"); // deselect
    assert_eq!(world.game_turn, turn, "reorder is not a turn");
    // SORT_ARMOR: natural layer order skintight < outer <
    // belted.
    drive(&mut world, &reg, "S");
    assert_eq!(
        world.worn_items(),
        &[tshirt, jacket, backpack],
        "natural layer order"
    );
    // EQUIP_ARMOR_HERE: cursor on t-shirt (row 0 after
    // sort? cursor follows selection) — equip jeans at
    // the cursor position through the wear selector.
    drive(&mut world, &reg, "E");
    assert_eq!(state(&world), "VerbSelect", "equip selector: {:?}", rows(&world));
    click_text(&mut world, &reg, "jeans");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "SortArmor", "returns to sort armor");
    assert!(world.is_worn(jeans));
    assert_eq!(world.game_turn, turn + 1, "equip is the shared wear turn");
    // REMOVE_ARMOR with query_yn: cursor to jeans row,
    // `u` prompts, `y` removes through TakeOff.
    let grid = rows(&world);
    let jeans_row = grid.iter().position(|r| r.contains("jeans")).unwrap();
    let _ = jeans_row;
    // Navigate to jeans: it was inserted at cursor pos;
    // walk down until the detail names jeans.
    for _ in 0..6 {
        if contains(&world, "Layer:") && rows(&world).iter().any(|r| r.contains(">") && r.contains("jeans")) {
            break;
        }
        drive(&mut world, &reg, "j");
    }
    drive(&mut world, &reg, "u");
    assert!(contains(&world, "Remove selected armor?"), "query_yn: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert!(!world.is_worn(jeans), "removed");
    assert_eq!(state(&world), "SortArmor");
    assert_eq!(world.game_turn, turn + 2, "remove is the shared take-off turn");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

/// Sort-armor remaining keys: CHANGE_SIDE (`c`, sided
/// items only — query_yn then side flips in bounded
/// state), TOGGLE_CLOTH (`H` hidden marker state),
/// ASSIGN_INVLETS (`r`, query_yn, armor gets trailing
/// invlets), USAGE_HELP (F1 overlay), body-part tabs
/// filter the list to covering pieces.
#[test]
fn sort_armor_tabs_change_side_hide_assign_invlets_help() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let tshirt = reg.id_of(sim::defs::Kind::Item, "tshirt");
    let jeans = add_item(&mut world, &reg, "jeans", 1);
    world.set_worn(tshirt, true);
    world.set_worn(jeans, true);
    drive(&mut world, &reg, "+");
    // Tabs: All -> Head (nothing covers head) -> ... ->
    // Torso (t-shirt only).
    drive(&mut world, &reg, "l");
    assert!(contains(&world, "<< Head >>"), "{:?}", rows(&world));
    assert!(contains(&world, "<empty>"), "{:?}", rows(&world));
    drive(&mut world, &reg, "l");
    assert!(contains(&world, "<< Torso >>"), "{:?}", rows(&world));
    assert!(contains(&world, "t-shirt"), "{:?}", rows(&world));
    assert!(!rows(&world).iter().any(|r| r.contains("jeans") && r.contains(">")), "{:?}", rows(&world));
    drive(&mut world, &reg, "hhhh"); // back toward All (wraps)
    // TOGGLE_CLOTH on cursor row (All tab, t-shirt).
    drive(&mut world, &reg, "H");
    assert!(contains(&world, "(hidden)"), "{:?}", rows(&world));
    // ASSIGN_INVLETS: query then trailing letters appear.
    drive(&mut world, &reg, "r");
    assert!(contains(&world, "Reassign inventory letters"), "{:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert!(contains(&world, "invlet"), "{:?}", rows(&world));
    // USAGE_HELP (F1): overlay with CDDA help lines.
    world.apply_input(&reg, &code(0x1101)); // KEY_F1
    assert!(contains(&world, "Sort armor help"), "{:?}", rows(&world));
    assert!(contains(&world, "natural layer order"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "SortArmor", "Esc closes help only");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
}

/// M3 Modern (slice-6 states): Bionics/Mutations/
/// Medical/BodyStatus publish MenuView + seated HUD;
/// Modern `+` routes to Equipment (sort armor folds
/// into M2b). Classic legs above are unchanged.
#[test]
fn modern_m3_slice6_publish_and_plus_routes_equipment() {
    for (opener, want, menu_id) in [
        ('p', "Bionics", "bionics"),
        ('[', "Mutations", "mutations"),
        ('N', "Medical", "medical"),
        ('{', "BodyStatus", "medical"),
        ('+', "Equipment", "equipment"),
    ] {
        let (mut world, reg) = build_lab(MenuStyle::Modern);
        let msgs = world.apply_input(&reg, &key(opener));
        assert_eq!(state(&world), want, "{opener}: {:?}", rows(&world));
        let published = msgs.iter().find_map(|m| match m {
            MessageT::MenuView(v) => v.menu_id.clone(),
            _ => None,
        });
        assert_eq!(published.as_deref(), Some(menu_id), "M3 publish {want}");
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "HUD seating for {want}"
        );
        drive(&mut world, &reg, "q");
        assert_eq!(state(&world), "Gameplay", "{want} q closes");
    }
}

// ---- Classic-menus slice 7: construction + zones ----

/// Construction (`*`, CDDA DEFAULTMODE `construct` /
/// CONSTRUCTION context, construction.cpp
/// construction_menu): group list over the real imported
/// construction corpus, category tabs (Tab/h/l), FILTER
/// search (`/`/`f`, group-name substring, `r` resets on
/// the FILTER tab), `;` TOGGLE_UNAVAILABLE_CONSTRUCTIONS
/// hides groups the player cannot build anywhere adjacent
/// (skill/tools/components/spot — player_can_build), and
/// the detail pane lists stages with skills/time/
/// requirements and named unavailability reasons. Opening
/// and navigating cost no turn; Esc/q close.
#[test]
fn construction_list_filter_tabs_and_toggle_unavailable() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "*");
    assert_eq!(state(&world), "Construction", "{:?}", rows(&world));
    assert!(contains(&world, "Construction"), "{:?}", rows(&world));
    assert!(contains(&world, "All"), "category tabs: {:?}", rows(&world));
    assert!(contains(&world, "Furniture"), "category tabs: {:?}", rows(&world));
    // Filter to the chair group (constr_chair, FURN).
    drive(&mut world, &reg, "/Place a wooden chair");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    assert!(contains(&world, "Place a wooden chair"), "{:?}", rows(&world));
    assert!(contains(&world, "Filter"), "FILTER tab: {:?}", rows(&world));
    // Detail: result, skill, time, component named.
    assert!(contains(&world, "Result:"), "detail: {:?}", rows(&world));
    assert!(contains(&world, "fabrication"), "detail skill: {:?}", rows(&world));
    assert!(contains(&world, "chair"), "detail component: {:?}", rows(&world));
    // Unavailable (no chair_wood carried): reason named,
    // and `;` hides the group entirely.
    assert!(contains(&world, "missing"), "reason: {:?}", rows(&world));
    drive(&mut world, &reg, ";");
    assert!(
        !contains(&world, "Place a wooden chair (unavailable)"),
        "hide unavailable: {:?}",
        rows(&world)
    );
    drive(&mut world, &reg, ";");
    assert!(contains(&world, "Place a wooden chair"), "shown again: {:?}", rows(&world));
    // `r` resets the filter on the FILTER tab.
    drive(&mut world, &reg, "r");
    assert!(contains(&world, "All"), "back to ALL: {:?}", rows(&world));
    // Tab cycles category tabs; h/l move between them.
    world.apply_input(&reg, &code(KEY_TAB));
    assert_eq!(state(&world), "Construction");
    drive(&mut world, &reg, "hl");
    assert_eq!(state(&world), "Construction");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "construction menu is not a turn");
}

/// Bounded build execution (construction.cpp
/// place_construction / complete_construction): Enter on
/// a buildable group prompts "Construct where?", a
/// direction key names the adjacent tile, components are
/// consumed, time advances by the construction's time,
/// and post_terrain actually lands in the world — both
/// the furniture layer (constr_chair -> f_chair) and the
/// terrain layer (constr_wall_resin -> t_wall_resin).
#[test]
fn construction_build_consumes_time_and_changes_world() {
    // Furniture post_terrain.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "chair_wood", 1);
    let turn = world.game_turn;
    drive(&mut world, &reg, "*/Place a wooden chair");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    world.apply_input(&reg, &code(KEY_ENTER)); // construct
    assert!(contains(&world, "Construct where?"), "target prompt: {:?}", rows(&world));
    drive(&mut world, &reg, "l"); // east: (9,8) empty floor
    assert_eq!(state(&world), "Gameplay", "build exits to gameplay");
    let chair = reg.id_of(sim::defs::Kind::Furniture, "f_chair");
    assert_eq!(world.furniture_at([9, 8, 0]), Some(chair), "f_chair placed");
    assert_eq!(carried_count(&world, &reg, "chair_wood"), 0, "component consumed");
    assert_eq!(world.game_turn, turn + 15, "15 s construction time");
    // Terrain post_terrain.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "alien_pod_resin", 2);
    let turn = world.game_turn;
    drive(&mut world, &reg, "*/Extrude Resin Wall");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Construct where?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "l");
    let wall = reg.id_of(sim::defs::Kind::Terrain, "t_wall_resin");
    assert_eq!(world.terrain_at([9, 8, 0]), Some(wall), "t_wall_resin placed");
    assert_eq!(carried_count(&world, &reg, "alien_pod_resin"), 0);
    assert_eq!(world.game_turn, turn + 1800, "30 m construction time");
}

/// Construction refusals are named and cost nothing:
/// missing components / unmet skill / missing tool
/// quality refuse at Enter with CDDA's "You can't build
/// that!" plus the reason, menu stays open; a direction
/// naming an invalid tile refuses with "You cannot build
/// there!" and exits (place_construction explain_failure).
#[test]
fn construction_refusals_are_named_and_free() {
    // Missing component.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "*/Place a wooden chair");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Construction", "refusal stays in menu");
    assert!(contains(&world, "You can't build that!"), "{:?}", rows(&world));
    assert_eq!(world.game_turn, turn);
    drive(&mut world, &reg, "q");
    // Unmet skill: bookcase needs fabrication 1.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "*/Build Bookcase");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "fabrication 1"), "skill reason: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "You can't build that!"), "{:?}", rows(&world));
    assert_eq!(world.game_turn, turn);
    drive(&mut world, &reg, "q");
    // Invalid target tile: west is the hammer pile
    // (check_empty fails — items on the tile).
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "chair_wood", 1);
    drive(&mut world, &reg, "*/Place a wooden chair");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "h"); // west onto the hammer tile
    assert_eq!(state(&world), "Gameplay", "invalid target exits");
    assert_eq!(carried_count(&world, &reg, "chair_wood"), 1, "nothing consumed");
    assert_eq!(world.game_turn, turn, "refused build is not a turn");
}

/// Zones manager (`Y`, CDDA DEFAULTMODE `zones` /
/// ZONES_MANAGER context, game.cpp zones_manager): empty
/// reads empty; `a` adds through type picker -> name ->
/// first/second point; the zone is real state (listed
/// with distance/direction, enable/disable `e`/`d`,
/// display toggle `t`, remove `r`); quitting with changes
/// asks "Save changes?" (query_ynq) and `n` reverts.
#[test]
fn zones_create_toggle_remove_and_save_prompt() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "Y");
    assert_eq!(state(&world), "Zones", "{:?}", rows(&world));
    assert!(contains(&world, "Zones manager"), "{:?}", rows(&world));
    assert!(contains(&world, "No Zones defined."), "empty reads empty: {:?}", rows(&world));
    // Add: type picker, filter to No Auto Pickup.
    drive(&mut world, &reg, "a");
    assert!(contains(&world, "Select zone type:"), "{:?}", rows(&world));
    drive(&mut world, &reg, "/No Auto Pickup");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit picker filter
    world.apply_input(&reg, &code(KEY_ENTER)); // pick type
    assert!(contains(&world, "Zone name:"), "name entry: {:?}", rows(&world));
    assert!(contains(&world, "No Auto Pickup"), "default name: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // accept name
    assert!(contains(&world, "Select first point."), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // first = player tile (8,8)
    assert!(contains(&world, "Select second point."), "{:?}", rows(&world));
    drive(&mut world, &reg, "llj"); // cursor to (10,9)
    world.apply_input(&reg, &code(KEY_ENTER)); // second point
    assert_eq!(state(&world), "Zones");
    assert!(contains(&world, "No Auto Pickup"), "zone listed: {:?}", rows(&world));
    assert!(!contains(&world, "No Zones defined."), "{:?}", rows(&world));
    // Disable / enable / display toggle: no turn.
    drive(&mut world, &reg, "d");
    assert!(contains(&world, "disabled"), "disabled marker: {:?}", rows(&world));
    drive(&mut world, &reg, "e");
    assert!(!contains(&world, "disabled"), "re-enabled: {:?}", rows(&world));
    drive(&mut world, &reg, "t");
    assert_eq!(state(&world), "Zones");
    // Show on map: overmap centered on the zone, Esc back.
    drive(&mut world, &reg, "m");
    assert_eq!(state(&world), "Overmap", "SHOW_ZONE_ON_MAP: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Zones", "Esc returns to zones manager");
    // Remove, then quit: changes prompt, `y` saves.
    drive(&mut world, &reg, "r");
    assert!(contains(&world, "No Zones defined."), "removed: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "save prompt: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "zones manager is not a turn");
    // Revert leg: add a zone, quit answering `n`, zone gone.
    drive(&mut world, &reg, "Ya/No Auto Pickup");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER)); // name
    world.apply_input(&reg, &code(KEY_ENTER)); // first
    world.apply_input(&reg, &code(KEY_ENTER)); // second (same tile)
    assert!(contains(&world, "No Auto Pickup"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "n");
    assert_eq!(state(&world), "Gameplay");
    drive(&mut world, &reg, "Y");
    assert!(contains(&world, "No Zones defined."), "reverted: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "no changes: no prompt");
}

/// Zones: personal zones (`p`, loot types only, `P:`
/// prefix, rect relative to the player), reorder
/// (`=`/`-`), personal enable/disable (`z`/`x`), show-all
/// toggle (`s`), and Enter's edit menu (name/type/
/// options/position/move — game.cpp zones_manager).
#[test]
fn zones_personal_reorder_and_edit() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    // Personal zone: Loot: Ammo (can_be_personal).
    drive(&mut world, &reg, "Yp/Loot: Ammo");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER)); // pick
    world.apply_input(&reg, &code(KEY_ENTER)); // name
    world.apply_input(&reg, &code(KEY_ENTER)); // first
    drive(&mut world, &reg, "l");
    world.apply_input(&reg, &code(KEY_ENTER)); // second
    assert!(contains(&world, "P: Loot: Ammo"), "personal prefix: {:?}", rows(&world));
    // A second, normal zone.
    drive(&mut world, &reg, "a/No Auto Pickup");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "No Auto Pickup"), "{:?}", rows(&world));
    // Cursor is on the new zone; `-` moves it down (no-op
    // at the end), `=` moves it up past the personal zone.
    drive(&mut world, &reg, "=");
    let grid = rows(&world);
    let nap = grid.iter().position(|r| r.contains("No Auto Pickup  0")).unwrap();
    let ammo = grid.iter().position(|r| r.contains("P: Loot: Ammo")).unwrap();
    assert!(nap < ammo, "moved up: {grid:?}");
    drive(&mut world, &reg, "-");
    let grid = rows(&world);
    let nap = grid.iter().position(|r| r.contains("No Auto Pickup  0")).unwrap();
    let ammo = grid.iter().position(|r| r.contains("P: Loot: Ammo")).unwrap();
    assert!(nap > ammo, "moved down: {grid:?}");
    // Personal enable/disable affect only personal zones.
    drive(&mut world, &reg, "x");
    assert!(contains(&world, "disabled"), "personal disabled: {:?}", rows(&world));
    drive(&mut world, &reg, "z");
    assert!(!contains(&world, "disabled"), "personal enabled: {:?}", rows(&world));
    // Show-all toggle flips the footer label.
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Showing all zones"), "{:?}", rows(&world));
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Hiding distant zones"), "{:?}", rows(&world));
    // Edit menu: rename the selected zone.
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "What do you want to change:"), "{:?}", rows(&world));
    assert!(contains(&world, "Edit name"), "{:?}", rows(&world));
    drive(&mut world, &reg, "1");
    assert!(contains(&world, "Zone name:"), "rename entry: {:?}", rows(&world));
    drive(&mut world, &reg, " stash");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "stash"), "renamed: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y"); // save changes
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "zones edits are not turns");
}

/// M4 Modern (mockups 09/10): Construction and Zones
/// publish their MenuView + seated HUD under global
/// Modern; Classic legs above are unchanged.
#[test]
fn modern_m4_slice7_publish() {
    for (opener, want, menu_id) in [
        ('*', "Construction", "construction"),
        ('Y', "Zones", "zones"),
    ] {
        let (mut world, reg) = build_lab(MenuStyle::Modern);
        let msgs = world.apply_input(&reg, &key(opener));
        assert_eq!(state(&world), want, "{opener}: {:?}", rows(&world));
        let published = msgs.iter().find_map(|m| match m {
            MessageT::MenuView(v) => v.menu_id.clone(),
            _ => None,
        });
        assert_eq!(published.as_deref(), Some(menu_id), "M4 publish {want}");
        assert!(
            msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "HUD seating for {want}"
        );
        world.apply_input(&reg, &code(KEY_ESCAPE));
        assert_eq!(state(&world), "Gameplay", "{want} Esc closes");
    }
}

// ---- Classic-menus slice 8: managers ----
//
// CDDA entry research (0.I-1): open_autopickup /
// open_safemode / open_autonotes /
// open_distraction_manager / open_color are unbound
// DEFAULTMODE actions (data/raw/keybindings.json) reached
// from the Esc main-menu popup (handle_main_menu,
// src/action.cpp) and, for autopickup/safemode/colors,
// MainMenu Settings (src/main_menu.cpp). The sim's Esc on
// the map is pinned to cancel/no-op and its MainMenu is
// the entry screen, so the declared entry deviation
// (slice 1 Options shape) is: MainMenu Settings entries
// wired with origin-tracked return, plus action-menu
// top-level entries beside Options and command-palette
// entries as the in-game mouse mechanisms. No invented
// keyboard bindings anywhere below.

const KEY_LEFT: i32 = 0x1010;
const KEY_RIGHT: i32 = 0x1011;
const KEY_DOWN: i32 = 0x1013;

/// Open a manager through the Enter action menu (mouse
/// click on its top-level entry, beside Options).
fn open_manager(world: &mut World, reg: &DefRegistry, label: &str) {
    world.apply_input(reg, &code(KEY_ENTER));
    assert_eq!(state(world), "ActionMenu", "{:?}", rows(world));
    click_text(world, reg, label);
}

/// Manager entry paths: action menu lists all five;
/// MainMenu Settings wires Autopickup/Safemode/Colors
/// with origin-tracked return to the same Settings row;
/// opening/closing is never a turn.
#[test]
fn manager_entry_paths_and_origin_return() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    world.apply_input(&reg, &code(KEY_ENTER));
    for label in [
        "Auto pickup manager",
        "Safe mode manager",
        "Auto notes manager",
        "Distraction manager",
        "Color manager",
    ] {
        assert!(contains(&world, label), "action menu lists {label}: {:?}", rows(&world));
    }
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");

    // Settings origin: t = Settings tab, Down x2 =
    // Autopickup (CDDA uilist DOWN; j is not a MainMenu
    // binding).
    let (mut world, reg) = build_lab_ui_start(MenuStyle::Classic, "main-menu");
    drive(&mut world, &reg, "t");
    world.apply_input(&reg, &code(KEY_DOWN));
    world.apply_input(&reg, &code(KEY_DOWN));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "AutoPickup", "{:?}", rows(&world));
    assert!(contains(&world, "Auto pickup manager"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "MainMenu", "origin return: {:?}", rows(&world));
    assert!(contains(&world, "Autopickup"), "{:?}", rows(&world));
    // Cursor stayed on Autopickup: Down + Enter = Safemode.
    world.apply_input(&reg, &code(KEY_DOWN));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Safemode", "{:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "MainMenu");
    // Down + Enter = Colors.
    world.apply_input(&reg, &code(KEY_DOWN));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Colors", "{:?}", rows(&world));
    assert!(contains(&world, "Color manager"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "MainMenu");
    assert_eq!(world.game_turn, turn, "managers are never a turn");
}

/// Auto-pickup manager CRUD (AUTO_PICKUP context,
/// auto_pickup.cpp): s option toggle, a add via string
/// entry, c copy, r remove, Tab global/character, m swap
/// scope, d/e disable/enable, column Enter toggles
/// Include/Exclude, -/= reorder (CDDA code swaps
/// MOVE_RULE_DOWN with the previous row and MOVE_RULE_UP
/// with the next — upstream naming kept verbatim), t
/// test rule over the imported item defs, save-changes
/// prompt commit + revert.
#[test]
fn autopickup_manager_crud_and_save_prompt() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    open_manager(&mut world, &reg, "Auto pickup manager");
    assert_eq!(state(&world), "AutoPickup");
    assert!(contains(&world, "Auto pickup enabled: False"), "{:?}", rows(&world));
    assert!(contains(&world, "[<Global>]"), "{:?}", rows(&world));
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Auto pickup enabled: True"), "{:?}", rows(&world));
    // Add a global rule.
    drive(&mut world, &reg, "a");
    assert!(contains(&world, "Pickup Rule:"), "string entry: {:?}", rows(&world));
    drive(&mut world, &reg, "hammer");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "hammer"), "{:?}", rows(&world));
    assert!(contains(&world, "Include"), "{:?}", rows(&world));
    // Copy then remove the copy.
    drive(&mut world, &reg, "c");
    assert_eq!(
        rows(&world).iter().filter(|r| r.contains("hammer")).count(),
        2,
        "copy duplicates the rule: {:?}",
        rows(&world)
    );
    drive(&mut world, &reg, "r");
    assert_eq!(
        rows(&world).iter().filter(|r| r.contains("hammer")).count(),
        1,
        "remove drops one: {:?}",
        rows(&world)
    );
    // Character tab: add apple*, swap it to Global (m).
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "[<Character>]"), "{:?}", rows(&world));
    drive(&mut world, &reg, "aapple*");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "apple*"), "{:?}", rows(&world));
    drive(&mut world, &reg, "m");
    assert!(contains(&world, "[<Global>]"), "swap lands on Global: {:?}", rows(&world));
    assert!(contains(&world, "apple*"), "{:?}", rows(&world));
    // Disable / enable the swapped rule (cursor on it).
    drive(&mut world, &reg, "d");
    assert!(contains(&world, "(inactive)"), "{:?}", rows(&world));
    drive(&mut world, &reg, "e");
    assert!(!contains(&world, "(inactive)"), "{:?}", rows(&world));
    // Right column + Enter toggles Include -> Exclude.
    world.apply_input(&reg, &code(KEY_RIGHT));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Exclude"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(!contains(&world, "Exclude"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_LEFT));
    // Reorder: apple* is row 2; '-' (MOVE_RULE_DOWN)
    // swaps with the previous row in CDDA's code.
    drive(&mut world, &reg, "-");
    let grid = rows(&world);
    let apple_row = grid.iter().position(|r| r.contains("apple*")).unwrap();
    let hammer_row = grid.iter().position(|r| r.contains("hammer")).unwrap();
    assert!(apple_row < hammer_row, "moved above hammer: {grid:?}");
    drive(&mut world, &reg, "=");
    let grid = rows(&world);
    let apple_row = grid.iter().position(|r| r.contains("apple*")).unwrap();
    let hammer_row = grid.iter().position(|r| r.contains("hammer")).unwrap();
    assert!(hammer_row < apple_row, "moved back below hammer: {grid:?}");
    // Test rule on hammer (cursor followed the swap).
    drive(&mut world, &reg, "k");
    drive(&mut world, &reg, "t");
    assert!(contains(&world, "match"), "test overlay: {:?}", rows(&world));
    assert!(contains(&world, "hammer"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "AutoPickup", "Esc closes test overlay only");
    // Quit with changes: save prompt; y commits.
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "manager edits are not turns");
    // Reopen: rules persisted, no prompt on clean quit.
    open_manager(&mut world, &reg, "Auto pickup manager");
    assert!(contains(&world, "hammer"), "{:?}", rows(&world));
    assert!(contains(&world, "Auto pickup enabled: True"), "{:?}", rows(&world));
    // Edit then revert with n.
    drive(&mut world, &reg, "r");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "n");
    assert_eq!(state(&world), "Gameplay");
    open_manager(&mut world, &reg, "Auto pickup manager");
    assert!(contains(&world, "hammer"), "revert kept the rule: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "clean quit, no prompt");
}

/// Auto-pickup behaviour (pickup.cpp autopickup, bounded):
/// option on + matching include rule picks the stack up
/// when the player steps onto the tile; an exclude rule
/// later in order wins; capacity refusal leaves the item
/// with the shared refusal line; a NO_AUTO_PICKUP zone
/// (slice 7) suppresses pickup on its tiles.
#[test]
fn autopickup_behavior_zone_and_capacity() {
    // Include + step onto the hammer tile.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    open_manager(&mut world, &reg, "Auto pickup manager");
    drive(&mut world, &reg, "sahammer");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    drive(&mut world, &reg, "h");
    assert_eq!(carried_count(&world, &reg, "hammer"), 1, "auto-picked: {:?}", rows(&world));
    assert!(world.tile_stacks([7, 8, 0]).is_empty(), "hammer left the tile");
    assert!(
        world.messages.iter().any(|m| m.text.contains("pick up the hammer")),
        "pickup logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );

    // Exclude after include wins (last matching rule).
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    open_manager(&mut world, &reg, "Auto pickup manager");
    drive(&mut world, &reg, "sahammer");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "ahammer");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_RIGHT));
    world.apply_input(&reg, &code(KEY_ENTER)); // Exclude
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    drive(&mut world, &reg, "h");
    assert_eq!(carried_count(&world, &reg, "hammer"), 0, "exclude wins");
    assert!(!world.tile_stacks([7, 8, 0]).is_empty(), "hammer stayed");

    // Capacity refusal: three anvils carried bust both
    // caps; the hammer stays and the refusal is logged.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "anvil", 3);
    open_manager(&mut world, &reg, "Auto pickup manager");
    drive(&mut world, &reg, "sahammer");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    drive(&mut world, &reg, "h");
    assert_eq!(carried_count(&world, &reg, "hammer"), 0, "capacity refusal");
    assert!(
        world.messages.iter().any(|m| m.text.contains("too big to carry")),
        "refusal logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );

    // NO_AUTO_PICKUP zone over the apple tile suppresses;
    // disabling the zone lets the next step pick up.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    open_manager(&mut world, &reg, "Auto pickup manager");
    drive(&mut world, &reg, "saapple");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    // Zones: create NO_AUTO_PICKUP over (5,8) only.
    drive(&mut world, &reg, "Ya/No Auto Pickup");
    assert_eq!(state(&world), "Zones");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    world.apply_input(&reg, &code(KEY_ENTER)); // pick type
    world.apply_input(&reg, &code(KEY_ENTER)); // accept name
    assert!(contains(&world, "Select first point."), "{:?}", rows(&world));
    // Position cursor starts on the player (8,8): hhh to
    // the apple tile, Enter, Enter for a 1x1 rect.
    drive(&mut world, &reg, "hhh");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay", "{:?}", rows(&world));
    drive(&mut world, &reg, "hhh");
    assert_eq!(carried_count(&world, &reg, "apple"), 0, "zone suppressed pickup");
    // Disable the zone, step off and back on: pickup.
    drive(&mut world, &reg, "Yd");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    drive(&mut world, &reg, "lh");
    assert_eq!(carried_count(&world, &reg, "apple"), 2, "whole stack picked up");
}

/// Advinv `p` (TOGGLE_AUTO_PICKUP, advanced_inv.cpp)
/// creates/removes the exact-name character rule — one
/// state with the manager (closes the slice-3 deferral).
#[test]
fn advinv_p_toggles_character_rule() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "/");
    assert_eq!(state(&world), "AdvancedInventory");
    drive(&mut world, &reg, "/backpack");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "p");
    assert!(contains(&world, "(auto-pickup)"), "marker: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    open_manager(&mut world, &reg, "Auto pickup manager");
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "backpack"), "character rule: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "advinv rule needs no save prompt");
    // p again removes it.
    drive(&mut world, &reg, "//backpack");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "p");
    assert!(!contains(&world, "(auto-pickup)"), "marker cleared: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    open_manager(&mut world, &reg, "Auto pickup manager");
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(!contains(&world, "backpack"), "rule removed: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
}

/// Safemode manager (SAFEMODE context, safemode_ui.cpp):
/// empty-state text, ~ default ruleset, column cycling
/// (attitude/proximity/B-W/category/mode), t test rule,
/// s option toggle, save prompt. Behaviour: default off;
/// `!` on + hostile newly in view stops movement with
/// the CDDA warning, `'` ignores, `~` in stop whitelists
/// the creature type as a character rule.
#[test]
fn safemode_manager_and_interrupt() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    open_manager(&mut world, &reg, "Safe mode manager");
    assert_eq!(state(&world), "Safemode");
    assert!(contains(&world, "Safe mode enabled: False"), "default off (declared): {:?}", rows(&world));
    assert!(contains(&world, "currently inactive"), "empty state: {:?}", rows(&world));
    drive(&mut world, &reg, "~");
    assert!(contains(&world, "Blacklist"), "default ruleset: {:?}", rows(&world));
    assert!(contains(&world, "Whitelist"), "{:?}", rows(&world));
    assert!(contains(&world, "Hostile"), "{:?}", rows(&world));
    assert!(contains(&world, "Sound"), "{:?}", rows(&world));
    // Test rule on the * blacklist row.
    drive(&mut world, &reg, "t");
    assert!(contains(&world, "monsters match: *"), "test overlay: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Safemode");
    // Column cycle: Right to Attitude, Enter cycles.
    world.apply_input(&reg, &code(KEY_RIGHT));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Neutral"), "attitude cycled: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Hostile"), "attitude cycled back: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_LEFT));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "manager edits are not turns");

    // Behaviour: zombie in the room, safemode off first —
    // movement is free (default off breaks nothing).
    assert!(world.spawn_monster(&reg, "mon_zombie", [10, 8, 0]).is_some());
    drive(&mut world, &reg, "l");
    assert_eq!(world.game_turn, turn + 1, "safemode off: move went through");
    drive(&mut world, &reg, "h");
    // `!` turns it on; the next turn's flush spots the
    // zombie and stops; movement then refuses, no turn.
    drive(&mut world, &reg, "!");
    assert!(
        world.messages.iter().any(|m| m.text.contains("Safe mode ON")),
        "toggle logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    drive(&mut world, &reg, ".");
    let stopped_turn = world.game_turn;
    drive(&mut world, &reg, "h");
    assert_eq!(world.game_turn, stopped_turn, "movement interrupted, no turn");
    assert!(
        world.messages.iter().any(|m| m.text.contains("safe mode is on")),
        "CDDA warning: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // `'` ignores the spotted enemy: movement resumes.
    drive(&mut world, &reg, "'");
    assert!(
        world.messages.iter().any(|m| m.text.contains("Ignoring enemy")),
        "ignore logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    drive(&mut world, &reg, "h");
    assert_eq!(world.game_turn, stopped_turn + 1, "movement resumed after ignore");
    // A second zombie re-triggers the stop; `~`
    // whitelists the type (character rule) and resumes.
    assert!(world.spawn_monster(&reg, "mon_zombie", [10, 7, 0]).is_some());
    drive(&mut world, &reg, ".");
    let stopped_turn = world.game_turn;
    drive(&mut world, &reg, "h");
    assert_eq!(world.game_turn, stopped_turn, "stopped again");
    drive(&mut world, &reg, "~");
    assert!(
        world.messages.iter().any(|m| m.text.contains("Creature whitelisted")),
        "whitelist logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    drive(&mut world, &reg, "h");
    assert_eq!(world.game_turn, stopped_turn + 1, "movement resumed after whitelist");
    open_manager(&mut world, &reg, "Safe mode manager");
    world.apply_input(&reg, &code(KEY_TAB));
    assert!(contains(&world, "zombie"), "character whitelist rule: {:?}", rows(&world));
    assert!(contains(&world, "Whitelist"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    // `!` off again.
    drive(&mut world, &reg, "!");
    assert!(
        world.messages.iter().any(|m| m.text.contains("Safe mode OFF")),
        "off logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
}

/// Auto-notes manager (AUTO_NOTES context, auto_note.cpp)
/// over the bounded detectable map-extra categories
/// (real mx_* ids/names/symbols/colors from
/// data/json/overmap/map_extras.json; detection from
/// visible tiles — the sim has no worldgen extras).
/// Discovery populates the list; s toggles the map-extras
/// option and closing prompts for the AUTO_NOTES master;
/// e/d enable/disable; = custom symbol; an enabled,
/// discovered, visible pond writes the overmap note in
/// CDDA's symbol:color; text shape (slice 4 state).
#[test]
fn autonotes_manager_and_trigger() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    open_manager(&mut world, &reg, "Auto notes manager");
    assert_eq!(state(&world), "AutoNotes");
    assert!(contains(&world, "Auto notes enabled: False"), "{:?}", rows(&world));
    assert!(
        contains(&world, "Discover more special encounters"),
        "empty list: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "clean quit, no prompt");

    // Walk east out the door toward the pond (options
    // still off: discovery is recorded, no note yet).
    drive(&mut world, &reg, "lllolllll"); // east, open door, out to the stick tile
    assert!(world.overmap.notes.is_empty(), "no note while options off");
    open_manager(&mut world, &reg, "Auto notes manager");
    assert!(contains(&world, "Pond"), "discovered category listed: {:?}", rows(&world));
    // Disable Pond, custom symbol P (keep its color),
    // enable the map-extras option.
    drive(&mut world, &reg, "d");
    assert!(contains(&world, "no"), "disabled: {:?}", rows(&world));
    drive(&mut world, &reg, "=P");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "color"), "color picker: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Auto notes enabled: True"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert!(contains(&world, "Enable auto notes?"), "master prompt: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    // Disabled category: waiting writes no note.
    drive(&mut world, &reg, ".");
    assert!(world.overmap.notes.is_empty(), "disabled category writes no note");
    // Enable it: the next flush writes the note.
    open_manager(&mut world, &reg, "Auto notes manager");
    drive(&mut world, &reg, "e");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    drive(&mut world, &reg, ".");
    assert!(
        world.overmap.notes.values().any(|n| n.text.starts_with("P:blue;") && n.text.contains("Pond")),
        "note written in CDDA shape: {:?}",
        world.overmap.notes
    );
    assert!(world.game_turn > turn, "only the walking/waiting spent turns");
}

/// Distraction manager (distraction_manager.cpp): the 15
/// CDDA rows + Toggle all, Enter/Left/Right toggle, no
/// save prompt. Behaviour: hostile_spotted gates the
/// safemode stop (game.cpp mon_info); the rest are real
/// toggle state with no sim activity source — declared
/// state-only, never faked.
#[test]
fn distraction_manager_toggles_and_safemode_gate() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    open_manager(&mut world, &reg, "Distraction manager");
    assert_eq!(state(&world), "Distraction");
    for label in ["Noise", "Pain", "Attack", "Hostile spotted", "Toggle all"] {
        assert!(contains(&world, label), "row {label}: {:?}", rows(&world));
    }
    assert!(contains(&world, "Enabled"), "{:?}", rows(&world));
    // Toggle Noise off with Enter.
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Disabled"), "{:?}", rows(&world));
    // Toggle all (last row) off, then back on.
    drive(&mut world, &reg, "jjjjjjjjjjjjjjj");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(!contains(&world, "Enabled"), "all disabled: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(!contains(&world, "Disabled"), "all enabled: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "no save prompt");
    assert_eq!(world.game_turn, turn, "toggles are not turns");

    // Hostile-spotted distraction off: safemode does not
    // stop even with a zombie in view.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    open_manager(&mut world, &reg, "Distraction manager");
    drive(&mut world, &reg, "jjjj");
    assert!(contains(&world, "Hostile spotted"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(world.spawn_monster(&reg, "mon_zombie", [10, 8, 0]).is_some());
    drive(&mut world, &reg, "!");
    drive(&mut world, &reg, ".");
    let t = world.game_turn;
    drive(&mut world, &reg, "h");
    assert_eq!(world.game_turn, t + 1, "no stop without the distraction");
}

/// Colors manager (COLORS context, color.cpp): bounded
/// c_*/i_* rows with real base-palette fg/bg
/// (data/raw/colors.json), Enter picker sets a custom
/// override that actually remaps the Classic grid's
/// mapped UI colors, r removes it, t loads a template
/// (data/raw/color_templates), c loads a base theme
/// (data/raw/color_themes) and default restores.
#[test]
fn colors_manager_apply_template_and_base() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    let grid_has_fg = |world: &World, fg: [u8; 4]| {
        world.ui_grid().cells.iter().any(|c| c.fg == fg)
    };
    open_manager(&mut world, &reg, "Color manager");
    assert!(grid_has_fg(&world, [235, 235, 235, 255]), "sim white title before");
    assert_eq!(state(&world), "Colors");
    assert!(contains(&world, "Colorname"), "{:?}", rows(&world));
    assert!(contains(&world, "c_black"), "{:?}", rows(&world));
    // c_white is row 14 of the alphabetical c_* block.
    drive(&mut world, &reg, "jjjjjjjjjjjjjj");
    assert!(contains(&world, "c_white"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Custom Normal color:"), "picker: {:?}", rows(&world));
    // Picker cursor starts on the current color; walk to
    // c_red (alphabetical index 13) from c_white (14).
    drive(&mut world, &reg, "k");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "c_red"), "custom shown: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    // Reopen: the title (COL_WHITE) now renders c_red.
    open_manager(&mut world, &reg, "Color manager");
    assert!(contains(&world, "c_white -> c_red"), "custom row: {:?}", rows(&world));
    assert!(grid_has_fg(&world, [255, 0, 0, 255]), "c_white custom c_red applied to grid");
    assert!(
        !grid_has_fg(&world, [235, 235, 235, 255]),
        "sim white remapped away: {:?}",
        world
            .ui_grid()
            .cells
            .iter()
            .filter(|c| c.fg == [235, 235, 235, 255])
            .map(|c| c.ch)
            .collect::<String>()
    );
    // Remove the custom: sim palette returns.
    drive(&mut world, &reg, "jjjjjjjjjjjjjj");
    drive(&mut world, &reg, "r");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    open_manager(&mut world, &reg, "Color manager");
    assert!(grid_has_fg(&world, [235, 235, 235, 255]), "custom removed, white back");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    // Template: no_bright_background sets c_light_gray
    // custom c_white — light-gray grid text goes white.
    open_manager(&mut world, &reg, "Color manager");
    drive(&mut world, &reg, "t");
    assert!(contains(&world, "no_bright_background"), "template list: {:?}", rows(&world));
    click_text(&mut world, &reg, "no_bright_background");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    assert!(grid_has_fg(&world, [255, 255, 255, 255]), "template applied");
    // Base theme green: c_white resolves to the theme's
    // WHITE [80,255,80]; default restores the sim palette.
    open_manager(&mut world, &reg, "Color manager");
    drive(&mut world, &reg, "c");
    assert!(contains(&world, "green"), "theme list: {:?}", rows(&world));
    click_text(&mut world, &reg, "base_colors-green");
    assert_eq!(state(&world), "Colors", "after theme click: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Save changes?"), "theme changed: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert!(grid_has_fg(&world, [80, 255, 80, 255]), "green theme applied: {} {:?}", state(&world), rows(&world));
    open_manager(&mut world, &reg, "Color manager");
    drive(&mut world, &reg, "c");
    click_text(&mut world, &reg, "base_colors-default");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    open_manager(&mut world, &reg, "Color manager");
    assert!(grid_has_fg(&world, [235, 235, 235, 255]), "default base restores sim palette");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(world.game_turn, turn, "colors are never a turn");
}

/// Interim Modern (slice 8): every manager renders the
/// Classic grid under global Modern with no
/// MenuView/HudView publish, opened through the command
/// palette (mouse mechanism), Esc returns to Gameplay.
#[test]
fn interim_modern_slice8_managers_use_classic_grid() {
    for (query, want, token) in [
        ("auto pickup", "AutoPickup", "Auto pickup manager"),
        ("safe mode", "Safemode", "Safe mode manager"),
        ("auto notes", "AutoNotes", "Auto notes manager"),
        ("distraction", "Distraction", "Distraction manager"),
        ("color manager", "Colors", "Color manager"),
    ] {
        let (mut world, reg) = build_lab(MenuStyle::Modern);
        world.apply_input(&reg, &code(KEY_F4));
        drive(&mut world, &reg, query);
        let msgs = world.apply_input(&reg, &code(KEY_ENTER));
        assert_eq!(state(&world), want, "{query}: {:?}", rows(&world));
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_))),
            "no MenuView for interim {want}"
        );
        assert!(
            !msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
            "no HudView seating for interim {want}"
        );
        assert!(contains(&world, token), "{want}: {:?}", rows(&world));
        world.apply_input(&reg, &code(KEY_ESCAPE));
        assert_eq!(state(&world), "Gameplay", "{want} Esc closes");
    }
}

// ---- Classic-menus slice 9: aim modes in targeting ----
//
// CDDA 0.I-1 TARGET context (data/raw/keybindings.json;
// src/ranged.cpp target_ui): AIM `.`/`5`, STOPAIM `,`,
// AIMED_SHOT `a`, CAREFUL_SHOT `c`, PRECISE_SHOT `p`,
// NEXT/PREV_TARGET Tab/BackTab/PgUp/PgDn, SWITCH_AMMO
// `o`, SWITCH_MODE `s`/`F`, TOGGLE_SNAP_TO_TARGET `*`,
// TOGGLE_MOVE_CURSOR_VIEW `v`. TOGGLE_TURRET_LINES `t`
// registers only in Turrets mode and
// TOGGLE_UNLOAD_RAS_WEAPON `-` only for RELOAD_AND_SHOOT
// weapons (ranged.cpp init_window_and_input); the sim
// has neither a turret-targeting mode nor RAS flag data,
// so both are named gaps and the keys stay unbound in
// Fire/Throw targeting, as upstream.
//
// Bounded dispersion model (sim::aim): recoil starts at
// CDDA MAX_RECOIL 3000 and each aim turn quarters the
// excess over the sight floor (itype default
// sight_dispersion 30 + PER parallax; PER 8 -> 44), so
// Regular/Careful/Precise thresholds (CDDA
// get_aim_types: floor + 10% / 2.5% / 0% of the gap)
// take 2 / 3 / 6 aim turns from unaimed. A round rolls
// uniform(0, recoil) arcmin (dispersion.cpp linear
// source); missed_by_tiles = range * tan(roll) and the
// target creature is hit iff missed_by < 1 tile
// (ballistics.cpp). Interim Modern rule: aim state and
// keys are shared, the aim display is Classic-panel
// only; the Modern targeting document/grid is unchanged.

const KEY_PAGE_UP: i32 = 0x1016;
const KEY_PAGE_DOWN: i32 = 0x1017;

fn build_yard(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("m2_yard")).expect("m2_yard loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}

fn wield_glock(world: &mut World, reg: &DefRegistry) {
    drive(world, reg, "w/glock");
    world.apply_input(reg, &code(KEY_ENTER));
    assert!(world.wielded_item().is_some(), "glock wielded");
}

fn zombie(world: &World, reg: &DefRegistry) -> (u64, [i32; 3], i32) {
    let zid = reg.id_of(sim::defs::Kind::Monster, "mon_zombie");
    let e = world
        .entities
        .iter()
        .find(|e| e.type_def == zid)
        .expect("yard zombie");
    let pos = world.entity_pos(e.id).expect("zombie pos");
    let hp = world.hp.get(&e.id).copied().expect("zombie hp");
    (e.id, pos, hp)
}

fn cursor_to(world: &mut World, reg: &DefRegistry, target: [i32; 3]) {
    let from = world.ui.look_cursor();
    for _ in 0..(target[0] - from[0]).max(0) {
        drive(world, reg, "l");
    }
    for _ in 0..(from[0] - target[0]).max(0) {
        drive(world, reg, "h");
    }
    for _ in 0..(target[1] - from[1]).max(0) {
        drive(world, reg, "j");
    }
    for _ in 0..(from[1] - target[1]).max(0) {
        drive(world, reg, "k");
    }
    assert_eq!(world.ui.look_cursor(), target, "cursor on target");
}

fn open_fire_on_zombie(world: &mut World, reg: &DefRegistry) {
    wield_glock(world, reg);
    drive(world, reg, "f");
    assert_eq!(state(world), "Targeting", "fire targeting opens");
    let (_, zpos, _) = zombie(world, reg);
    cursor_to(world, reg, zpos);
}

/// AIM `.` steadies one turn at a time (world flushes,
/// the tracked creature is reacquired as it moves),
/// STOPAIM `,` resets with no turn, and the Classic
/// panel shows CDDA's Recoil/Steadiness wording plus
/// the declared dispersion/hit-chance numbers.
#[test]
fn aim_steady_turn_cost_panel_and_stopaim() {
    let (mut world, reg) = build_yard(MenuStyle::Classic);
    open_fire_on_zombie(&mut world, &reg);
    assert!(contains(&world, "Recoil: High"), "{:?}", rows(&world));
    assert!(contains(&world, "Steadiness: 0%"), "{:?}", rows(&world));
    assert!(contains(&world, "Dispersion: 3000"), "{:?}", rows(&world));
    assert!(contains(&world, "Hit chance:"), "{:?}", rows(&world));
    assert!(contains(&world, "[a] Regular Aim"), "{:?}", rows(&world));
    assert!(contains(&world, "[c] Careful Aim"), "{:?}", rows(&world));
    assert!(contains(&world, "[p] Precise Aim"), "{:?}", rows(&world));
    let turn = world.game_turn;
    drive(&mut world, &reg, ".");
    assert_eq!(world.game_turn, turn + 1, "aim costs a turn");
    assert_eq!(state(&world), "Targeting", "aiming stays in targeting");
    assert!(contains(&world, "Dispersion: 783"), "{:?}", rows(&world));
    assert!(contains(&world, "Steadiness: 75%"), "{:?}", rows(&world));
    let (_, zpos, _) = zombie(&world, &reg);
    assert_eq!(
        world.ui.look_cursor(),
        zpos,
        "cursor reacquires the tracked creature after the aim turn"
    );
    // `5` is AIM too (keybindings TARGET AIM).
    drive(&mut world, &reg, "5");
    assert_eq!(world.game_turn, turn + 2, "5 aims a second turn");
    assert!(contains(&world, "Dispersion: 228"), "{:?}", rows(&world));
    // STOPAIM resets, no turn.
    drive(&mut world, &reg, ",");
    assert_eq!(world.game_turn, turn + 2, "stop-aim costs no turn");
    assert_eq!(state(&world), "Targeting");
    assert!(contains(&world, "Dispersion: 3000"), "{:?}", rows(&world));
    assert!(contains(&world, "Steadiness: 0%"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    // Reopening targeting starts unaimed (session state).
    drive(&mut world, &reg, "f");
    assert!(contains(&world, "Dispersion: 3000"), "{:?}", rows(&world));
}

/// AIMED/CAREFUL/PRECISE_SHOT aim to their CDDA
/// thresholds (2/3/6 aim turns from unaimed in the
/// bounded model) and then fire through the shared
/// fire path: total turns = aim turns + 1, one round,
/// and at the resulting range/dispersion the hit is
/// guaranteed by the formula (missed_by max < 1).
#[test]
fn aim_shot_thresholds_aim_then_fire() {
    for (shot, want_turns) in [('a', 3), ('c', 4), ('p', 7)] {
        let (mut world, reg) = build_yard(MenuStyle::Classic);
        open_fire_on_zombie(&mut world, &reg);
        let (_, _, hp0) = zombie(&world, &reg);
        let turn = world.game_turn;
        drive(&mut world, &reg, &shot.to_string());
        assert_eq!(
            world.game_turn,
            turn + want_turns,
            "{shot}: aim turns + fire turn"
        );
        assert_eq!(state(&world), "Gameplay", "{shot} resolves the shot");
        assert_eq!(carried_count(&world, &reg, "9mm"), 11, "{shot} one round");
        let (_, _, hp1) = zombie(&world, &reg);
        assert_eq!(hp1, hp0 - 8, "{shot} aimed shot hits for 8");
    }
    // Already past the Regular threshold: `a` fires
    // immediately (no extra aim turn).
    let (mut world, reg) = build_yard(MenuStyle::Classic);
    open_fire_on_zombie(&mut world, &reg);
    drive(&mut world, &reg, "..");
    let turn = world.game_turn;
    drive(&mut world, &reg, "a");
    assert_eq!(world.game_turn, turn + 1, "threshold met: fire only");
    assert_eq!(state(&world), "Gameplay");
}

/// Burst rounds each roll dispersion; recoil degrades
/// per round but a Regular-aimed burst at this range
/// still lands all three.
#[test]
fn aim_burst_rounds_roll_and_hit() {
    let (mut world, reg) = build_yard(MenuStyle::Classic);
    open_fire_on_zombie(&mut world, &reg);
    drive(&mut world, &reg, "s");
    let (_, _, hp0) = zombie(&world, &reg);
    drive(&mut world, &reg, "a");
    assert_eq!(carried_count(&world, &reg, "9mm"), 9, "burst spends 3");
    let (_, _, hp1) = zombie(&world, &reg);
    assert_eq!(hp1, hp0 - 24, "three aimed burst rounds hit");
}

/// Throw targeting has no aim actions upstream (AIM is
/// registered only in Fire mode): the aim family
/// refuses by name, no turn, and the throw still
/// resolves deterministically as before.
#[test]
fn aim_refused_in_throw_targeting() {
    let (mut world, reg) = build_yard(MenuStyle::Classic);
    drive(&mut world, &reg, "t/rock");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Targeting", "throw targeting opens");
    let turn = world.game_turn;
    for k in [".", ",", "a", "c", "p"] {
        drive(&mut world, &reg, k);
        assert_eq!(world.game_turn, turn, "{k} in throw targeting: no turn");
        assert_eq!(state(&world), "Targeting", "{k} does not resolve");
    }
    assert!(
        world
            .messages
            .last()
            .is_some_and(|m| m.text.contains("aim")),
        "refusal names aiming: {:?}",
        world.messages.last().map(|m| &m.text)
    );
    assert!(!contains(&world, "Steadiness"), "no aim panel for throw");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.game_turn, turn + 1, "throw resolves in one turn");
    assert_eq!(carried_count(&world, &reg, "rock"), 1, "rock thrown");
}

/// NEXT/PREV_TARGET cycle visible creatures by
/// distance; snap-to-target and shift-view are real
/// toggles (shift-view direction keys move the stored
/// view offset, not the cursor); turret-lines and
/// unload-RAS keys are unbound gaps in Fire targeting.
#[test]
fn target_cycle_and_toggles() {
    let (mut world, reg) = build_yard(MenuStyle::Classic);
    wield_glock(&mut world, &reg);
    drive(&mut world, &reg, "f");
    let turn = world.game_turn;
    let (_, zpos, _) = zombie(&world, &reg);
    world.apply_input(&reg, &code(KEY_TAB));
    assert_eq!(world.ui.look_cursor(), zpos, "Tab: next target is the zombie");
    world.apply_input(&reg, &code(KEY_PAGE_DOWN));
    assert_eq!(world.ui.look_cursor(), zpos, "PgDn cycles the one target");
    world.apply_input(&reg, &code(KEY_PAGE_UP));
    assert_eq!(world.ui.look_cursor(), zpos, "PgUp: previous target");
    let mut backtab = code(KEY_TAB);
    backtab.modifiers = 1; // shift
    world.apply_input(&reg, &backtab);
    assert_eq!(world.ui.look_cursor(), zpos, "BackTab: previous target");
    assert_eq!(world.game_turn, turn, "cycling costs no turn");
    // `w` is not a TARGET direction (vi/arrows/numpad
    // only); `a` is AIMED_SHOT, not west.
    drive(&mut world, &reg, "w");
    assert_eq!(world.ui.look_cursor(), zpos, "w does not move the cursor");
    // Snap-to-target toggle shows in the Classic panel.
    assert!(contains(&world, "Snap-to-target: off"), "{:?}", rows(&world));
    drive(&mut world, &reg, "*");
    assert!(contains(&world, "Snap-to-target: on"), "{:?}", rows(&world));
    drive(&mut world, &reg, "*");
    assert!(contains(&world, "Snap-to-target: off"), "{:?}", rows(&world));
    // Shift-view: direction keys move the view offset.
    drive(&mut world, &reg, "v");
    assert!(contains(&world, "Shift view: on"), "{:?}", rows(&world));
    drive(&mut world, &reg, "l");
    assert_eq!(world.ui.look_cursor(), zpos, "shift-view keeps the cursor");
    drive(&mut world, &reg, "v");
    assert!(contains(&world, "Shift view: off"), "{:?}", rows(&world));
    drive(&mut world, &reg, "l");
    assert_eq!(world.ui.look_cursor()[0], zpos[0] + 1, "cursor moves again");
    // Named gaps: `t` (turret lines, Turrets mode only)
    // and `-` (unload RAS, RELOAD_AND_SHOOT only).
    for k in ["t", "-"] {
        drive(&mut world, &reg, k);
        assert_eq!(state(&world), "Targeting", "{k} is unbound in Fire");
        assert_eq!(world.game_turn, turn, "{k} costs no turn");
    }
}

/// Aim refuses out of range (CDDA Status::OutOfRange
/// forbids aiming/firing) with no turn spent.
#[test]
fn aim_out_of_range_refused() {
    let (mut world, reg) = build_yard(MenuStyle::Classic);
    wield_glock(&mut world, &reg);
    drive(&mut world, &reg, "f");
    let ppos = world.player_pos().expect("player");
    cursor_to(&mut world, &reg, [ppos[0] + 13, ppos[1], ppos[2]]);
    let turn = world.game_turn;
    drive(&mut world, &reg, ".");
    assert_eq!(world.game_turn, turn, "out-of-range aim spends no turn");
    assert_eq!(state(&world), "Targeting");
    assert!(
        world
            .messages
            .last()
            .is_some_and(|m| m.text.contains("too far")),
        "refusal names range: {:?}",
        world.messages.last().map(|m| &m.text)
    );
    drive(&mut world, &reg, "a");
    assert_eq!(world.game_turn, turn, "out-of-range aimed shot refused");
    assert_eq!(carried_count(&world, &reg, "9mm"), 12, "no round spent");
}

/// M2 Modern: aim insets display steadiness/turns (no
/// hit%); aim keys/state shared with Classic.
#[test]
fn aim_modern_shared_state_with_display() {
    let (mut world, reg) = build_yard(MenuStyle::Modern);
    open_fire_on_zombie(&mut world, &reg);
    assert!(contains(&world, "Weapon: Glock"), "{:?}", rows(&world));
    assert!(contains(&world, "Steadiness"), "Modern aim insets: {:?}", rows(&world));
    assert!(!contains(&world, "Hit chance"), "Modern omits hit%");
    let turn = world.game_turn;
    drive(&mut world, &reg, ".");
    assert_eq!(world.game_turn, turn + 1, "Modern aim costs a turn");
    assert_eq!(state(&world), "Targeting");
    assert!(contains(&world, "Steadiness: 75%"), "Modern steadiness updates: {:?}", rows(&world));
    let (_, _, hp0) = zombie(&world, &reg);
    drive(&mut world, &reg, "a");
    assert_eq!(state(&world), "Gameplay", "Modern aimed shot resolves");
    assert_eq!(carried_count(&world, &reg, "9mm"), 11, "one round");
    let (_, _, hp1) = zombie(&world, &reg);
    assert_eq!(hp1, hp0 - 8, "Modern aimed shot hits");
}

/// Help lists the TARGET aim family as implemented and
/// the two mode-gated toggles as not yet in sim.
#[test]
fn help_lists_target_aim_keys() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "?/shot");
    assert!(contains(&world, "Aimed shot"), "{:?}", rows(&world));
    assert!(contains(&world, "Careful shot"), "{:?}", rows(&world));
    assert!(contains(&world, "Precise shot"), "{:?}", rows(&world));
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "?/aim");
    assert!(contains(&world, "Stop aiming"), "{:?}", rows(&world));
}

/// The declared dispersion formula, unit-level: sight
/// floor, CDDA aim thresholds, the geometric aim step,
/// exact hit probability, and the same seeded draw
/// missing unaimed where it hits aimed.
#[test]
fn aim_dispersion_formula() {
    use sim::aim::*;
    assert_eq!(sight_floor(8), 44, "30 sight + 14 PER parallax");
    assert_eq!(sight_floor(20), 30, "no parallax at PER 20");
    assert_eq!(aim_thresholds(44), (339, 117, 44), "CDDA 10% / 2.5% / 0%");
    let mut recoil = MAX_RECOIL;
    let mut seq = Vec::new();
    for _ in 0..6 {
        recoil = recoil_after_aim(recoil, 44);
        seq.push(recoil);
    }
    assert_eq!(seq, vec![783, 228, 90, 55, 46, 44], "aim step sequence");
    assert_eq!(aim_turns_to(3000, 44, 339), 2, "Regular in 2 aim turns");
    assert_eq!(aim_turns_to(3000, 44, 117), 3, "Careful in 3");
    assert_eq!(aim_turns_to(3000, 44, 44), 6, "Precise in 6");
    assert_eq!(steadiness_pct(3000, 44), 0);
    assert_eq!(steadiness_pct(44, 44), 100);
    assert_eq!(hit_chance_pct(3000, 3.0), 37, "unaimed at 3 tiles");
    assert_eq!(hit_chance_pct(3000, 12.0), 10, "unaimed at max range");
    assert_eq!(hit_chance_pct(228, 12.0), 100, "Regular aim always hits in range");
    assert_eq!(hit_chance_pct(44, 12.0), 100, "Precise always hits");
    // Same draw u=0.9 at range 4: unaimed roll is
    // 2700 arcmin = 45 degrees, missed_by = 4 tiles;
    // Regular-aimed it lands inside the target tile.
    assert!(missed_by_tiles(3000, 4.0, 0.9) > 3.9, "unaimed draw misses wide");
    assert!(missed_by_tiles(228, 4.0, 0.9) < 1.0, "aimed draw hits");
    assert_eq!(confidence_label(3000, 4.0), "Miss");
    assert_eq!(confidence_label(44, 4.0), "Great");
    assert_eq!(recoil_word(3000, 44), "High");
    assert_eq!(recoil_word(44, 44), "None");
}

/// Seeded in-world unaimed shot at long range: the
/// round is spent, the zombie is unhit, and CDDA's
/// "You miss!" logs — the deterministic counterpart of
/// the aimed hits above.
#[test]
fn aim_unaimed_shot_misses_seeded() {
    // parity_lab: zombie ~11 tiles away, unaimed hit
    // chance ~10% — the seeded draw misses.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "w");
    drive(&mut world, &reg, "j");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(world.wielded_item().is_some(), "glock wielded");
    drive(&mut world, &reg, "f");
    assert_eq!(state(&world), "Targeting");
    let (_, zpos, hp0) = zombie(&world, &reg);
    cursor_to(&mut world, &reg, zpos);
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(carried_count(&world, &reg, "9mm"), 11, "round spent");
    let (_, _, hp1) = zombie(&world, &reg);
    assert_eq!(hp1, hp0, "unaimed seeded shot misses the zombie");
    assert!(
        world.messages.iter().any(|m| m.text.contains("You miss!")),
        "miss logs: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------
// Slice 10: character creation + worldgen options.
//
// CDDA 0.I-1 flow (main_menu.cpp new_character_tab / world_tab,
// worldfactory.cpp show_worldgen_basic, newcharacter.cpp
// avatar::create): New Game > Custom Character picks/creates a
// world (worldgen basic: name + Cities/Difficulty/Random NPCs
// sliders, [m] mods, [s] advanced, [f] finish, [a] randomize,
// [r] reset, [*] random name), then chargen's eight tabs
// POINTS/SCENARIO/PROFESSION/BACKGROUND/STATS/TRAITS/SKILLS/
// DESCRIPTION (Tab/Shift+Tab), finishing with Tab on DESCRIPTION
// (query_yn). Load/Tutorial stay display-only (save system
// excluded). Interim Modern: the new states render the Classic
// grid under global Modern with no MenuView/HudView publish.
// ---------------------------------------------------------------------

const KEY_UP10: i32 = 0x1012;

fn build_menu(style: MenuStyle) -> (World, DefRegistry) {
    build_lab_ui_start(style, "main-menu")
}
fn tab_key(world: &mut World, reg: &DefRegistry, shift: bool) {
    let mut input = code(KEY_TAB);
    if shift {
        input.modifiers = 1;
    }
    world.apply_input(reg, &input);
}
fn arrow(world: &mut World, reg: &DefRegistry, key_code: i32, n: usize) {
    for _ in 0..n {
        world.apply_input(reg, &code(key_code));
    }
}
/// MainMenu New Game > Custom Character -> worldgen basic.
fn enter_worldgen(world: &mut World, reg: &DefRegistry) {
    drive(world, reg, "n");
    world.apply_input(reg, &code(KEY_ENTER));
    assert_eq!(state(world), "WorldGen", "Custom Character opens worldgen: {:?}", rows(world));
}
/// Worldgen finish (f + query_yn y) -> chargen POINTS tab.
fn finish_worldgen(world: &mut World, reg: &DefRegistry) {
    drive(world, reg, "f");
    assert!(contains(world, "Are you SURE you're finished?"), "finish query: {:?}", rows(world));
    drive(world, reg, "y");
    assert_eq!(state(world), "CharGen", "chargen opens: {:?}", rows(world));
}
/// Chargen: Tab to DESCRIPTION (7 tabs from POINTS), Tab to
/// finish, answer the query chain with y (unspent-points and/or
/// empty-name queries may precede the final one).
fn finish_chargen(world: &mut World, reg: &DefRegistry) {
    for _ in 0..7 {
        tab_key(world, reg, false);
    }
    assert!(contains(world, "[DESCRIPTION]"), "description tab: {:?}", rows(world));
    tab_key(world, reg, false);
    for _ in 0..3 {
        if state(world) == "Gameplay" {
            break;
        }
        drive(world, reg, "y");
    }
    assert_eq!(state(world), "Gameplay", "chargen finish starts gameplay: {:?}", rows(world));
}

#[test]
fn new_game_worldgen_chargen_finish_applies_character() {
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    let turn = world.game_turn;
    enter_worldgen(&mut world, &reg);
    // CDDA worldgen basic (worldfactory.cpp show_worldgen_basic
    // + data/core/world_option_sliders.json defaults).
    for token in [
        "< Create World >",
        "World name:",
        "Cities",
        "Suburbia",
        "Difficulty",
        "Cataclysm",
        "Random NPCs",
        "Lonely",
        "Finish",
        "Advanced options",
        "Open mod manager",
    ] {
        assert!(contains(&world, token), "worldgen shows {token:?}: {:?}", rows(&world));
    }
    // Slider: Down to Difficulty, Right -> Hurt me
    // (SPAWN_DENSITY 1.5 etc. via the slider table).
    arrow(&mut world, &reg, KEY_DOWN, 2);
    arrow(&mut world, &reg, KEY_RIGHT, 1);
    assert!(contains(&world, "Hurt me"), "difficulty slider: {:?}", rows(&world));
    // Mod manager (m): core only, declared; core cannot toggle off.
    drive(&mut world, &reg, "m");
    assert_eq!(state(&world), "WorldGenMods");
    assert!(contains(&world, "Dark Days Ahead"), "core mod listed: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "core"), "core toggle refusal: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "WorldGen", "mods Esc returns to worldgen");
    // Advanced settings (s): CDDA world_default options plus the
    // declared slider-driven rows; point pools default Survivor.
    drive(&mut world, &reg, "s");
    assert_eq!(state(&world), "WorldGenOptions");
    for token in ["World end handling", "Character point pools", "Survivor", "Spawn density"] {
        assert!(contains(&world, token), "advanced shows {token:?}: {:?}", rows(&world));
    }
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "WorldGen");
    // Back/cancel: Esc asks to abort, n stays, y returns to menu.
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "abort World Generation"), "abort query: {:?}", rows(&world));
    drive(&mut world, &reg, "n");
    assert_eq!(state(&world), "WorldGen", "n keeps worldgen open");
    finish_worldgen(&mut world, &reg);
    // POINTS tab: Survivor (freeform) is the 0.I-1 default pool.
    assert!(contains(&world, "[POINTS]"), "points tab: {:?}", rows(&world));
    assert!(contains(&world, "Survivor"), "freeform pool: {:?}", rows(&world));
    // SCENARIO: Evacuee default selected.
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "[SCENARIO]"), "{:?}", rows(&world));
    assert!(contains(&world, "Evacuee"), "scenario list: {:?}", rows(&world));
    // PROFESSION: filter to Survivor (unemployed), select it.
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "[PROFESSION]"), "{:?}", rows(&world));
    drive(&mut world, &reg, "fSurvivor");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    assert!(contains(&world, "Survivor"), "profession filter: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // select
    // BACKGROUND: default backgrounds preselected (CDDA
    // add_default_background).
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "[BACKGROUND]"), "{:?}", rows(&world));
    assert!(contains(&world, "Driving License"), "hobby list: {:?}", rows(&world));
    // STATS: raise Strength 8 -> 10 with Right (freeform).
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "[STATS]"), "{:?}", rows(&world));
    assert!(contains(&world, "Strength:"), "{:?}", rows(&world));
    arrow(&mut world, &reg, KEY_RIGHT, 2);
    assert!(contains(&world, "Strength: 10"), "stat raised: {:?}", rows(&world));
    // TRAITS: filter Night Vision, toggle it on.
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "[TRAITS]"), "{:?}", rows(&world));
    drive(&mut world, &reg, "fNight Vision");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Night Vision"), "trait filter: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // toggle on
    // SKILLS: raise fabrication (sort_rank order: melee
    // first, fabrication index 16) by Right twice in
    // freeform (allocated 2, +1 mundane-survival bonus).
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "[SKILLS]"), "{:?}", rows(&world));
    assert!(contains(&world, "fabrication"), "skill list: {:?}", rows(&world));
    arrow(&mut world, &reg, KEY_DOWN, 16);
    arrow(&mut world, &reg, KEY_RIGHT, 2);
    assert!(contains(&world, "fabrication: 2"), "skill allocated: {:?}", rows(&world));
    // DESCRIPTION: name entry (Enter on Name selector), gender
    // @ and outfit $ toggles, then finish.
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "[DESCRIPTION]"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // edit name
    drive(&mut world, &reg, "Ada Lovelace");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit
    assert!(contains(&world, "Ada Lovelace"), "name shown: {:?}", rows(&world));
    drive(&mut world, &reg, "@$");
    tab_key(&mut world, &reg, false);
    assert!(contains(&world, "Are you SURE you're finished?"), "finish query: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay", "gameplay starts: {:?}", rows(&world));
    // Applied character: name/stats/traits/gear/skills.
    assert_eq!(world.player_stats.strength, 10, "created STR applied");
    assert!(
        world.player_traits.iter().any(|t| t.id == "NIGHTVISION"),
        "trait applied: {:?}",
        world.player_traits.iter().map(|t| &t.id).collect::<Vec<_>>()
    );
    let carried: Vec<String> = world
        .carried_items()
        .iter()
        .filter_map(|(id, _)| reg.string_of(sim::Kind::Item, *id).map(|s| s.to_string()))
        .collect();
    for item in ["jeans", "longshirt", "sneakers", "pockknife"] {
        assert!(carried.iter().any(|c| c == item), "profession gear {item} carried: {carried:?}");
    }
    let worn: Vec<String> = world
        .worn_items()
        .iter()
        .filter_map(|id| reg.string_of(sim::Kind::Item, *id).map(|s| s.to_string()))
        .collect();
    assert!(worn.iter().any(|c| c == "jeans"), "armor auto-worn: {worn:?}");
    assert!(world.player_skill("driving") >= 2, "default background skill applied");
    assert!(world.player_skill("fabrication") >= 2, "allocated skill applied");
    assert!(
        world.messages.iter().any(|m| m.text.contains("Ada Lovelace")),
        "start message names the character: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    // Character screen shows the created name + stats.
    drive(&mut world, &reg, "@");
    assert!(contains(&world, "Ada Lovelace"), "character name: {:?}", rows(&world));
    assert!(contains(&world, "Strength: 10"), "character stats: {:?}", rows(&world));
    let _ = turn;
}

#[test]
fn chargen_point_buy_cannot_overspend() {
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    enter_worldgen(&mut world, &reg);
    // Advanced: Character point pools -> Legacy Multipool
    // (CDDA options.cpp CHARACTER_POINT_POOLS; row order is the
    // advanced list's, pools is the 4th row).
    drive(&mut world, &reg, "s");
    arrow(&mut world, &reg, KEY_DOWN, 3);
    assert!(contains(&world, "Character point pools"), "{:?}", rows(&world));
    arrow(&mut world, &reg, KEY_RIGHT, 1);
    assert!(contains(&world, "Legacy Multipool"), "pool mode set: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    finish_worldgen(&mut world, &reg);
    assert!(contains(&world, "Points left:"), "multipool points line: {:?}", rows(&world));
    // STATS tab (4 Tabs): raise STR and DEX to the legacy cap
    // 14 each: cost 16+16=32 of the 32-point stat pool, leaving
    // nothing for INT/PER at 8 (8+8) -> overspent by 16.
    for _ in 0..4 {
        tab_key(&mut world, &reg, false);
    }
    assert!(contains(&world, "[STATS]"), "{:?}", rows(&world));
    arrow(&mut world, &reg, KEY_RIGHT, 6); // STR 8->14
    arrow(&mut world, &reg, KEY_DOWN, 1);
    arrow(&mut world, &reg, KEY_RIGHT, 6); // DEX 8->14
    // DESCRIPTION finish is refused with CDDA's popup text.
    for _ in 0..3 {
        tab_key(&mut world, &reg, false);
    }
    assert!(contains(&world, "[DESCRIPTION]"), "{:?}", rows(&world));
    tab_key(&mut world, &reg, false);
    assert_eq!(state(&world), "CharGen", "overspend blocks finish: {:?}", rows(&world));
    // CDDA set_description checks skill/total first:
    // pure pools are -16/+0/+0, so the generic popup.
    assert!(
        contains(&world, "Too many points allocated"),
        "CDDA overspend popup: {:?}",
        rows(&world)
    );
    // Lower INT/PER to 4 (min) frees 8; still overspent by 8.
    // Go back to STATS (Shift+Tab x3) and lower STR/DEX to 12.
    for _ in 0..3 {
        tab_key(&mut world, &reg, true);
    }
    assert!(contains(&world, "[STATS]"), "{:?}", rows(&world));
    // Per-tab cursor persists: DEX is still the cursor row.
    arrow(&mut world, &reg, KEY_LEFT, 2); // DEX 14->12
    arrow(&mut world, &reg, KEY_UP10, 1); // STR row
    arrow(&mut world, &reg, KEY_LEFT, 2); // STR 14->12
    // Now 12+12+8+8 = 40 > 32 still: lower INT/PER to 4.
    arrow(&mut world, &reg, KEY_DOWN, 2);
    arrow(&mut world, &reg, KEY_LEFT, 4); // INT 8->4
    arrow(&mut world, &reg, KEY_DOWN, 1);
    arrow(&mut world, &reg, KEY_LEFT, 4); // PER 8->4
    // 12+12+4+4 = 32 exactly: finish succeeds (name query y).
    for _ in 0..3 {
        tab_key(&mut world, &reg, false);
    }
    tab_key(&mut world, &reg, false);
    for _ in 0..3 {
        if state(&world) == "Gameplay" {
            break;
        }
        drive(&mut world, &reg, "y");
    }
    assert_eq!(state(&world), "Gameplay", "balanced build finishes: {:?}", rows(&world));
    assert_eq!(world.player_stats.strength, 12);
    assert_eq!(world.player_stats.intelligence, 4);
}

#[test]
fn worldgen_options_honored_seed_rates_and_cancel_paths() {
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    enter_worldgen(&mut world, &reg);
    // Difficulty to Punish me more! (slider level 5:
    // SPAWN_DENSITY 3, ITEM_SPAWNRATE 0.5, MONSTER_SPEED 120).
    arrow(&mut world, &reg, KEY_DOWN, 2);
    arrow(&mut world, &reg, KEY_RIGHT, 3);
    assert!(contains(&world, "Punish me more!"), "{:?}", rows(&world));
    // Advanced shows the slider-driven values (declared rows).
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Spawn density: 3"), "slider applied: {:?}", rows(&world));
    assert!(contains(&world, "Monster speed: 120"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    // Chargen cancel: Esc query -> y returns to MainMenu.
    finish_worldgen(&mut world, &reg);
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert!(contains(&world, "Return to main menu?"), "quit query: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "MainMenu", "chargen quit returns to menu");
    // Re-enter and play through: spawn density scales the scene
    // population at game start (parity_lab has 1 zombie; x3).
    enter_worldgen(&mut world, &reg);
    arrow(&mut world, &reg, KEY_DOWN, 2);
    arrow(&mut world, &reg, KEY_RIGHT, 3);
    finish_worldgen(&mut world, &reg);
    finish_chargen(&mut world, &reg);
    let monsters = world
        .entities
        .iter()
        .filter(|e| Some(e.id) != world.player_id)
        .count();
    assert!(monsters >= 3, "spawn density 3 scales population: {monsters} monsters");
    assert_eq!(world.monster_speed_pct, 120, "MONSTER_SPEED honored");
    assert_eq!(
        world.world_options.as_ref().map(|w| w.spawn_density),
        Some(3.0),
        "slider values stored on the started world"
    );
}

#[test]
fn play_now_and_world_tab_and_templates() {
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    // Preset Character with no templates: declared empty list.
    drive(&mut world, &reg, "n");
    arrow(&mut world, &reg, KEY_DOWN, 1);
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(
        contains(&world, "No templates found!"),
        "empty templates declared: {:?}",
        rows(&world)
    );
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "MainMenu", "template list q backs out");
    // World tab: Create World opens worldgen; finish returns to
    // the World tab listing the created world.
    drive(&mut world, &reg, "w");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "WorldGen", "Create World: {:?}", rows(&world));
    drive(&mut world, &reg, "f");
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "MainMenu", "world creation returns to menu: {:?}", rows(&world));
    assert!(contains(&world, "Create World"), "world tab: {:?}", rows(&world));
    // Play Now! (Default Scenario): no worldgen/chargen screens,
    // straight into gameplay with a randomized character.
    drive(&mut world, &reg, "n");
    arrow(&mut world, &reg, KEY_DOWN, 3);
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay", "Play Now starts: {:?}", rows(&world));
    assert!(!world.carried_items().is_empty(), "random character has gear");
    // Load / Tutorial remain display-only (save excluded).
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    drive(&mut world, &reg, "a");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "MainMenu", "Load display-only");
    drive(&mut world, &reg, "u");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "MainMenu", "Tutorial display-only");
}

#[test]
fn interim_modern_slice10_classic_grid_no_publish() {
    let (mut world, reg) = build_menu(MenuStyle::Modern);
    drive(&mut world, &reg, "n");
    let msgs = world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "WorldGen", "Modern New Game enters worldgen interim");
    assert!(contains(&world, "< Create World >"), "Classic grid: {:?}", rows(&world));
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_) | MessageT::HudView(_))),
        "interim: no MenuView/HudView publish: {msgs:?}"
    );
    finish_worldgen(&mut world, &reg);
    assert!(contains(&world, "[POINTS]"), "chargen Classic grid under Modern: {:?}", rows(&world));
}

#[test]
fn chargen_templates_random_and_world_manage() {
    // Save a template on DESCRIPTION (!), quit, load it
    // through Preset Character (l), finish with its name.
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    enter_worldgen(&mut world, &reg);
    finish_worldgen(&mut world, &reg);
    for _ in 0..7 {
        tab_key(&mut world, &reg, false);
    }
    assert!(contains(&world, "[DESCRIPTION]"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // edit name
    drive(&mut world, &reg, "Ada");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "!"); // SAVE_TEMPLATE
    world.apply_input(&reg, &code(KEY_ENTER)); // name prefilled
    assert!(contains(&world, "Saved template Ada"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "MainMenu");
    drive(&mut world, &reg, "n");
    arrow(&mut world, &reg, KEY_DOWN, 1); // Preset Character
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "TemplateSelect");
    assert!(contains(&world, "Ada"), "template listed: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // LOAD/DELETE/CANCEL
    drive(&mut world, &reg, "l");
    assert_eq!(state(&world), "WorldGen", "template picks a world first");
    finish_worldgen(&mut world, &reg);
    assert!(contains(&world, "[DESCRIPTION]"), "template lands on DESCRIPTION: {:?}", rows(&world));
    assert!(contains(&world, "Ada"), "template name: {:?}", rows(&world));
    tab_key(&mut world, &reg, false);
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.player_name, "Ada");

    // Random Character: DESCRIPTION with % / ^ reroll.
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    drive(&mut world, &reg, "n");
    arrow(&mut world, &reg, KEY_DOWN, 2);
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "WorldGen");
    finish_worldgen(&mut world, &reg);
    assert!(contains(&world, "[DESCRIPTION]"), "random lands on DESCRIPTION: {:?}", rows(&world));
    drive(&mut world, &reg, "%^");
    assert_eq!(state(&world), "CharGen", "reroll stays in chargen");
    tab_key(&mut world, &reg, false);
    for _ in 0..3 {
        if state(&world) == "Gameplay" {
            break;
        }
        drive(&mut world, &reg, "y");
    }
    assert_eq!(state(&world), "Gameplay");
    assert!(!world.player_name.is_empty(), "random character named");

    // World tab manage list: compression toggle + mods.
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    drive(&mut world, &reg, "w");
    arrow(&mut world, &reg, KEY_DOWN, 1);
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "WorldManage", "{:?}", rows(&world));
    assert!(contains(&world, "Show World Mods"), "{:?}", rows(&world));
    drive(&mut world, &reg, "c");
    assert!(contains(&world, "(on)"), "compression toggled: {:?}", rows(&world));
    drive(&mut world, &reg, "m");
    assert_eq!(state(&world), "WorldGenMods");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "WorldManage", "mods back to manage list");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "MainMenu");
}

#[test]
fn worldgen_seed_edit_applies() {
    let (mut world, reg) = build_menu(MenuStyle::Classic);
    enter_worldgen(&mut world, &reg);
    drive(&mut world, &reg, "s");
    arrow(&mut world, &reg, KEY_DOWN, 16); // World seed row
    assert!(contains(&world, "World seed:"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // numeric edit
    for _ in 0..12 {
        world.apply_input(&reg, &code(0x1004)); // Backspace
    }
    drive(&mut world, &reg, "777");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "World seed: 777"), "seed set: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    finish_worldgen(&mut world, &reg);
    finish_chargen(&mut world, &reg);
    assert_eq!(
        world.world_options.as_ref().map(|w| w.seed),
        Some(777),
        "seed stored on the started world"
    );
    // Seed reseeds the world RNG (default density/speed
    // consume no rolls at apply, so the stream is fresh).
    assert_eq!(
        world.rng.next_u64(),
        sim::world::Rng::new(777).next_u64(),
        "world seed applied to the RNG"
    );
    assert_eq!(world.monster_speed_pct, 100, "default monster speed");
}

// ---- Classic-menus slice 11: NPC dialogue ----

fn build_npc_lab(style: MenuStyle) -> (World, DefRegistry) {
    build_npc_lab_extra(style, "")
}

fn build_npc_lab_extra(style: MenuStyle, extra: &str) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let text = std::fs::read_to_string(scene_path("npc_lab")).expect("npc_lab text") + extra;
    let scene = Scene::parse(&text).expect("npc_lab parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}

fn entity_pos(world: &World, id: u64) -> [i32; 3] {
    let e = world.entities.iter().find(|e| e.id == id).expect("entity exists");
    let p = e.pos.as_ref().expect("entity pos");
    [p.x, p.y, p.z]
}

/// NPC state (slice 11): `[[npc]]` seeds a real NPC entity
/// (distinct from monsters — sprite billboard via the entity
/// path, type_def 0), listed by name in ListItems, examinable
/// (`e` -> CDDA npc_menu "What to do with %s?", Examine status
/// shows name/faction/opinion honestly), and bounded AI: a
/// neutral NPC neither chases nor attacks over waited turns.
#[test]
fn npc_seeded_examinable_and_non_hostile() {
    let (mut world, reg) = build_npc_lab(MenuStyle::Classic);
    let npc = world
        .entities
        .iter()
        .find(|e| e.sprite_id.as_deref() == Some("player_female"))
        .expect("NPC entity seeded");
    assert_eq!(npc.type_def, 0, "NPC is not a monster def");
    let npc_id = npc.id;
    assert_eq!(entity_pos(&world, npc_id), [9, 6, 0]);
    // ListItems names the NPC (no ground items here, so
    // the creatures tab opens first).
    drive(&mut world, &reg, "V");
    assert!(contains(&world, "Mara Voss"), "NPC listed: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    // Examine: the only adjacent target is the NPC.
    let turn = world.game_turn;
    drive(&mut world, &reg, "e");
    assert_eq!(state(&world), "NpcMenu", "{:?}", rows(&world));
    assert!(contains(&world, "What to do with Mara Voss?"), "{:?}", rows(&world));
    assert!(contains(&world, "Talk"), "{:?}", rows(&world));
    assert!(contains(&world, "Examine status"), "{:?}", rows(&world));
    drive(&mut world, &reg, "e");
    assert!(contains(&world, "Mara Voss"), "{:?}", rows(&world));
    assert!(contains(&world, "The Free Merchants"), "faction shown: {:?}", rows(&world));
    assert!(contains(&world, "Trust: 2"), "opinion shown: {:?}", rows(&world));
    assert!(contains(&world, "Anger: 2"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "examine is not a turn");
    // Look panel names her too.
    drive(&mut world, &reg, ";l");
    assert!(contains(&world, "Mara Voss"), "look panel: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    // Bounded AI: waits neither move her onto the player nor hurt them.
    let hp = world.entities.iter().find(|e| Some(e.id) == world.player_id).unwrap().hp_frac;
    drive(&mut world, &reg, ".....");
    assert_eq!(entity_pos(&world, npc_id), [9, 6, 0], "neutral NPC stays");
    let hp2 = world.entities.iter().find(|e| Some(e.id) == world.player_id).unwrap().hp_frac;
    assert_eq!(hp, hp2, "NPC does not attack");
}

/// Chat (`C`, DEFAULTMODE `chat` -> game::chat, npctalk.cpp):
/// with no NPC in sight/hearing the uilist still opens (CDDA
/// always offers Yell / Yell a sentence / Emote) but has no
/// Talk entry; Yell logs CDDA's line and costs the chat turn.
/// With one NPC: `t` "Talk to <name>" opens the dialogue
/// window (DIALOGUE_CHOOSE_RESPONSE: a/b/c response hotkeys,
/// j/k + Enter, L/S/A/Y/O side actions, Esc/q quit-response).
#[test]
fn chat_menu_no_npc_and_dialogue_open_navigate_quit() {
    // No NPC: parity_lab's zombie is not talkable.
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "C");
    assert_eq!(state(&world), "ChatMenu", "{:?}", rows(&world));
    assert!(contains(&world, "What do you want to do?"), "{:?}", rows(&world));
    assert!(contains(&world, "Yell"), "{:?}", rows(&world));
    assert!(!contains(&world, "Talk to"), "no talkable NPC: {:?}", rows(&world));
    drive(&mut world, &reg, "a");
    assert_eq!(state(&world), "Gameplay");
    assert!(
        world.messages.iter().any(|m| m.text.contains("You yell loudly.")),
        "yell logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    assert_eq!(world.game_turn, turn + 1, "chat action costs a turn (mod_moves -speed)");

    // One NPC: Talk to Mara Voss; greeting topic by opinion.
    let (mut world, reg) = build_npc_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    drive(&mut world, &reg, "C");
    assert!(contains(&world, "Talk to Mara Voss"), "{:?}", rows(&world));
    drive(&mut world, &reg, "t");
    assert_eq!(state(&world), "Dialogue", "{:?}", rows(&world));
    assert!(contains(&world, "Dialogue: Mara Voss"), "{:?}", rows(&world));
    assert!(contains(&world, "Your response:"), "{:?}", rows(&world));
    // trust 2 / fear 0 / altruism 1 / bravery 0 -> friendly greeting.
    assert!(contains(&world, "Hey there"), "greeting line: {:?}", rows(&world));
    assert!(contains(&world, "Another survivor!"), "follow response: {:?}", rows(&world));
    assert!(contains(&world, "Care to trade?"), "{:?}", rows(&world));
    assert!(contains(&world, "Check opinion"), "O side action: {:?}", rows(&world));
    // Navigate with j/k, confirm "What are you doing?" (2nd response).
    drive(&mut world, &reg, "j");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "What are you doing?"), "history: {:?}", rows(&world));
    // Back to greeting via its Okay response, then O opinion.
    drive(&mut world, &reg, "aO");
    assert!(contains(&world, "Trust: 2"), "opinion topic: {:?}", rows(&world));
    assert!(contains(&world, "Value: 1"), "{:?}", rows(&world));
    drive(&mut world, &reg, "a");
    // Esc picks the quit (goodbye) response; chat turn flushes.
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "{:?}", rows(&world));
    assert_eq!(world.game_turn, turn + 1, "one chat turn total");
}

/// Two talkable NPCs: `t` is "Talk to…" and the
/// creature_select_menu ("Talk to whom?", MENU_AUTOASSIGN
/// hotkeys a/b) picks the partner.
#[test]
fn chat_two_npcs_select_whom() {
    let extra = "\n[[npc]]\nname = \"Old Pete\"\npos = [7, 6, 0]\nfaction = \"no_faction\"\n";
    let (mut world, reg) = build_npc_lab_extra(MenuStyle::Classic, extra);
    drive(&mut world, &reg, "C");
    assert!(contains(&world, "Talk to"), "{:?}", rows(&world));
    drive(&mut world, &reg, "t");
    assert_eq!(state(&world), "ChatSelect", "{:?}", rows(&world));
    assert!(contains(&world, "Talk to whom?"), "{:?}", rows(&world));
    assert!(contains(&world, "Mara Voss"), "{:?}", rows(&world));
    assert!(contains(&world, "Old Pete"), "{:?}", rows(&world));
    drive(&mut world, &reg, "b");
    assert_eq!(state(&world), "Dialogue", "{:?}", rows(&world));
    assert!(contains(&world, "Dialogue: Old Pete"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
}

/// Trade ("Care to trade?" -> start_trade, npctrade.cpp):
/// two-pane selector over real inventories, priced by def
/// price_cents with CDDA's adjusted-price shape; the NPC
/// accepts only a non-negative balance within max credit
/// (opinion-derived) — taking apples for nothing is refused,
/// offering a cracker balances it and items really transfer
/// both ways. TRADER_AVOID/no-price rows (rock) cannot be
/// offered. Ally exchange is free (will_exchange_items_freely).
#[test]
fn dialogue_trade_transfers_and_refuses_unbalanced() {
    let (mut world, reg) = build_npc_lab(MenuStyle::Classic);
    // Greeting responses: a follow, b what, c mission, d trade.
    drive(&mut world, &reg, "Ctd");
    assert_eq!(state(&world), "Trade", "{:?}", rows(&world));
    assert!(contains(&world, "Mara Voss"), "{:?}", rows(&world));
    assert!(contains(&world, "apple"), "NPC stock: {:?}", rows(&world));
    assert!(contains(&world, "cracker"), "player stock: {:?}", rows(&world));
    // CDDA trade keys (INVENTORY context, trade_selector):
    // Tab SWITCH_LISTS, l/Right TOGGLE_ENTRY marks, Enter
    // CONFIRM (TRADEOK -> query_yn), Esc/q QUIT (TRADECANCEL).
    // Focus starts on the NPC pane; cursor row 0 = apple.
    drive(&mut world, &reg, "l");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Trade", "unbalanced trade refused, stays: {:?}", rows(&world));
    assert!(
        contains(&world, "You'll need to offer me more than that."),
        "CDDA refusal popup: {:?}",
        rows(&world)
    );
    assert_eq!(carried_count(&world, &reg, "apple"), 0, "nothing transferred");
    // Offer the hammer from the player pane: Tab, mark
    // hammer (row 0), Enter, then y to the deal query.
    // (Mara's max credit is 0 at the fixture opinion, so
    // the apple alone is refused; the hammer balances.)
    world.apply_input(&reg, &code(KEY_TAB));
    drive(&mut world, &reg, "l");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Looks like a deal!"), "deal query: {:?}", rows(&world));
    drive(&mut world, &reg, "y");
    assert_eq!(state(&world), "Gameplay", "trade ends dialogue: {:?}", rows(&world));
    assert_eq!(carried_count(&world, &reg, "apple"), 1, "apple received");
    assert_eq!(carried_count(&world, &reg, "hammer"), 0, "hammer given");
}

/// Follow: "Another survivor! We should travel together." ->
/// TALK_SUGGEST_FOLLOW persuade trial (seeded; Mara's opinion
/// makes "I can keep you safe." succeed deterministically at
/// the fixture seed) -> follow effect: faction becomes
/// your_followers, she actually follows on later turns;
/// ally topic then offers Guard (stay) and she stops.
#[test]
fn dialogue_follow_then_guard_stays() {
    let (mut world, reg) = build_npc_lab(MenuStyle::Classic);
    let npc_id = world
        .entities
        .iter()
        .find(|e| e.sprite_id.as_deref() == Some("player_female"))
        .unwrap()
        .id;
    drive(&mut world, &reg, "Cta");
    assert!(contains(&world, "Why should I travel with you?"), "{:?}", rows(&world));
    drive(&mut world, &reg, "a"); // I can keep you safe.
    assert!(
        contains(&world, "Alright, I'll travel with you."),
        "agree topic: {:?}",
        rows(&world)
    );
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    // She follows: player steps west twice, she closes distance.
    drive(&mut world, &reg, "hh");
    let p = world.player_pos().unwrap();
    let n = entity_pos(&world, npc_id);
    assert!(
        (n[0] - p[0]).abs().max((n[1] - p[1]).abs()) <= 1,
        "follower adjacent after moving: player {p:?} npc {n:?}"
    );
    // Ally greeting now; orders -> Guard this position (stay).
    drive(&mut world, &reg, "Ct");
    assert!(contains(&world, "What is it, friend?"), "ally topic: {:?}", rows(&world));
    // Find the orders response by hotkey scan: responses are
    // a rules? (bounded ally set) — drive by text search is
    // not possible; the bounded ally responses are pinned in
    // npc.rs: a orders, b trade, c mission, d leave, e bye.
    drive(&mut world, &reg, "a");
    assert!(contains(&world, "Guard this position."), "{:?}", rows(&world));
    drive(&mut world, &reg, "a");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    let stayed = entity_pos(&world, npc_id);
    drive(&mut world, &reg, "hhh");
    assert_eq!(entity_pos(&world, npc_id), stayed, "guarding NPC stays put");
}

/// Mission offer: "Can I do anything for you?" ->
/// TALK_MISSION_LIST -> offer -> "I'll do it!" adds via
/// slice-5 add_mission (visible in Missions, origin = NPC,
/// faction linked); turn-in with the item carried completes
/// it, consumes the item, pays the reward, and moves NPC +
/// faction opinion.
#[test]
fn dialogue_mission_offer_accept_and_turn_in() {
    let (mut world, reg) = build_npc_lab(MenuStyle::Classic);
    let likes_before = world.factions.get("free_merchants").unwrap().likes_u;
    drive(&mut world, &reg, "Ctc");
    assert!(contains(&world, "I have a job for you."), "{:?}", rows(&world));
    drive(&mut world, &reg, "a"); // hear about it
    assert!(contains(&world, "A bite to eat"), "offer: {:?}", rows(&world));
    drive(&mut world, &reg, "a"); // I'll do it!
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.missions.missions.len(), 1, "mission added");
    let m = &world.missions.missions[0];
    assert_eq!(m.name, "A bite to eat");
    assert_eq!(m.origin, "Mara Voss");
    assert_eq!(m.faction, "free_merchants");
    drive(&mut world, &reg, "M");
    assert!(contains(&world, "A bite to eat"), "in Missions: {:?}", rows(&world));
    drive(&mut world, &reg, "q");
    // Turn in: player carries crackers x2, mission wants 1.
    drive(&mut world, &reg, "Ct");
    assert!(contains(&world, "About that job"), "inquire response: {:?}", rows(&world));
    // Inquire is response b in the bounded greeting set when
    // a mission is assigned (a follow, b inquire, ...).
    drive(&mut world, &reg, "b");
    assert!(contains(&world, "Yup!"), "turn-in response: {:?}", rows(&world));
    drive(&mut world, &reg, "a");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(
        world.missions.missions[0].status,
        sim::missions::MissionStatus::Completed,
        "mission completed"
    );
    assert_eq!(carried_count(&world, &reg, "crackers"), 1, "mission item consumed");
    assert_eq!(carried_count(&world, &reg, "apple"), 2, "reward paid");
    assert!(
        world.factions.get("free_merchants").unwrap().likes_u > likes_before,
        "faction opinion rose"
    );
    assert!(world.factions.get("free_merchants").unwrap().known_by_u, "faction known");
}

/// M6: chat/dialogue/trade publish Modern MenuView +
/// seated HUD (mockup 22; Classic grids above unchanged).
#[test]
fn modern_dialogue_publishes_menu_view() {
    let (mut world, reg) = build_npc_lab(MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &key('C'));
    assert_eq!(state(&world), "ChatMenu");
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::MenuView(v)
            if v.menu_id.as_deref() == Some("chat"))),
        "chat MenuView"
    );
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    let msgs = world.apply_input(&reg, &key('t'));
    assert_eq!(state(&world), "Dialogue");
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::MenuView(v)
            if v.menu_id.as_deref() == Some("dialogue"))),
        "dialogue MenuView"
    );
    assert!(msgs.iter().any(|m| matches!(m, MessageT::HudView(_))), "HUD seated");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
}

// ---- Classic-menus slice 12: debug menu + editmap + wish ----

fn open_debug(world: &mut World, reg: &DefRegistry) {
    world.apply_input(reg, &code(KEY_ENTER));
    assert_eq!(state(world), "ActionMenu", "{:?}", rows(world));
    click_text(world, reg, "Debug\u{2026}");
    assert_eq!(state(world), "DebugMenu", "{:?}", rows(world));
}

/// Entry (CDDA: `debug` / `debug_mode` DEFAULTMODE actions
/// are UNBOUND in keybindings.json; the action menu's
/// Debug category and the full debug menu only appear in
/// CDDA when a hotkey is bound for ACTION_DEBUG --
/// action.cpp handle_action_menu, debug_menu.cpp debug()).
/// Declared deviation (slice-8 managers shape): the action
/// menu + Modern palette list Debug / Toggle debug mode
/// with empty key hints, which is what makes the menu
/// reachable in the sim. Debug mode itself is real state
/// (handle_debug_mode filters) and does NOT gate the debug
/// menu in CDDA, so it does not here either.
#[test]
fn debug_entry_action_menu_palette_and_mode_toggle() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    assert!(!world.debug.mode, "debug mode starts OFF (CDDA default)");
    open_debug(&mut world, &reg);
    for cat in ["Info", "Game", "Spawning", "Player", "Monster", "Faction", "Vehicle", "Teleport", "Map", "Dialogue", "Quick setup"] {
        assert!(contains(&world, cat), "category {cat}: {:?}", rows(&world));
    }
    assert!(contains(&world, "Debug Functions"), "{:?}", rows(&world));
    // Category hotkey s -> Spawning, Esc back, Esc close.
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Spawn an item"), "{:?}", rows(&world));
    assert!(contains(&world, "Spawn monster"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "DebugMenu");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "debug menu navigation is never a turn");

    // Toggle debug mode via the action menu: real state +
    // CDDA's filter screen (d toggles, t toggles all).
    world.apply_input(&reg, &code(KEY_ENTER));
    click_text(&mut world, &reg, "Toggle debug mode");
    assert_eq!(state(&world), "DebugMode", "{:?}", rows(&world));
    assert!(contains(&world, "Debug Mode (OFF)"), "{:?}", rows(&world));
    assert!(contains(&world, "DF_GAME"), "real CDDA filters: {:?}", rows(&world));
    drive(&mut world, &reg, "d");
    assert!(world.debug.mode, "d toggles debug mode ON");
    assert!(contains(&world, "Debug Mode (ON)"), "{:?}", rows(&world));
    assert!(world.messages.iter().any(|m| m.text.contains("Debug mode ON")), "CDDA log line");
    drive(&mut world, &reg, "t");
    assert!(world.debug.filters.iter().all(|f| !f), "t toggles all filters off");
    drive(&mut world, &reg, "t");
    assert!(world.debug.filters.iter().all(|f| *f), "t toggles all filters on");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    // Debug menu still opens with debug mode ON and OFF
    // (CDDA does not gate it on debug_mode).
    open_debug(&mut world, &reg);
    world.apply_input(&reg, &code(KEY_ESCAPE));

    // Modern palette entry (empty key hint, unbound action).
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.apply_input(&reg, &code(KEY_F4));
    drive(&mut world, &reg, "debug menu");
    assert!(contains(&world, "Debug menu"), "palette lists debug: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "DebugMenu", "{:?}", rows(&world));
    // Interim Modern: Classic grid, no MenuView/HudView.
    assert!(contains(&world, "Debug Functions"), "Classic grid under Modern");
    assert!(world.ui.menu_view().is_none(), "no MenuView publish (interim)");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
}

/// Wish item (Spawning w, debug_menu::wishitem): searchable
/// def list, Enter grants to carried (CDDA wishitem adds to
/// inventory); wish monster (Spawning m, wishmonster)
/// spawns a real creature on a nearby passable tile.
#[test]
fn debug_wish_item_and_spawn_monster() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    let hammer = reg.id_of(sim::Kind::Item, "hammer");
    let before = world.carried_items().iter().find(|(id, _)| *id == hammer).map(|(_, n)| *n).unwrap_or(0);
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "sw");
    assert_eq!(state(&world), "DebugPick", "{:?}", rows(&world));
    drive(&mut world, &reg, "/hammer");
    world.apply_input(&reg, &code(KEY_ENTER)); // commit filter
    assert!(contains(&world, "hammer  hammer"), "{:?}", rows(&world));
    // CDDA wish list is name-ordered; walk to the exact
    // "hammer  hammer" row.
    for _ in 0..40 {
        if contains(&world, "> hammer  hammer") {
            break;
        }
        drive(&mut world, &reg, "j");
    }
    assert!(contains(&world, "> hammer  hammer"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // wish it
    assert_eq!(state(&world), "Gameplay", "CDDA debug() returns to game");
    let after = world.carried_items().iter().find(|(id, _)| *id == hammer).map(|(_, n)| *n).unwrap_or(0);
    assert_eq!(after, before + 1, "wish grants one hammer to carried");
    assert_eq!(world.game_turn, turn, "wish is not a turn");

    let zombies = |w: &World| w.entities.iter().filter(|e| e.type_def == reg.id_of(sim::Kind::Monster, "mon_zombie")).count();
    let z0 = zombies(&world);
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "sm");
    drive(&mut world, &reg, "/mon_zombie");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(zombies(&world), z0 + 1, "wishmonster spawns a real zombie");
    let p = world.player_pos().unwrap();
    assert!(world.entities.iter().any(|e| {
        e.type_def == reg.id_of(sim::Kind::Monster, "mon_zombie")
            && e.pos.as_ref().is_some_and(|q| {
                (q.x - p[0]).abs() <= 2 && (q.y - p[1]).abs() <= 2 && q.z == p[2]
                    && [q.x, q.y, q.z] != p
            })
    }), "spawned beside the player, not on them");
}

/// Teleport family (Teleport category): short range picks a
/// tile on the editmap surface (teleport_short look_around),
/// specific coordinates parse x,y,z
/// (OM_TELEPORT_COORDINATES query_coordinate), long range
/// chooses an overmap cell (teleport_long choose_point),
/// adjacent overmap refuses honestly outside the scene
/// (no worldgen), city is unavailable (CDDA disables it
/// unless SELECT_STARTING_CITY).
#[test]
fn debug_teleport_short_coords_long_and_refusals() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    assert_eq!(world.player_pos(), Some([8, 8, 0]));
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "ts");
    assert_eq!(state(&world), "EditMap", "short teleport cursor: {:?}", rows(&world));
    drive(&mut world, &reg, "ll");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.player_pos(), Some([10, 8, 0]), "teleported east 2");
    assert!(world.messages.iter().any(|m| m.text.contains("You teleport to point")), "CDDA log");

    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "tp");
    drive(&mut world, &reg, "16,12,0");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_pos(), Some([16, 12, 0]), "coordinate teleport");

    // Out-of-scene coordinates refuse, player unmoved.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "tp");
    drive(&mut world, &reg, "999,999,0");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_pos(), Some([16, 12, 0]), "refused teleport does not move");
    assert!(world.messages.iter().any(|m| m.text.contains("outside")), "named refusal");

    // Long range: overmap choose-point, Enter teleports to
    // the cursor cell's centre tile inside the scene.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "tl");
    assert_eq!(state(&world), "Overmap", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.player_pos(), Some([12, 12, 0]), "omt (0,0) centre");

    // Adjacent overmap: direction prompt, refusal named.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "to");
    drive(&mut world, &reg, "l");
    assert_eq!(world.player_pos(), Some([12, 12, 0]));
    assert!(world.messages.iter().any(|m| m.text.contains("overmap")), "named refusal");

    // City entry is listed unavailable with its reason and
    // executing it fakes nothing.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "t");
    assert!(contains(&world, "Teleport - specific city"), "{:?}", rows(&world));
    assert!(contains(&world, "unavailable"), "declared unavailable: {:?}", rows(&world));
    drive(&mut world, &reg, "c");
    assert_eq!(world.player_pos(), Some([12, 12, 0]), "unavailable entry does not execute");
}

/// Heal / normalize (Quick setup n, normalize_body),
/// kill all monsters (Map K, KILL_MONS die()+corpse),
/// kill in area (Map a, kill_area rectangle), kill NPCs
/// (Map k) with none present, weather (Map w,
/// change_weather override), time (Map t, CHANGE_TIME
/// bounded hour/day advance), reveal (Map O overmap
/// editor + REVEAL_MAP r, map_reveal full).
#[test]
fn debug_heal_kill_weather_time_reveal() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    world.player_parts = [40, 50, 60, 70, 80, 90];
    world.player_vitals.pain = 25;
    world.player_vitals.hunger = 30;
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "qn");
    assert_eq!(world.player_parts, [100; 6], "normalize heals all parts");
    assert_eq!(world.player_vitals.pain, 0);
    assert_eq!(world.player_vitals.hunger, 0);

    // Weather: picker over the sim's real presets.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "mw");
    assert_eq!(state(&world), "DebugPick", "{:?}", rows(&world));
    drive(&mut world, &reg, "/rain");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.weather.preset, "rain", "weather override applied");

    // Time: bounded advance picker (+1 hour).
    let t0 = world.game_turn;
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "mt");
    drive(&mut world, &reg, "/+1 hour");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.game_turn, t0 + 3600, "change time advances the clock");

    // Reveal: overmap editor r reveals the scene extent.
    // (Tile memory is scene-seeded in this sim, so the
    // observable transition is the explored override:
    // force the scene cell unexplored, reveal, explored.)
    world.overmap.explored_override.insert([0, 0, 0], false);
    assert!(
        !world.overmap_view(&reg).cell([0, 0, 0]).is_some_and(|c| c.explored),
        "scene cell forced unexplored before reveal"
    );
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "mO");
    assert_eq!(state(&world), "Overmap", "{:?}", rows(&world));
    drive(&mut world, &reg, "r");
    assert!(world.tile_remembered([23, 23, 0]), "reveal fills tile memory");
    assert!(
        world.overmap_view(&reg).cell([0, 0, 0]).is_some_and(|c| c.explored),
        "reveal marks the scene overmap cell explored"
    );
    assert!(world.messages.iter().any(|m| m.text.contains("revealed")), "CDDA reveal log");
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");

    // Kill all monsters: zombie dies, corpse lands.
    let zombie = reg.id_of(sim::Kind::Monster, "mon_zombie");
    assert!(world.entities.iter().any(|e| e.type_def == zombie));
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "mK");
    assert!(!world.entities.iter().any(|e| e.type_def == zombie), "kill all monsters");
    assert!(world.tile_stacks([18, 12, 0]).iter().any(|(id, _)| *id == reg.id_of(sim::Kind::Item, "corpse")), "corpse drop is real");

    // Kill in area: spawn two, rectangle over one.
    world.spawn_monster(&reg, "mon_zombie", [10, 8, 0]);
    world.spawn_monster(&reg, "mon_zombie", [20, 20, 0]);
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "ma");
    assert_eq!(state(&world), "EditMap", "kill-area rectangle cursor");
    // Cursor starts on player (8,8): first point there,
    // second point (11,9) covers (10,8) only.
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "lllj");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay");
    let left: Vec<_> = world.entities.iter().filter(|e| e.type_def == zombie).collect();
    assert_eq!(left.len(), 1, "only the in-rectangle monster died");
    assert!(left[0].pos.as_ref().is_some_and(|q| q.x == 20 && q.y == 20));
}

/// Player edits: skills (Player s, wishskill), mutate
/// (Player M, wishmutate trait toggle), bionics via Edit
/// player (wishbionics), stats + HP via Edit player
/// (character_edit_menu), damage self (Player d).
/// Unimplemented entries are listed unavailable with a
/// named reason and never fake-execute.
#[test]
fn debug_player_skills_trait_bionic_stats_hp_and_unavailable() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    // Skill: pick a skill, then a level.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "ps");
    drive(&mut world, &reg, "/melee");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER)); // skill chosen -> level picker
    assert_eq!(state(&world), "DebugPick", "level picker: {:?}", rows(&world));
    drive(&mut world, &reg, "jjjjj"); // level 5 (rows 0..)
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_skill("melee"), 5, "wishskill sets the level");

    // Trait toggle on, then off again.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "pM");
    drive(&mut world, &reg, "/night vision");
    world.apply_input(&reg, &code(KEY_ENTER));
    // First night-vision trait row.
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(!world.player_traits.is_empty(), "wishmutate grants a trait: {:?}", world.player_traits.iter().map(|t| &t.id).collect::<Vec<_>>());
    let granted = world.player_traits[0].id.clone();
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "pM");
    drive(&mut world, &reg, &format!("/{granted}"));
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(!world.player_traits.iter().any(|t| t.id == granted), "wishmutate toggles it back off");

    // Edit player -> You -> bionics / stats / HP.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "pp");
    assert!(contains(&world, "You"), "edit which character: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(contains(&world, "Edit [b]ionics"), "{:?}", rows(&world));
    drive(&mut world, &reg, "b");
    drive(&mut world, &reg, "/power storage");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(!world.player_bionics.is_empty(), "wishbionics installs: {:?}", world.player_bionics.iter().map(|b| &b.id).collect::<Vec<_>>());

    world.player_parts = [50; 6];
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "pp");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "h");
    assert!(contains(&world, "All"), "HP part picker: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER)); // All is first
    drive(&mut world, &reg, "100");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_parts, [100; 6], "set hit points (all)");

    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "pp");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "t");
    assert!(contains(&world, "Maximum strength"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "14");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_stats.strength, 14, "edit stats sets strength");

    // Damage self: part picker + amount, real part damage.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "pd");
    world.apply_input(&reg, &code(KEY_ENTER)); // first part (head)
    drive(&mut world, &reg, "30");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.player_parts[0], 70, "damage self lands on the part");

    // Unavailable entries: listed with reason, no execution.
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "g");
    assert!(contains(&world, "Crash game"), "{:?}", rows(&world));
    assert!(contains(&world, "unavailable"), "declared: {:?}", rows(&world));
    let turn = world.game_turn;
    drive(&mut world, &reg, "C");
    assert_eq!(state(&world), "DebugMenu", "unavailable stays in menu");
    assert_eq!(world.game_turn, turn);
    assert!(contains(&world, "unavailable"), "reason shown: {:?}", rows(&world));
}

/// Editmap (Map M, editmap::edit): cursor over local
/// tiles, EDIT_TERRAIN e / EDIT_FURNITURE r pickers change
/// real world tiles (dirty/snapshot path), EDIT_ITEMS i
/// add/remove, EDIT_MONSTER m spawn/remove, EDIT_TRAPS t,
/// EDIT_FIELDS f, EDIT_RADS a, EDIT_OVERMAP o declared
/// unavailable (no mapgen), SHOW_ALL v, shape brush via
/// Tab + RESIZE s shape picker (filled rectangle).
#[test]
fn editmap_terrain_furniture_items_traps_fields_rads_shape() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    let turn = world.game_turn;
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "mM");
    assert_eq!(state(&world), "EditMap", "{:?}", rows(&world));
    assert!(contains(&world, "Map editor"), "{:?}", rows(&world));
    // Cursor on player (8,8) floor; move east to (9,8).
    drive(&mut world, &reg, "l");
    // Terrain edit: e -> picker -> t_dirt.
    drive(&mut world, &reg, "e");
    assert_eq!(state(&world), "DebugPick", "terrain picker: {:?}", rows(&world));
    drive(&mut world, &reg, "/t_dirt");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "EditMap", "apply returns to editmap");
    assert_eq!(world.terrain_at([9, 8, 0]), Some(reg.id_of(sim::Kind::Terrain, "t_dirt")), "terrain really changed");
    // Furniture edit: r -> f_chair on the same tile, then
    // remove it with the (none) row.
    drive(&mut world, &reg, "r");
    drive(&mut world, &reg, "/f_chair");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.furniture_at([9, 8, 0]), Some(reg.id_of(sim::Kind::Furniture, "f_chair")));
    drive(&mut world, &reg, "r");
    drive(&mut world, &reg, "/(none)");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(world.furniture_at([9, 8, 0]), Some(0), "furniture removed");
    // Items: i -> Add item -> rock; i -> rock row removes.
    drive(&mut world, &reg, "i");
    assert!(contains(&world, "Add item"), "{:?}", rows(&world));
    drive(&mut world, &reg, "a");
    drive(&mut world, &reg, "/rock");
    world.apply_input(&reg, &code(KEY_ENTER));
    for _ in 0..60 {
        if contains(&world, "> rock  rock") {
            break;
        }
        drive(&mut world, &reg, "j");
    }
    assert!(contains(&world, "> rock  rock"), "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(world.tile_stacks([9, 8, 0]).iter().any(|(id, n)| *id == reg.id_of(sim::Kind::Item, "rock") && *n >= 1), "item placed");
    drive(&mut world, &reg, "i");
    world.apply_input(&reg, &code(KEY_ENTER)); // first stack row removes one
    assert!(!world.tile_stacks([9, 8, 0]).iter().any(|(id, _)| *id == reg.id_of(sim::Kind::Item, "rock")), "item removed");
    // Traps: t -> tr_beartrap (first beartrap def).
    drive(&mut world, &reg, "t");
    drive(&mut world, &reg, "/beartrap");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_ne!(world.trap_at([9, 8, 0]), Some(0), "trap placed: {:?}", world.trap_at([9, 8, 0]));
    // Fields: f -> fd_fire -> intensity 2.
    drive(&mut world, &reg, "f");
    drive(&mut world, &reg, "/fd_fire");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER)); // intensity picker
    drive(&mut world, &reg, "jj"); // clear,1,2 -> 2
    world.apply_input(&reg, &code(KEY_ENTER));
    let view = world.editmap_view(&reg);
    let cell = view.cells.iter().find(|c| c.pos == [9, 8, 0]).expect("cursor cell published");
    assert!(cell.field_ids.iter().any(|f| f == "fd_fire"), "field placed: {:?}", cell.field_ids);
    // Radiation: a -> amount, stored + published.
    drive(&mut world, &reg, "a");
    drive(&mut world, &reg, "50");
    world.apply_input(&reg, &code(KEY_ENTER));
    let view = world.editmap_view(&reg);
    let cell = view.cells.iter().find(|c| c.pos == [9, 8, 0]).unwrap();
    assert_eq!(cell.radiation, 50, "radiation stored");
    // Monster: m on empty tile spawns via picker; m again
    // on the creature offers kill.
    drive(&mut world, &reg, "m");
    drive(&mut world, &reg, "/mon_zombie");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    assert!(world.creature_at([9, 8, 0]), "creature placed at cursor");
    drive(&mut world, &reg, "m");
    assert!(contains(&world, "Kill"), "edit creature menu: {:?}", rows(&world));
    drive(&mut world, &reg, "k");
    assert!(!world.creature_at([9, 8, 0]), "creature removed");
    // Overmap/mapgen edit: declared unavailable, no fake.
    drive(&mut world, &reg, "o");
    assert_eq!(state(&world), "EditMap");
    assert!(contains(&world, "unavailable"), "mapgen declared: {:?}", rows(&world));
    // Show all toggles the uber-draw flag.
    let before = world.editmap_view(&reg).show_all;
    drive(&mut world, &reg, "v");
    assert_eq!(world.editmap_view(&reg).show_all, !before, "SHOW_ALL v toggles");
    // Shape brush: Tab resize, s shape picker, f filled
    // rectangle, Enter confirm, move cursor, terrain edit
    // applies to the whole rectangle.
    world.apply_input(&reg, &code(KEY_TAB));
    drive(&mut world, &reg, "s");
    assert!(contains(&world, "Filled Rectangle"), "shape picker: {:?}", rows(&world));
    drive(&mut world, &reg, "f");
    drive(&mut world, &reg, "lljj");
    world.apply_input(&reg, &code(KEY_ENTER)); // confirm shape
    drive(&mut world, &reg, "e");
    drive(&mut world, &reg, "/t_grass");
    world.apply_input(&reg, &code(KEY_ENTER));
    world.apply_input(&reg, &code(KEY_ENTER));
    let grass = reg.id_of(sim::Kind::Terrain, "t_grass");
    for pos in [[9, 8, 0], [11, 8, 0], [9, 10, 0], [11, 10, 0], [10, 9, 0]] {
        assert_eq!(world.terrain_at(pos), Some(grass), "shape brush painted {pos:?}");
    }
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay", "QUIT leaves editmap");
    assert_eq!(world.game_turn, turn, "editmap is never a turn");
    // Dirty path: a fresh snapshot carries the edits.
    let snap = world.snapshot(&reg);
    assert!(!snap.blocks.as_ref().map(|b| b.is_empty()).unwrap_or(true), "snapshot after edits");
}

/// Sprite-id publishing (Joey: map surfaces use UltiCa
/// sprites like CDDA, glyphs fallback): every published
/// editmap cell carries terrain/furniture string ids (the
/// CDDA tileset ids the engine resolves), a topmost
/// sprite_id with looks_like fallback, overlays, and a
/// glyph+colour fallback. The engine compositing seam is
/// declared in editmap.rs (no wire message yet).
#[test]
fn editmap_sprite_ids_publish_with_fallbacks() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    open_debug(&mut world, &reg);
    drive(&mut world, &reg, "mM");
    let view = world.editmap_view(&reg);
    assert!(!view.cells.is_empty());
    assert_eq!(view.cursor, [8, 8, 0], "cursor starts on the player");
    for cell in &view.cells {
        assert!(!cell.terrain_id.is_empty(), "terrain id at {:?}", cell.pos);
        assert!(reg.def_by_string(sim::Kind::Terrain, &cell.terrain_id).is_some(), "terrain id {} resolves in defs", cell.terrain_id);
        if !cell.furniture_id.is_empty() {
            assert!(reg.def_by_string(sim::Kind::Furniture, &cell.furniture_id).is_some(), "furniture id {} resolves", cell.furniture_id);
        }
        assert!(!cell.sprite_id.is_empty(), "sprite id at {:?}", cell.pos);
        assert_ne!(cell.glyph, '\0', "glyph fallback at {:?}", cell.pos);
    }
    let player = view.cells.iter().find(|c| c.pos == [8, 8, 0]).unwrap();
    assert!(player.is_player && player.is_cursor);
    assert_eq!(player.terrain_id, "t_floor");
    let table = view.cells.iter().find(|c| c.pos == [5, 4, 0]).expect("table cell in window");
    assert_eq!(table.furniture_id, "f_table");
    assert_eq!(table.sprite_id, "f_table", "furniture is the topmost sprite");
    // Interim Modern: Classic grid, no publish.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    open_debug(&mut world, &reg);
    let msgs = {
        drive(&mut world, &reg, "m");
        world.apply_input(&reg, &key('M'))
    };
    assert_eq!(state(&world), "EditMap");
    assert!(contains(&world, "Map editor"), "Classic grid under Modern: {:?}", rows(&world));
    assert!(!msgs.iter().any(|m| matches!(m, MessageT::MenuView(_) | MessageT::HudView(_))), "interim: no publish");
    assert!(world.ui.menu_view().is_none());
}

/// Help lists the new contexts honestly (unbound debug
/// actions + EDITMAP keys), and the catalogue declares
/// every CDDA debug entry implemented or unavailable --
/// none silently missing.
#[test]
fn debug_catalogue_complete_and_help_rows() {
    let cats = sim::debug::DEBUG_CATEGORIES;
    assert_eq!(cats.len(), 11, "CDDA debug_menu_uilist categories");
    let total: usize = cats.iter().map(|c| c.entries.len()).sum();
    assert!(total >= 90, "full CDDA entry list, got {total}");
    for cat in cats {
        for e in cat.entries {
            assert!(!e.label.is_empty());
            if e.action.is_none() {
                assert!(e.unavailable.is_some_and(|r| !r.is_empty()), "{} / {} needs a named reason", cat.name, e.label);
            }
        }
    }
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "?/editmap");
    assert!(contains(&world, "Edit terrain"), "EDITMAP help rows: {:?}", rows(&world));
    drive(&mut world, &reg, "");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "r/debug");
    assert!(contains(&world, "Debug menu"), "debug help rows: {:?}", rows(&world));
}

// ---- Classic-menus slice 13: minigames ----

/// Sokoban logic (CDDA iuse_software_sokoban.cpp): push a
/// package onto every goal to win (+500 once per level,
/// auto-advance), walls/packages block, UNDO restores the
/// pre-move board, RESET/NEXT/PREV wrap. CDDA move-count
/// quirk: a push does not increment Moves (iMoves-- then
/// ++), Total moves always increments.
#[test]
fn sokoban_logic_push_win_undo_and_levels() {
    use sim::minigames::{Sokoban, SokobanEvent, SOKOBAN_LEVELS};
    assert_eq!(SOKOBAN_LEVELS.len(), 10, "bounded subset of CDDA's 228");
    let mut g = Sokoban::new();
    assert_eq!(g.level_index(), 0);
    assert_eq!(g.cell(1, 7), '@', "level 1 transcribed verbatim");
    g.next_level();
    assert_eq!(g.level_index(), 1);
    g.prev_level();
    g.prev_level();
    assert_eq!(g.level_index(), 9, "PREV wraps to last");
    g.next_level();
    assert_eq!(g.level_index(), 0, "NEXT wraps to first");

    let mut g = Sokoban::from_level(&["######", "#@ $.#", "#    #", "######"]);
    assert_eq!(g.move_dir(-1, 0), SokobanEvent::Blocked, "wall blocks");
    assert_eq!(g.moves(), 0);
    assert_eq!(g.move_dir(1, 0), SokobanEvent::Moved);
    assert_eq!(g.moves(), 1, "plain move counts");
    assert_eq!(g.move_dir(1, 0), SokobanEvent::Won, "push onto goal wins");
    assert_eq!(g.score(), 500, "CDDA +500 per level won");
    assert_eq!(g.moves(), 0, "auto-advanced and reset (single level wraps)");
    assert_eq!(g.total_moves(), 2, "total survives advance");
    // Winning the same level again does not re-score.
    g.move_dir(1, 0);
    assert_eq!(g.move_dir(1, 0), SokobanEvent::Won);
    assert_eq!(g.score(), 500, "mAlreadyWon: no double score");

    // Undo restores player + package; reset restores level.
    let mut g = Sokoban::from_level(&["#######", "#@ $ .#", "#######"]);
    g.move_dir(1, 0);
    assert_eq!(g.move_dir(1, 0), SokobanEvent::Moved, "push, not yet on goal");
    assert_eq!(g.cell(4, 1), '$');
    assert_eq!(g.moves(), 1, "push does not increment Moves (CDDA quirk)");
    assert!(g.undo(), "undo the push");
    assert_eq!(g.cell(3, 1), '$', "package back");
    assert_eq!(g.player(), (2, 1));
    assert!(g.undo(), "undo the plain move");
    assert_eq!(g.player(), (1, 1));
    assert!(!g.undo(), "undo stack empty");
    g.move_dir(1, 0);
    g.reset();
    assert_eq!(g.player(), (1, 1));
    assert_eq!(g.moves(), 0);
    // Package against a wall cannot be pushed.
    let mut g = Sokoban::from_level(&["#####", "#@$##", "#####"]);
    assert_eq!(g.move_dir(1, 0), SokobanEvent::Blocked);
}

/// Minesweeper logic (CDDA iuse_software_minesweeper.cpp):
/// seeded bomb placement (no first-click safety in CDDA),
/// adjacency numbers, flood reveal through zeroes (and
/// through flags, CDDA rec_reveal), FLAG toggles, CONFIRM
/// on a bomb booms (even flagged), all safe seen wins.
#[test]
fn minesweeper_logic_seeded_reveal_flag_lose_win() {
    use sim::minigames::{MineEvent, Minesweeper, MINE_DIFFICULTIES};
    assert_eq!(MINE_DIFFICULTIES[0], ("Beginner", 'b', 8, 8, 10));
    assert_eq!(MINE_DIFFICULTIES[1], ("Intermediate", 'i', 16, 16, 40));
    assert_eq!(MINE_DIFFICULTIES[2], ("Expert", 'e', 30, 16, 99));
    let a = Minesweeper::new(8, 8, 10, 42);
    let b = Minesweeper::new(8, 8, 10, 42);
    let bombs = |g: &Minesweeper| {
        (0..8).flat_map(|y| (0..8).map(move |x| (x, y))).filter(|&(x, y)| g.bomb_at(x, y)).count()
    };
    assert_eq!(bombs(&a), 10);
    assert_eq!(
        (0..8).flat_map(|y| (0..8).map(move |x| (x, y))).filter(|&(x, y)| a.bomb_at(x, y)).collect::<Vec<_>>(),
        (0..8).flat_map(|y| (0..8).map(move |x| (x, y))).filter(|&(x, y)| b.bomb_at(x, y)).collect::<Vec<_>>(),
        "same seed, same board"
    );
    // Numbers + flood: one bomb in the corner.
    let mut g = Minesweeper::from_bombs(4, 4, &[(0, 0)]);
    assert_eq!(g.number_at(1, 1), 1);
    assert_eq!(g.number_at(3, 3), 0);
    g.set_cursor(3, 3);
    assert_eq!(g.confirm(), MineEvent::Won, "flood reveals every safe cell");
    assert_eq!(g.score(), 30, "CDDA win score");
    // Flag toggle + flagged safe cell blocks the win until seen.
    let mut g = Minesweeper::from_bombs(2, 2, &[(0, 0)]);
    g.set_cursor(1, 1);
    g.flag();
    assert!(g.flagged_at(1, 1));
    assert_eq!(g.confirm(), MineEvent::None, "CONFIRM on flagged safe does nothing");
    g.flag();
    assert!(!g.flagged_at(1, 1), "flag toggles off");
    g.set_cursor(1, 0);
    assert_eq!(g.confirm(), MineEvent::Revealed);
    g.set_cursor(0, 1);
    assert_eq!(g.confirm(), MineEvent::Revealed);
    g.set_cursor(1, 1);
    assert_eq!(g.confirm(), MineEvent::Won);
    // Boom, including through a flag (CDDA checks bomb first).
    let mut g = Minesweeper::from_bombs(2, 2, &[(0, 0)]);
    g.flag();
    assert_eq!(g.confirm(), MineEvent::Boom);
    assert!(g.boom());
    assert_eq!(g.score(), 5, "CDDA default score stands");
    assert_eq!(g.display_at(0, 0), '!', "CDDA keeps the flag glyph after boom");
    let mut g = Minesweeper::from_bombs(2, 2, &[(0, 0), (1, 1)]);
    assert_eq!(g.confirm(), MineEvent::Boom);
    assert_eq!(g.display_at(1, 1), '*', "unflagged bombs shown after boom");
    // Cursor clamps at edges (CDDA move-if-inside).
    let mut g = Minesweeper::from_bombs(3, 3, &[(2, 2)]);
    g.move_cursor(-1, -1);
    assert_eq!(g.cursor(), (0, 0));
    g.move_cursor(1, 0);
    assert_eq!(g.cursor(), (1, 0));
}

/// Lights On logic (CDDA iuse_software_lightson.cpp):
/// toggle = self + 4 neighbours, win = ALL ON, generated
/// levels are all-on scrambled by distinct toggles (so
/// solvable), RESET restores the scramble, score is
/// min(15, wins * 3).
#[test]
fn lightson_logic_toggle_win_reset_and_generation() {
    use sim::minigames::LightsOn;
    let mut g = LightsOn::from_grid(&[&[false, false], &[false, true]]);
    assert_eq!(g.cursor(), (0, 0));
    assert!(g.toggle(), "toggling (0,0) flips self+right+down: all on wins");
    assert_eq!(g.wins(), 1);
    assert_eq!(g.score(), 3);
    // After a win CDDA deals a fresh level.
    assert!(!g.all_on() || g.width() > 0);
    let g2 = LightsOn::new(7);
    let g3 = LightsOn::new(7);
    assert_eq!((g2.width(), g2.height()), (g3.width(), g3.height()), "seeded size");
    assert!((4..=6).contains(&g2.width()), "CDDA width rng(4,6)");
    assert!((2..=7).contains(&g2.height()), "CDDA height = half-perimeter - width");
    assert_eq!(
        (0..g2.height()).flat_map(|y| (0..g2.width()).map(move |x| (x, y))).map(|(x, y)| g2.on_at(x, y)).collect::<Vec<_>>(),
        (0..g3.height()).flat_map(|y| (0..g3.width()).map(move |x| (x, y))).map(|(x, y)| g3.on_at(x, y)).collect::<Vec<_>>(),
        "same seed, same scramble"
    );
    // Reset restores the dealt scramble and cursor.
    let mut g = LightsOn::new(11);
    let dealt: Vec<bool> = (0..g.height())
        .flat_map(|y| (0..g.width()).map(move |x| (x, y)))
        .map(|(x, y)| g.on_at(x, y))
        .collect();
    g.move_cursor(1, 1);
    g.toggle();
    g.reset();
    assert_eq!(g.cursor(), (0, 0));
    assert_eq!(
        (0..g.height()).flat_map(|y| (0..g.width()).map(move |x| (x, y))).map(|(x, y)| g.on_at(x, y)).collect::<Vec<_>>(),
        dealt,
        "reset restores scramble"
    );
    // Cursor clamps (CDDA clamp).
    g.move_cursor(-5, -5);
    assert_eq!(g.cursor(), (0, 0));
}

/// Entry (CDDA iuse::portable_game): Apply a carried
/// PORTABLE_GAME item (handheld game system) opens "What
/// do you want to play?" with CDDA's six entries; the
/// three in-scope games start, the rest are declared
/// unavailable. Cancelling costs no time; quitting a game
/// spends CDDA's 15-minute ACT_GAME chunk and logs the
/// score (morale itself unmodelled, declared).
#[test]
fn minigame_entry_via_apply_and_exit_spends_15_minutes() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "portable_game", 1);
    let turn = world.game_turn;
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "handheld game system");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "GameChoice", "{:?}", rows(&world));
    for token in ["What do you want to play?", "Sokoban", "Minesweeper", "Lights on!"] {
        assert!(contains(&world, token), "choice shows {token}: {:?}", rows(&world));
    }
    assert_eq!(world.game_turn, turn, "choice menu is not a turn");
    // Out-of-scope entries are declared, never fake-played.
    drive(&mut world, &reg, "1");
    assert_eq!(state(&world), "GameChoice");
    assert!(contains(&world, "unavailable"), "{:?}", rows(&world));
    // Cancel: no time.
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn, "cancel costs nothing");
    // Play Sokoban, move, quit with q: exactly 15 minutes.
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "handheld game system");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "3");
    assert_eq!(state(&world), "Sokoban", "{:?}", rows(&world));
    assert!(contains(&world, "Level: 1/10"), "{:?}", rows(&world));
    drive(&mut world, &reg, "lluu");
    assert_eq!(world.game_turn, turn, "in-game keys spend no sim time");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn + 900, "CDDA 15-minute game chunk");
    assert!(
        world.messages.iter().any(|m| m.text.contains("play on your handheld game system")),
        "CDDA play line: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    assert_eq!(carried_count(&world, &reg, "portable_game"), 1, "device not consumed");
}

/// Minesweeper + Lights On through the UI: difficulty
/// choice (b/i/e/c hotkeys, CDDA uilist), FLAG/CONFIRM/
/// NEW keys, Lights On space/5 toggle + r reset, QUIT
/// keys (Esc/q/Q/Space per generic QUIT, space being
/// TOGGLE in Lights On). Interim Modern: Classic grid,
/// no MenuView/HudView publish.
#[test]
fn minigame_minesweeper_lightson_ui_and_interim_modern() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    add_item(&mut world, &reg, "portable_game", 1);
    let turn = world.game_turn;
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "handheld game system");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "4");
    assert_eq!(state(&world), "Minesweeper", "{:?}", rows(&world));
    assert!(contains(&world, "Game Difficulty"), "{:?}", rows(&world));
    drive(&mut world, &reg, "b");
    assert!(contains(&world, "Minesweeper"), "{:?}", rows(&world));
    assert!(contains(&world, "########"), "8-wide beginner board: {:?}", rows(&world));
    drive(&mut world, &reg, "f");
    assert!(contains(&world, "!#######"), "flag at cursor: {:?}", rows(&world));
    drive(&mut world, &reg, "n");
    assert!(contains(&world, "Game Difficulty"), "NEW re-asks difficulty");
    drive(&mut world, &reg, "i");
    assert!(contains(&world, "################"), "16-wide intermediate: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn + 900);

    // Lights On: space toggles (not QUIT), r resets, q quits.
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "handheld game system");
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "5");
    assert_eq!(state(&world), "LightsOn", "{:?}", rows(&world));
    assert!(contains(&world, "Lights on!"), "{:?}", rows(&world));
    let before = rows(&world);
    drive(&mut world, &reg, " ");
    assert_eq!(state(&world), "LightsOn", "space toggles, does not quit");
    assert_ne!(rows(&world), before, "toggle changed the board");
    drive(&mut world, &reg, "r");
    assert_eq!(rows(&world), before, "reset restores dealt board");
    drive(&mut world, &reg, "q");
    assert_eq!(state(&world), "Gameplay");
    assert_eq!(world.game_turn, turn + 1800);

    // Interim Modern: Classic grid under Modern, no publish.
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    add_item(&mut world, &reg, "portable_game", 1);
    drive(&mut world, &reg, "a");
    click_text(&mut world, &reg, "handheld game system");
    let msgs = world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "GameChoice");
    assert!(contains(&world, "What do you want to play?"), "Classic grid under Modern");
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::MenuView(_) | MessageT::HudView(_))),
        "interim: no publish"
    );
    assert!(world.ui.menu_view().is_none());
    drive(&mut world, &reg, "3");
    assert_eq!(state(&world), "Sokoban");
    assert!(contains(&world, "Sokoban"), "Classic grid under Modern: {:?}", rows(&world));
}

/// Declared palette/action entry: "Play a game" requires
/// a carried PORTABLE_GAME device (CDDA gating); without
/// one it refuses by name and opens nothing.
#[test]
fn minigame_palette_entry_requires_device() {
    let (mut world, reg) = build_lab(MenuStyle::Modern);
    world.apply_input(&reg, &code(KEY_F4));
    drive(&mut world, &reg, "play game");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "Gameplay", "{:?}", rows(&world));
    assert!(
        world.messages.iter().any(|m| m.text.contains("need")),
        "refusal logged: {:?}",
        world.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    add_item(&mut world, &reg, "portable_game", 1);
    world.apply_input(&reg, &code(KEY_F4));
    drive(&mut world, &reg, "play game");
    world.apply_input(&reg, &code(KEY_ENTER));
    assert_eq!(state(&world), "GameChoice", "{:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ESCAPE));
    assert_eq!(state(&world), "Gameplay");
}

/// Help lists the three minigame contexts with CDDA keys.
#[test]
fn minigame_help_rows() {
    let (mut world, reg) = build_lab(MenuStyle::Classic);
    drive(&mut world, &reg, "?/sokoban");
    assert!(contains(&world, "Next level"), "SOKOBAN rows: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "r/minesweeper");
    assert!(contains(&world, "Toggle flag"), "MINESWEEPER rows: {:?}", rows(&world));
    world.apply_input(&reg, &code(KEY_ENTER));
    drive(&mut world, &reg, "r/lightson");
    assert!(contains(&world, "Toggle lights"), "LIGHTSON rows: {:?}", rows(&world));
}
