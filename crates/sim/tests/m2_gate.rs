//! Lane M2 gate — executing item actions (M2a selector UI +
//! M2b execution rules; missing-menus plan, Lane M2, decision
//! D5=B: "the actions should actually execute").
//!
//! Joey's rule for this lane, from the plan: a failing-first
//! scenario gate PER VERB proving the WORLD changed — carried
//! / wielded / worn / ground / clock state after the
//! keypresses — not that a menu opened. Every test below
//! drives real Key inputs through `World::apply_input` and
//! asserts world state (plus turn accounting: exactly one
//! turn per execution, no turn for a refusal or a menu open).
//!
//! Failing-first record (2026-12-01, before the lane's rules
//! existed — the only pre-lane surface these tests use is the
//! Step-A designation accessors `wielded_item`/`worn_items`,
//! added with no behaviour behind them): every test failed —
//! `w`/`a` still moved the player (the S6 WASD aliases), the
//! other verb keys were no-op turns, and no selector, action
//! menu, targeting state or wait picker existed. The captured
//! run is quoted in the lane's commit message.
//!
//! Scenes: `m2_yard` (one stack per eligibility class + a
//! zombie in targeting range) and `m2_refusals` (a single
//! Glock — no recipe produces it and it carries no verb
//! summaries: every eligibility set empty).

use std::path::PathBuf;

use proto::{EffectEventT, EffectKind, InputKind, InputT, MessageT};
use sim::{DefRegistry, Kind, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}

const KEY_ESCAPE: i32 = 0x1001;
const KEY_ENTER: i32 = 0x1002;

fn esc_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_ESCAPE;
    input.pressed = true;
    input
}

fn enter_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_ENTER;
    input.pressed = true;
    input
}

fn build(scene_name: &str) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    (world, reg)
}

fn key(world: &mut World, reg: &DefRegistry, c: char) -> Vec<MessageT> {
    world.apply_input(reg, &key_input(c))
}

fn enter(world: &mut World, reg: &DefRegistry) -> Vec<MessageT> {
    world.apply_input(reg, &enter_input())
}

fn has_delta(msgs: &[MessageT]) -> bool {
    msgs.iter().any(|m| matches!(m, MessageT::Delta(_)))
}

fn has_effects(msgs: &[MessageT]) -> bool {
    msgs.iter().any(|m| matches!(m, MessageT::Effects(_)))
}

/// Every effect event in every Effects message of a flush,
/// in wire order.
fn effect_events(msgs: &[MessageT]) -> Vec<&EffectEventT> {
    msgs.iter()
        .filter_map(|m| match m {
            MessageT::Effects(fx) => Some(&**fx),
            _ => None,
        })
        .flat_map(|fx| fx.events.as_deref().unwrap_or(&[]))
        .collect()
}

fn ev_pos(e: &EffectEventT, from: bool) -> [i32; 3] {
    let p = if from {
        e.from_pos.as_ref().expect("effect from_pos")
    } else {
        e.to_pos.as_ref().expect("effect to_pos")
    };
    [p.x, p.y, p.z]
}

/// Euclidean tile distance (the flight length the wire
/// durations are computed from).
fn flight_len(from: [i32; 3], to: [i32; 3]) -> f32 {
    let (dx, dy) = ((to[0] - from[0]) as f32, (to[1] - from[1]) as f32);
    (dx * dx + dy * dy).sqrt()
}

fn item_id(reg: &DefRegistry, sid: &str) -> u32 {
    reg.id_of(Kind::Item, sid)
}

fn carried_count(world: &World, reg: &DefRegistry, sid: &str) -> u16 {
    let id = item_id(reg, sid);
    world
        .carried_items()
        .iter()
        .find(|(s, _)| *s == id)
        .map(|(_, n)| *n)
        .unwrap_or(0)
}

fn last_log(world: &World) -> String {
    world
        .messages
        .last()
        .map(|m| m.text.clone())
        .unwrap_or_default()
}

fn state_name(world: &World) -> &'static str {
    world.ui.state().name()
}

/// Drive an open selector to one stack by the `/` filter:
/// type the filter, Enter commits it, Enter confirms the
/// (single) remaining row. Returns the confirm's messages.
fn pick_via_filter(world: &mut World, reg: &DefRegistry, filter: &str) -> Vec<MessageT> {
    key(world, reg, '/');
    for c in filter.chars() {
        key(world, reg, c);
    }
    // One Enter confirms: the selector's effective filter
    // includes the in-progress edit (`sel_effective_filter`),
    // so the Enter a pure-UI flow would spend committing the
    // edit IS the confirm here. (The P3 gates drive two
    // Enters; their second lands as a gameplay no-op turn,
    // which their assertions tolerate and this gate's exact
    // turn arithmetic does not.)
    enter(world, reg)
}

