//! Worn-equipment overlay sync gate (2026-12-23).
//!
//! The engine composites entity overlays over the base
//! sprite and the equipment-screen doll already derives
//! `overlay_male_worn_<id>` / `overlay_male_wielded_<id>`
//! from live worn/wielded state, but the sim's in-world
//! player entity never synced those ids onto the wire:
//! entity overlays were scene-authored statics only, so
//! wearing / taking off / wielding never changed the
//! player billboard. This gate drives the real wear /
//! wield / take-off verbs (m2_yard, the m2_gate scene)
//! and asserts the Snapshot/Delta entity overlays track
//! the equipment state, that scene-authored
//! non-equipment overlays (mut_base) are preserved ahead
//! of worn gear, and that hidden pieces and the female
//! sprite prefix behave like the doll.
//!
//! Failing-first record (2026-12-23, unmodified code):
//! 0 passed / 3 failed — the wear turn's Delta carried
//! only the zombie's entity update (no player update at
//! all), the female/hidden flush produced no Delta, and
//! the stale authored worn overlay survived into the
//! Snapshot next to mut_base.

use std::path::PathBuf;

use proto::{EntityT, InputKind, InputT, MessageT};
use sim::{DefRegistry, Kind, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

const KEY_ENTER: i32 = 0x1002;

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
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

/// Build a world WITHOUT sending the initial Snapshot, so
/// tests can assert on it (and seed authored state first).
fn build(scene_name: &str) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
    let world = World::from_scene(&reg, &scene).expect("world builds");
    (world, reg)
}

fn key(world: &mut World, reg: &DefRegistry, c: char) -> Vec<MessageT> {
    world.apply_input(reg, &key_input(c))
}

/// Open the verb selector on `verb_key` and pick the stack
/// whose display name contains `filter` (the m2_gate
/// drive: `/` filter, type, one Enter confirms).
fn verb_pick(world: &mut World, reg: &DefRegistry, verb_key: char, filter: &str) -> Vec<MessageT> {
    key(world, reg, verb_key);
    key(world, reg, '/');
    for c in filter.chars() {
        key(world, reg, c);
    }
    world.apply_input(reg, &enter_input())
}

fn overlays_of(e: &EntityT) -> Vec<String> {
    e.overlays.clone().unwrap_or_default()
}

/// The player entity's overlays in a Snapshot's entity list.
fn snapshot_player_overlays(world: &World, entities: &[EntityT]) -> Vec<String> {
    let pid = world.player_id.expect("scene has a player");
    let e = entities
        .iter()
        .find(|e| e.id == pid)
        .expect("player in snapshot entities");
    overlays_of(e)
}

/// The player entity's overlays in the Delta entity
/// updates of a flush; panics when the flush carries no
/// player update (the pre-fix failure shape for wear /
/// wield turns whose only wire-visible change is the
/// overlay list).
fn delta_player_overlays(world: &World, msgs: &[MessageT]) -> Vec<String> {
    let pid = world.player_id.expect("scene has a player");
    for m in msgs {
        if let MessageT::Delta(d) = m {
            if let Some(e) = d
                .entity_updates
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .find(|e| e.id == pid)
            {
                return overlays_of(e);
            }
        }
    }
    panic!("flush carries no Delta player entity update: {msgs:?}");
}

fn item_id(reg: &DefRegistry, sid: &str) -> u32 {
    let id = reg.id_of(Kind::Item, sid);
    assert_ne!(id, 0, "item def {sid} exists");
    id
}