/// Open the verb selector on `verb_key` and pick the stack
/// whose display name contains `filter`.
fn verb_pick(world: &mut World, reg: &DefRegistry, verb_key: char, filter: &str) -> Vec<MessageT> {
    key(world, reg, verb_key);
    pick_via_filter(world, reg, filter)
}

fn zombie_id(world: &World, reg: &DefRegistry) -> u64 {
    let zid = reg.id_of(Kind::Monster, "mon_zombie");
    world
        .entities
        .iter()
        .find(|e| e.type_def == zid)
        .map(|e| e.id)
        .expect("m2_yard has a zombie")
}

fn zombie_hp(world: &World, reg: &DefRegistry) -> i32 {
    let id = zombie_id(world, reg);
    world.hp.get(&id).copied().expect("zombie has hp")
}

/// Move the targeting/look cursor from the player's tile to
/// `target` with vi-keys (UiInput: no turns pass, nothing in
/// the world moves).
fn aim(world: &mut World, reg: &DefRegistry, target: [i32; 3]) {
    let from = world.player_pos().expect("player");
    let (dx, dy) = (target[0] - from[0], target[1] - from[1]);
    for _ in 0..dx.max(0) {
        key(world, reg, 'l');
    }
    for _ in 0..(-dx).max(0) {
        key(world, reg, 'h');
    }
    for _ in 0..dy.max(0) {
        key(world, reg, 'j');
    }
    for _ in 0..(-dy).max(0) {
        key(world, reg, 'k');
    }
}

// ---------------------------------------------------------------------
// Wield
// ---------------------------------------------------------------------

#[test]
fn m2_wield_executes_and_swaps() {
    let (mut world, reg) = build("m2_yard");
    let glock = item_id(&reg, "glock_19");
    let rock = item_id(&reg, "rock");
    let t0 = world.game_turn;
    // 'w' opens the wield selector — it does NOT move the
    // player north (the S6 WASD alias is retired by the
    // keymap settlement's own rule: the real binding wins).
    let start = world.player_pos();
    key(&mut world, &reg, 'w');
    assert_eq!(state_name(&world), "verb_select", "'w' opens the wield selector");
    assert_eq!(world.player_pos(), start, "opening the selector is not a move");
    assert_eq!(world.game_turn, t0, "opening a menu spends no turn");
    // Confirm the Glock row (the filter narrows to it).
    let msgs = pick_via_filter(&mut world, &reg, "glock");
    assert!(has_delta(&msgs), "wielding flushes a turn (Delta)");
    assert_eq!(world.game_turn, t0 + 1, "one turn per execution");
    assert_eq!(world.wielded_item(), Some(glock), "the Glock is wielded");
    assert_eq!(state_name(&world), "gameplay", "the menu closed after executing");
    assert!(
        last_log(&world).contains("wield"),
        "execution logs: {}",
        last_log(&world)
    );
    // Swap: wield the rock — the Glock returns to plain
    // carried (it never left the carried list).
    verb_pick(&mut world, &reg, 'w', "rock");
    assert_eq!(world.wielded_item(), Some(rock), "wielding another item swaps");
    assert_eq!(carried_count(&world, &reg, "glock_19"), 1, "the Glock is still carried");
}

#[test]
fn m2_unwield_via_nothing_row() {
    let (mut world, reg) = build("m2_yard");
    verb_pick(&mut world, &reg, 'w', "glock");
    assert!(world.wielded_item().is_some());
    // The wield selector's first row is CDDA's empty-hands
    // entry ("Nothing"); the cursor starts on it.
    key(&mut world, &reg, 'w');
    let t0 = world.game_turn;
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "unwielding spends its turn");
    assert_eq!(world.game_turn, t0 + 1);
    assert_eq!(world.wielded_item(), None, "hands are empty again");
}

#[test]
fn m2_drop_wielded_last_unit_unwields() {
    let (mut world, reg) = build("m2_yard");
    let rock = item_id(&reg, "rock");
    verb_pick(&mut world, &reg, 'w', "rock");
    assert_eq!(world.wielded_item(), Some(rock));
    // Drop one of the two rocks: the stack survives, so the
    // designation survives with it.
    verb_pick(&mut world, &reg, 'd', "rock");
    assert_eq!(carried_count(&world, &reg, "rock"), 1);
    assert_eq!(
        world.wielded_item(),
        Some(rock),
        "a partial drop keeps the wield designation"
    );
    // Drop the last one: the stack leaves carried, and the
    // designation prunes with it.
    verb_pick(&mut world, &reg, 'd', "rock");
    assert_eq!(carried_count(&world, &reg, "rock"), 0);
    assert_eq!(world.wielded_item(), None, "dropping the wielded item unwields");
}

// ---------------------------------------------------------------------
// Wear / Take off
// ---------------------------------------------------------------------

#[test]
fn m2_wear_and_take_off_execute() {
    let (mut world, reg) = build("m2_yard");
    let tshirt = item_id(&reg, "tshirt");
    let t0 = world.game_turn;
    let msgs = verb_pick(&mut world, &reg, 'W', "t-shirt");
    assert!(has_delta(&msgs), "wearing flushes a turn");
    assert_eq!(world.game_turn, t0 + 1, "one turn to wear");
    assert_eq!(world.worn_items(), &[tshirt], "the t-shirt is worn");
    assert_eq!(
        carried_count(&world, &reg, "tshirt"),
        1,
        "a worn stack is still carried (its weight still counts)"
    );
    // The inventory worn pane lists it for real (map I2).
    key(&mut world, &reg, 'i');
    let rows = world.ui_grid().row_strings();
    let worn_col = rows
        .iter()
        .filter(|r| r.contains("Items worn"))
        .count();
    assert!(worn_col >= 1, "worn pane heading present");
    assert!(
        rows.iter().any(|r| r.contains("t-shirt")),
        "worn pane / list shows the t-shirt:\n{}",
        rows.join("\n")
    );
    world.apply_input(&reg, &esc_input());
    // Take it off again.
    let msgs = verb_pick(&mut world, &reg, 'T', "t-shirt");
    assert!(has_delta(&msgs), "taking off flushes a turn");
    assert!(world.worn_items().is_empty(), "the worn set is empty again");
    assert_eq!(carried_count(&world, &reg, "tshirt"), 1, "still carried after take-off");
}

#[test]
fn m2_wear_refused_when_nothing_wearable() {
    let (mut world, reg) = build("m2_refusals");
    let t0 = world.game_turn;
    let msgs = key(&mut world, &reg, 'W');
    assert!(!has_delta(&msgs), "a refusal spends no turn (no Delta)");
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay", "no menu opened");
    assert_eq!(last_log(&world), "You have nothing to wear.");
}

#[test]
fn m2_take_off_refused_when_nothing_worn() {
    let (mut world, reg) = build("m2_refusals");
    let t0 = world.game_turn;
    key(&mut world, &reg, 'T');
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay", "no menu opened");
    assert_eq!(last_log(&world), "You're not wearing anything.");
}

// ---------------------------------------------------------------------
// Consume
// ---------------------------------------------------------------------

#[test]
fn m2_consume_executes() {
    let (mut world, reg) = build("m2_yard");
    let t0 = world.game_turn;
    let msgs = verb_pick(&mut world, &reg, 'E', "cracker");
    assert!(has_delta(&msgs), "eating flushes a turn");
    assert_eq!(world.game_turn, t0 + 1, "one turn to eat");
    assert_eq!(
        carried_count(&world, &reg, "crackers"),
        1,
        "one cracker unit was consumed (2 -> 1)"
    );
    let log = last_log(&world);
    assert!(
        log.contains("eat") && log.contains("280"),
        "the log names the food and its imported calories (280 kcal): {log}"
    );
}

#[test]
fn m2_consume_refused_when_nothing_edible() {
    let (mut world, reg) = build("m2_refusals");
    let t0 = world.game_turn;
    key(&mut world, &reg, 'E');
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay");
    assert_eq!(last_log(&world), "You have nothing to consume.");
}

// ---------------------------------------------------------------------
// Apply
// ---------------------------------------------------------------------

#[test]
fn m2_apply_unpowered_tool_not_consumed() {
    let (mut world, reg) = build("m2_yard");
    let t0 = world.game_turn;
    let msgs = verb_pick(&mut world, &reg, 'a', "hammer");
    assert!(has_delta(&msgs), "applying flushes a turn");
    assert_eq!(world.game_turn, t0 + 1, "one turn to use the tool");
    assert_eq!(
        world.player_pos(),
        Some([5, 10, 0]),
        "'a' is the Apply verb now, not the west movement alias"
    );
    assert_eq!(
        carried_count(&world, &reg, "hammer"),
        1,
        "an unpowered tool (no charges_per_use) is not consumed"
    );
    assert!(last_log(&world).contains("use"), "log: {}", last_log(&world));
}

#[test]
fn m2_apply_charged_tool_consumed() {
    let (mut world, reg) = build("m2_yard");
    let t0 = world.game_turn;
    verb_pick(&mut world, &reg, 'a', "lighter");
    assert_eq!(world.game_turn, t0 + 1, "one turn");
    assert_eq!(
        carried_count(&world, &reg, "lighter"),
        1,
        "a charges-bearing tool (charges_per_use 1) is consumed per use (2 -> 1)"
    );
}

#[test]
fn m2_apply_refused_when_nothing_usable() {
    let (mut world, reg) = build("m2_refusals");
    let t0 = world.game_turn;
    key(&mut world, &reg, 'a');
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay");
    assert_eq!(last_log(&world), "You don't have any items you can use.");
}