#[test]
fn worn_and_wielded_overlays_sync_to_wire() {
    let (mut world, reg) = build("m2_yard");

    // (a) Nothing worn/wielded at spawn: the initial
    // Snapshot's player entity carries no overlays.
    let snap = world.snapshot(&reg);
    assert_eq!(
        snapshot_player_overlays(&world, snap.entities.as_deref().unwrap_or(&[])),
        Vec::<String>::new(),
        "initial snapshot: no equipment overlays"
    );

    // (b) Wear the t-shirt through the real verb: the
    // turn's Delta player update carries the worn overlay.
    let msgs = verb_pick(&mut world, &reg, 'W', "t-shirt");
    assert!(world.is_worn(item_id(&reg, "tshirt")), "t-shirt worn");
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        ["overlay_male_worn_tshirt"],
        "wear delta carries the worn overlay"
    );

    // Wield the Glock: wielded overlay lands after worn.
    let msgs = verb_pick(&mut world, &reg, 'w', "glock");
    assert_eq!(world.wielded_item(), Some(item_id(&reg, "glock_19")));
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        ["overlay_male_worn_tshirt", "overlay_male_wielded_glock_19"],
        "wield delta carries worn then wielded, in that order"
    );

    // A fresh Snapshot built now (the mirror-invariant
    // probe) agrees with the delta-fed state.
    let snap = world.build_snapshot(&reg, 999, world.epoch);
    assert_eq!(
        snapshot_player_overlays(&world, snap.entities.as_deref().unwrap_or(&[])),
        ["overlay_male_worn_tshirt", "overlay_male_wielded_glock_19"],
        "build_snapshot derives the same overlays"
    );

    // (c) Take the t-shirt off: a later delta removes the
    // worn overlay, the wielded one stays.
    let msgs = verb_pick(&mut world, &reg, 'T', "t-shirt");
    assert!(world.worn_items().is_empty(), "t-shirt taken off");
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        ["overlay_male_wielded_glock_19"],
        "take-off delta removes the worn overlay"
    );

    // Unwield (empty-hands row): overlays empty again.
    key(&mut world, &reg, 'w');
    let msgs = world.apply_input(&reg, &enter_input());
    assert_eq!(world.wielded_item(), None, "hands empty");
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        Vec::<String>::new(),
        "unwield delta clears the last overlay"
    );
}

#[test]
fn scene_authored_overlay_preserved_ahead_of_worn() {
    // roofed_house_implicit authors overlays = ["mut_base"]
    // on the player spawn (mutation/effect stand-in).
    let (mut world, reg) = build("roofed_house_implicit");
    let pid = world.player_id.expect("player");
    // A stale authored equipment overlay must NOT survive:
    // equipment overlays come from live state only.
    let player = world
        .entities
        .iter_mut()
        .find(|e| e.id == pid)
        .expect("player entity");
    player
        .overlays
        .get_or_insert_with(Vec::new)
        .push("overlay_male_worn_kevlar".to_string());

    let snap = world.snapshot(&reg);
    assert_eq!(
        snapshot_player_overlays(&world, snap.entities.as_deref().unwrap_or(&[])),
        ["mut_base"],
        "authored mut_base kept, stale authored worn overlay dropped"
    );

    // (d) Wear kevlar: mut_base stays ahead of the worn
    // overlay (CDDA order: mutation/effect, then worn).
    let kevlar = item_id(&reg, "kevlar");
    world.carried_add(kevlar);
    world.set_worn(kevlar, true);
    let msgs = world.compose_flush_pub(&reg);
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        ["mut_base", "overlay_male_worn_kevlar"],
        "mut_base preserved ahead of worn kevlar"
    );

    // Take it off: back to mut_base alone.
    world.set_worn(kevlar, false);
    let msgs = world.compose_flush_pub(&reg);
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        ["mut_base"],
        "take-off restores mut_base alone"
    );
}

#[test]
fn female_prefix_and_hidden_piece() {
    let (mut world, reg) = build("m2_yard");
    let pid = world.player_id.expect("player");
    // A scene can override the avatar sprite; the overlay
    // gender prefix follows it.
    world
        .entities
        .iter_mut()
        .find(|e| e.id == pid)
        .expect("player entity")
        .sprite_id = Some("player_female".to_string());
    world.snapshot(&reg);

    let kevlar = item_id(&reg, "kevlar");
    world.carried_add(kevlar);
    world.set_worn(kevlar, true);
    world.set_wielded(Some(item_id(&reg, "hammer")));
    let msgs = world.compose_flush_pub(&reg);
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        ["overlay_female_worn_kevlar", "overlay_female_wielded_hammer"],
        "female sprite -> overlay_female_* ids"
    );

    // A hidden worn piece (TOGGLE_CLOTH) drops out of the
    // overlay list, exactly as on the equipment doll.
    world.set_worn_hidden(kevlar, true);
    let msgs = world.compose_flush_pub(&reg);
    assert_eq!(
        delta_player_overlays(&world, &msgs),
        ["overlay_female_wielded_hammer"],
        "hidden worn piece contributes no overlay"
    );
}