// ---------------------------------------------------------------------
// Read
// ---------------------------------------------------------------------

#[test]
fn m2_read_advances_clock_by_book_time() {
    let (mut world, reg) = build("m2_yard");
    let t0 = world.game_turn;
    let msgs = verb_pick(&mut world, &reg, 'R', "baker");
    assert!(has_delta(&msgs), "reading flushes the elapsed time");
    assert_eq!(
        world.game_turn,
        t0 + 900,
        "the clock advances by the book's imported time_seconds (900)"
    );
    assert_eq!(
        carried_count(&world, &reg, "baking_book"),
        1,
        "reading does not consume the book"
    );
}

#[test]
fn m2_read_refused_when_nothing_to_read() {
    let (mut world, reg) = build("m2_refusals");
    let t0 = world.game_turn;
    key(&mut world, &reg, 'R');
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay");
    assert_eq!(last_log(&world), "You have nothing to read.");
}

// ---------------------------------------------------------------------
// Disassemble
// ---------------------------------------------------------------------

#[test]
fn m2_disassemble_yields_recipe_components() {
    let (mut world, reg) = build("m2_yard");
    let t0 = world.game_turn;
    let msgs = verb_pick(&mut world, &reg, '(', "t-shirt");
    assert!(has_delta(&msgs), "disassembling flushes a turn");
    assert_eq!(world.game_turn, t0 + 1, "one turn");
    assert_eq!(carried_count(&world, &reg, "tshirt"), 0, "the t-shirt is gone");
    // The imported crafting recipe for tshirt (first in
    // corpus order) takes sheet_cotton x3 + thread x15 as
    // its first alternatives; disassembly yields exactly
    // those (the corpus carries no uncraft table — see the
    // docs' named simplification).
    assert_eq!(
        carried_count(&world, &reg, "sheet_cotton"),
        3,
        "first component group, first alternative x3"
    );
    assert_eq!(
        carried_count(&world, &reg, "thread"),
        15,
        "second component group, first alternative x15"
    );
}

#[test]
fn m2_disassemble_refused_when_nothing_disassemblable() {
    let (mut world, reg) = build("m2_refusals");
    let t0 = world.game_turn;
    key(&mut world, &reg, '(');
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay");
    assert_eq!(
        last_log(&world),
        "You don't have any items you could disassemble."
    );
}

// ---------------------------------------------------------------------
// Throw / Fire (targeting on the shared look cursor)
// ---------------------------------------------------------------------

#[test]
fn m2_throw_hits_creature() {
    let (mut world, reg) = build("m2_yard");
    let hp0 = zombie_hp(&world, &reg);
    let zpos = world.entity_pos(zombie_id(&world, &reg)).expect("zombie pos");
    // Pick the rock in the throw selector, then aim at the
    // zombie's tile in the targeting state.
    key(&mut world, &reg, 't');
    assert_eq!(state_name(&world), "verb_select", "'t' opens the throw selector");
    pick_via_filter(&mut world, &reg, "rock");
    assert_eq!(state_name(&world), "targeting", "confirming the item opens targeting");
    aim(&mut world, &reg, zpos);
    let t0 = world.game_turn;
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "throwing flushes a turn");
    assert!(has_effects(&msgs), "a hit queues the HitFlash effect");
    assert_eq!(world.game_turn, t0 + 1, "one turn to throw");
    assert_eq!(carried_count(&world, &reg, "rock"), 1, "one rock left carried (2 -> 1)");
    assert_eq!(
        zombie_hp(&world, &reg),
        hp0 - 8,
        "the creature takes the sim's fixed player-attack damage (PLAYER_MELEE_DAMAGE = 8)"
    );
    let ground = world.tile_stacks(zpos);
    assert!(
        ground.contains(&(item_id(&reg, "rock"), 1)),
        "the thrown rock lands as a ground stack on the target tile: {ground:?}"
    );
    assert_eq!(state_name(&world), "gameplay");
}

#[test]
fn m2_throw_to_empty_tile_lands() {
    let (mut world, reg) = build("m2_yard");
    let hp0 = zombie_hp(&world, &reg);
    key(&mut world, &reg, 't');
    pick_via_filter(&mut world, &reg, "rock");
    let target = [7, 12, 0];
    aim(&mut world, &reg, target);
    let t0 = world.game_turn;
    enter(&mut world, &reg);
    assert_eq!(world.game_turn, t0 + 1, "one turn");
    assert_eq!(carried_count(&world, &reg, "rock"), 1);
    assert_eq!(zombie_hp(&world, &reg), hp0, "no creature was hit");
    assert!(
        world.tile_stacks(target).contains(&(item_id(&reg, "rock"), 1)),
        "the rock landed on the empty tile"
    );
}

#[test]
fn m2_throw_out_of_range_refused() {
    let (mut world, reg) = build("m2_yard");
    key(&mut world, &reg, 't');
    pick_via_filter(&mut world, &reg, "rock");
    // The scene's east edge is 14 tiles from the player —
    // beyond the targeting range (12).
    aim(&mut world, &reg, [19, 10, 0]);
    let t0 = world.game_turn;
    let msgs = enter(&mut world, &reg);
    assert!(!has_delta(&msgs), "an out-of-range throw spends no turn");
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(carried_count(&world, &reg, "rock"), 2, "the rock was not thrown");
    assert!(
        last_log(&world).contains("too far"),
        "refusal names the range: {}",
        last_log(&world)
    );
    assert_eq!(state_name(&world), "gameplay", "targeting closed on refusal");
}

#[test]
fn m2_throw_refused_when_nothing_carried() {
    let (mut world, reg) = build("m2_refusals");
    // The refusals scene DOES carry a Glock; drop it first
    // so the hands are truly empty, then 't' must refuse.
    verb_pick(&mut world, &reg, 'd', "glock");
    assert_eq!(carried_count(&world, &reg, "glock_19"), 0);
    let t0 = world.game_turn;
    key(&mut world, &reg, 't');
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay");
    assert_eq!(last_log(&world), "You don't have any items to throw.");
}

#[test]
fn m2_fire_consumes_ammo_and_hits() {
    let (mut world, reg) = build("m2_yard");
    // Wield the Glock first (one turn; the zombie may step
    // closer during it, so its position is read fresh).
    verb_pick(&mut world, &reg, 'w', "glock");
    key(&mut world, &reg, 'f');
    assert_eq!(state_name(&world), "targeting", "'f' with a loaded gun opens targeting");
    let zpos = world.entity_pos(zombie_id(&world, &reg)).expect("zombie pos");
    let hp0 = zombie_hp(&world, &reg);
    aim(&mut world, &reg, zpos);
    let t0 = world.game_turn;
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "firing flushes a turn");
    assert!(has_effects(&msgs), "a hit queues the HitFlash effect");
    assert_eq!(world.game_turn, t0 + 1, "one turn to fire");
    assert_eq!(
        carried_count(&world, &reg, "9mm"),
        11,
        "exactly one round was consumed (12 -> 11)"
    );
    assert_eq!(
        zombie_hp(&world, &reg),
        hp0 - 8,
        "the shot hits for the fixed player-attack damage"
    );
}

#[test]
fn m2_fire_refused_without_a_gun() {
    let (mut world, reg) = build("m2_yard");
    let t0 = world.game_turn;
    let msgs = key(&mut world, &reg, 'f');
    assert!(!has_delta(&msgs), "the refusal spends no turn");
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay", "no targeting opened");
    assert!(
        last_log(&world).contains("gun") || last_log(&world).contains("ranged"),
        "refusal names the missing gun: {}",
        last_log(&world)
    );
}

#[test]
fn m2_fire_refused_without_ammo() {
    let (mut world, reg) = build("m2_yard");
    verb_pick(&mut world, &reg, 'w', "glock");
    // Burn all 12 rounds at an empty tile east of the player
    // (each shot is a turn; the zombie closes in meanwhile —
    // irrelevant to the assertion).
    for _ in 0..12 {
        key(&mut world, &reg, 'f');
        aim(&mut world, &reg, [8, 10, 0]);
        enter(&mut world, &reg);
    }
    assert_eq!(carried_count(&world, &reg, "9mm"), 0, "all rounds spent");
    let t0 = world.game_turn;
    let msgs = key(&mut world, &reg, 'f');
    assert!(!has_delta(&msgs), "the no-ammo refusal spends no turn");
    assert_eq!(world.game_turn, t0, "no turn spent");
    assert_eq!(state_name(&world), "gameplay", "no targeting opened");
    assert!(
        last_log(&world).contains("ammunition") || last_log(&world).contains("ammo"),
        "refusal names the missing ammo: {}",
        last_log(&world)
    );
}

// ---------------------------------------------------------------------
// Item-action menu (Enter in Inventory)
// ---------------------------------------------------------------------

#[test]
fn m2_item_action_menu_executes_wear() {
    let (mut world, reg) = build("m2_yard");
    let tshirt = item_id(&reg, "tshirt");
    key(&mut world, &reg, 'i');
    // Narrow the inventory to the t-shirt, then Enter opens
    // its action menu (map I8).
    key(&mut world, &reg, '/');
    for c in "t-shirt".chars() {
        key(&mut world, &reg, c);
    }
    enter(&mut world, &reg); // opens the action menu (the edit-aware filter applies)
    assert_eq!(state_name(&world), "item_action", "Enter opens the item-action menu");
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("W wear")),
        "the menu lists Wear for the wearable t-shirt:\n{}",
        rows.join("\n")
    );
    let t0 = world.game_turn;
    let msgs = key(&mut world, &reg, 'W'); // the menu's Wear hotkey
    assert!(has_delta(&msgs), "executing from the menu flushes a turn");
    assert_eq!(world.game_turn, t0 + 1, "one turn");
    assert_eq!(world.worn_items(), &[tshirt], "the menu's Wear executed");
    assert_eq!(state_name(&world), "gameplay", "execution closes the menus");
}

#[test]
fn m2_item_action_menu_for_plain_item_lists_only_applicable_verbs() {
    // The Glock is the plain item here: no verb summaries
    // and no producing recipe. (A rock would not serve —
    // the corpus's field_stone -> rock recipe makes it
    // honestly disassemblable, so its menu DOES list
    // Disassemble.)
    let (mut world, reg) = build("m2_yard");
    key(&mut world, &reg, 'i');
    key(&mut world, &reg, '/');
    for c in "glock".chars() {
        key(&mut world, &reg, c);
    }
    enter(&mut world, &reg);
    assert_eq!(state_name(&world), "item_action");
    let rows = world.ui_grid().row_strings();
    let menu_text = rows.join("\n");
    // Entries render as "{hotkey} {label}" (CDDA's uilist
    // shape); the prefixed forms keep these assertions off
    // the sidebar text behind the menu ("Weather",
    // "Weariness").
    assert!(menu_text.contains("w wield"), "a gun can be wielded:\n{menu_text}");
    assert!(menu_text.contains("t throw"), "a gun can be thrown:\n{menu_text}");
    assert!(menu_text.contains("d drop"), "a gun can be dropped:\n{menu_text}");
    assert!(!menu_text.contains("E eat"), "a gun has no Eat verb:\n{menu_text}");
    assert!(!menu_text.contains("W wear"), "a gun has no Wear verb:\n{menu_text}");
    assert!(!menu_text.contains("R read"), "a gun has no Read verb:\n{menu_text}");
    assert!(
        !menu_text.contains("D disassemble"),
        "a gun has no Disassemble verb (no recipe produces it):\n{menu_text}"
    );
    assert!(
        !menu_text.contains("a activate"),
        "a gun has no Activate verb (no use action):\n{menu_text}"
    );
}

#[test]
fn m2_item_action_menu_esc_returns_to_inventory() {
    let (mut world, reg) = build("m2_yard");
    key(&mut world, &reg, 'i');
    enter(&mut world, &reg); // action menu for the cursor row
    assert_eq!(state_name(&world), "item_action");
    world.apply_input(&reg, &esc_input());
    assert_eq!(state_name(&world), "inventory", "Esc steps back to the inventory");
    world.apply_input(&reg, &esc_input());
    assert_eq!(state_name(&world), "gameplay", "Esc again closes to gameplay");
}

// ---------------------------------------------------------------------
// Wait / Sleep picker
// ---------------------------------------------------------------------

#[test]
fn m2_wait_picker_advances_clock() {
    let (mut world, reg) = build("m2_yard");
    key(&mut world, &reg, '|');
    assert_eq!(state_name(&world), "wait_menu", "'|' opens the wait picker");
    let t0 = world.game_turn;
    let msgs = key(&mut world, &reg, '2'); // "Wait 60 heartbeats" = 1 minute
    assert!(has_delta(&msgs), "waiting flushes the elapsed turns");
    assert_eq!(world.game_turn, t0 + 60, "the clock advanced by the chosen minute");
    assert_eq!(state_name(&world), "gameplay", "the picker closed");
}

#[test]
fn m2_sleep_picker_advances_clock_as_long_wait() {
    let (mut world, reg) = build("m2_yard");
    key(&mut world, &reg, '$');
    assert_eq!(state_name(&world), "wait_menu", "'$' opens the sleep picker");
    let t0 = world.game_turn;
    key(&mut world, &reg, '3'); // 5 minutes
    assert_eq!(world.game_turn, t0 + 300, "sleep advances the clock like a long wait");
    // The yard zombie reaches the sleeper and its hits
    // now log (HUD redesign combat lines), so the sleep
    // line is in the log but not necessarily last.
    assert!(
        world.messages.iter().any(|m| m.text.contains("asleep")),
        "sleep logs: {}",
        last_log(&world)
    );
    assert_eq!(state_name(&world), "gameplay");
}

// ---------------------------------------------------------------------
// Views: sidebar wield line, extended-description lines
// ---------------------------------------------------------------------

#[test]
fn m2_views_show_wielded_and_worn() {
    let (mut world, reg) = build("m2_yard");
    verb_pick(&mut world, &reg, 'w', "glock");
    verb_pick(&mut world, &reg, 'W', "t-shirt");
    // Sidebar (S6): the wield line names the wielded item.
    world.refresh_ui(&reg);
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("Wielding: Glock carry pistol")),
        "sidebar wield line:\n{}",
        rows.join("\n")
    );
    // Extended description of the player (P5's declared
    // lines): Wielding / Wearing from short_description_parts.
    key(&mut world, &reg, ';');
    key(&mut world, &reg, 'e');
    assert_eq!(state_name(&world), "extended_desc");
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("Wielding: Glock carry pistol")),
        "creature tab wielding line:\n{}",
        rows.join("\n")
    );
    assert!(
        rows.iter().any(|r| r.contains("Wearing: t-shirt")),
        "creature tab wearing line:\n{}",
        rows.join("\n")
    );
}

// ---------------------------------------------------------------------
// Combat effects (slice 3): fire / throw projectile emission
// ---------------------------------------------------------------------

#[test]
fn m2_fire_hit_carries_muzzle_and_projectile() {
    let (mut world, reg) = build("m2_yard");
    // Wield the Glock first (one turn; the zombie closes in
    // meanwhile, so its position is read fresh).
    verb_pick(&mut world, &reg, 'w', "glock");
    key(&mut world, &reg, 'f');
    assert_eq!(state_name(&world), "targeting", "'f' with a loaded gun opens targeting");
    let ppos = world.player_pos().expect("player");
    let zpos = world.entity_pos(zombie_id(&world, &reg)).expect("zombie pos");
    let hp0 = zombie_hp(&world, &reg);
    aim(&mut world, &reg, zpos);
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "firing flushes a turn");
    let events = effect_events(&msgs);
    // Muzzle flash at the shooter, then the tracer to the
    // impact tile, then the hit flash — one flush, in flight
    // order. The muzzle carries the shot direction (from =
    // shooter, to = target) so the engine seats the star
    // forward of the shooter; the hit flash is delayed by
    // the flight time, so it starts when the bullet arrives.
    let muzzle: Vec<_> = events
        .iter()
        .filter(|e| e.effect_id.as_deref() == Some("muzzle_flash"))
        .collect();
    assert_eq!(muzzle.len(), 1, "exactly one muzzle flash: {events:?}");
    assert_eq!(ev_pos(muzzle[0], true), ppos, "muzzle flash starts at the shooter");
    assert_eq!(ev_pos(muzzle[0], false), zpos, "muzzle flash points at the target");
    let shots: Vec<_> = events
        .iter()
        .filter(|e| e.kind == EffectKind::Projectile
            && e.effect_id.as_deref() == Some("bullet"))
        .collect();
    assert_eq!(shots.len(), 1, "exactly one projectile event per shot: {events:?}");
    assert_eq!(ev_pos(shots[0], true), ppos, "the shot starts at the shooter");
    assert_eq!(ev_pos(shots[0], false), zpos, "the shot ends at the impact tile");
    let want_ms = ((flight_len(ppos, zpos) * 35.0) as u32).clamp(80, 400);
    assert_eq!(
        shots[0].duration_ms, want_ms,
        "bullet duration is ~35 ms/tile, clamped to [80, 400]"
    );
    assert!(
        events.iter().any(|e| e.kind == EffectKind::HitFlash
            && ev_pos(e, false) == zpos
            && e.delay_ms == want_ms),
        "the hit flash rides the flush, delayed by the flight time: {events:?}"
    );
    assert_eq!(zombie_hp(&world, &reg), hp0 - 8, "the shot still hits");
    assert_eq!(carried_count(&world, &reg, "9mm"), 11, "one round spent");
}

#[test]
fn m2_fire_point_blank_miss_still_draws_flight() {
    let (mut world, reg) = build("m2_yard");
    verb_pick(&mut world, &reg, 'w', "glock");
    key(&mut world, &reg, 'f');
    // One tile west: empty, so a miss — but the round is spent
    // and the flight must still draw.
    let ppos = world.player_pos().expect("player");
    let target = [ppos[0] - 1, ppos[1], ppos[2]];
    aim(&mut world, &reg, target);
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "a miss still spends the turn");
    let events = effect_events(&msgs);
    let shots: Vec<_> = events
        .iter()
        .filter(|e| e.kind == EffectKind::Projectile
            && e.effect_id.as_deref() == Some("bullet"))
        .collect();
    assert_eq!(shots.len(), 1, "a miss draws its flight: {events:?}");
    assert_eq!(ev_pos(shots[0], true), ppos);
    assert_eq!(ev_pos(shots[0], false), target);
    assert_eq!(
        shots[0].duration_ms, 80,
        "a 1-tile shot clamps to the 80 ms floor"
    );
    assert!(
        events.iter().any(|e| e.effect_id.as_deref() == Some("muzzle_flash")
            && ev_pos(e, true) == ppos
            && ev_pos(e, false) == target),
        "the muzzle flash fires on a miss too, pointed at the target: {events:?}"
    );
    assert!(
        !events.iter().any(|e| e.kind == EffectKind::HitFlash),
        "no hit flash on a miss: {events:?}"
    );
    assert_eq!(carried_count(&world, &reg, "9mm"), 11, "the round is spent");
}

#[test]
fn m2_fire_long_shot_clamps_duration() {
    let (mut world, reg) = build("m2_yard");
    verb_pick(&mut world, &reg, 'w', "glock");
    key(&mut world, &reg, 'f');
    // 12 tiles east, the targeting range cap: the shot passes
    // the chasing zombie's tile (the sim has no blocking
    // model — only a creature ON the target tile is hit) and
    // lands on empty ground.
    let ppos = world.player_pos().expect("player");
    let target = [ppos[0] + 12, ppos[1], ppos[2]];
    let hp0 = zombie_hp(&world, &reg);
    aim(&mut world, &reg, target);
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "the long shot spends a turn");
    let events = effect_events(&msgs);
    let shots: Vec<_> = events
        .iter()
        .filter(|e| e.kind == EffectKind::Projectile
            && e.effect_id.as_deref() == Some("bullet"))
        .collect();
    assert_eq!(shots.len(), 1, "one projectile event: {events:?}");
    // Slice 9 dispersion: the unaimed round misses the
    // target tile perpendicular to the shot line (seeded
    // impact (17,7) for target (17,10)); the flight
    // duration still clamps by target distance.
    let impact = ev_pos(shots[0], false);
    assert_eq!(impact[0], target[0], "miss offsets perpendicular (x kept)");
    assert_ne!(impact, target, "unaimed long shot misses the tile");
    assert_eq!(
        shots[0].duration_ms, 400,
        "12 tiles at 35 ms/tile would be 420 ms — clamped to 400"
    );
    assert_eq!(
        zombie_hp(&world, &reg),
        hp0,
        "the passed-through zombie is unhit (no blocking model)"
    );
}

#[test]
fn m2_throw_carries_projectile() {
    let (mut world, reg) = build("m2_yard");
    let hp0 = zombie_hp(&world, &reg);
    let zpos = world.entity_pos(zombie_id(&world, &reg)).expect("zombie pos");
    let ppos = world.player_pos().expect("player");
    key(&mut world, &reg, 't');
    pick_via_filter(&mut world, &reg, "rock");
    aim(&mut world, &reg, zpos);
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "throwing flushes a turn");
    let events = effect_events(&msgs);
    let thrown: Vec<_> = events
        .iter()
        .filter(|e| e.kind == EffectKind::Projectile
            && e.effect_id.as_deref() == Some("thrown"))
        .collect();
    assert_eq!(thrown.len(), 1, "exactly one thrown-projectile event: {events:?}");
    assert_eq!(ev_pos(thrown[0], true), ppos, "the throw starts at the player");
    assert_eq!(ev_pos(thrown[0], false), zpos, "the throw ends at the impact tile");
    assert_eq!(
        thrown[0].duration_ms,
        (flight_len(ppos, zpos).ceil() as u32 * 80).max(80),
        "a thrown item flies ~80 ms/tile (slower than a bullet)"
    );
    assert!(
        events.iter().any(|e| e.kind == EffectKind::HitFlash
            && ev_pos(e, false) == zpos
            && e.delay_ms == (flight_len(ppos, zpos).ceil() as u32 * 80).max(80)),
        "the hit flash rides a hitting throw, delayed by the flight time: {events:?}"
    );
    assert_eq!(zombie_hp(&world, &reg), hp0 - 8, "the throw still hits");
}

#[test]
fn m2_throw_to_empty_tile_carries_projectile() {
    let (mut world, reg) = build("m2_yard");
    key(&mut world, &reg, 't');
    pick_via_filter(&mut world, &reg, "rock");
    let ppos = world.player_pos().expect("player");
    let target = [7, 12, 0];
    aim(&mut world, &reg, target);
    let msgs = enter(&mut world, &reg);
    assert!(has_delta(&msgs), "the throw spends a turn");
    let events = effect_events(&msgs);
    let thrown: Vec<_> = events
        .iter()
        .filter(|e| e.kind == EffectKind::Projectile
            && e.effect_id.as_deref() == Some("thrown"))
        .collect();
    assert_eq!(thrown.len(), 1, "a throw to empty ground draws its flight: {events:?}");
    assert_eq!(ev_pos(thrown[0], true), ppos);
    assert_eq!(ev_pos(thrown[0], false), target);
    assert_eq!(
        thrown[0].duration_ms,
        (flight_len(ppos, target).ceil() as u32 * 80).max(80),
        "duration follows the flight length"
    );
    assert!(
        !events.iter().any(|e| e.kind == EffectKind::HitFlash),
        "no hit flash on an empty-tile throw: {events:?}"
    );
}
