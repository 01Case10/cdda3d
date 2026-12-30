//! First-person Phase 3 live-controls gate (plan Phase 3
//! exit gate, as far as the VM allows): the Options row
//! persistence/wire contract (the wall-panels shape), and
//! a scripted sim session driven exactly as the live
//! window drives it — camera-relative arrow codes from
//! `fp_live` at a seated heading, letter keys raw —
//! walking into a building through a door it opens with
//! a camera-relative direction prompt, climbing stairs,
//! opening a menu and returning, without orbit. Pointer
//! lock / mouse-look / the live window are PC-only
//! (UNVERIFIED list in the Phase 3 report); their pure
//! decisions are unit-tested in `fp_live` and the bin's
//! key-routing tests.

use std::path::PathBuf;

use engine::fp_live::{
    camera_relative_delta, direction_key_code, pointer_lock_desired, AnchorFollow, FpLive,
    RelativeDir,
};
use engine::video::{
    first_person_effective_from, first_person_env_override_from, first_person_from_wire,
    first_person_to_wire, validate_request, video_state, VideoSettings, WindowMode,
};
use glam::Vec3;
use proto::{FirstPersonMode, InputKind, InputT, UiMode};
use sim::{DefRegistry, Scene, World};

#[test]
fn first_person_default_off_and_persistence_round_trip() {
    // Default OFF: adding the row must not flip orbit.
    assert!(!VideoSettings::default().first_person);
    // Absent (settings file predating the row) = off.
    assert!(!VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).first_person);
    // Explicit values round-trip; wrong-typed falls back.
    assert!(VideoSettings::from_json(r#"{"first_person":true}"#).first_person);
    assert!(!VideoSettings::from_json(r#"{"first_person":false}"#).first_person);
    assert!(!VideoSettings::from_json(r#"{"first_person":"on"}"#).first_person);
}

#[test]
fn first_person_env_override_beats_menu_both_ways() {
    assert!(!first_person_effective_from(
        true,
        first_person_env_override_from(Some("0"))
    ));
    assert!(first_person_effective_from(
        false,
        first_person_env_override_from(Some("1"))
    ));
    assert!(first_person_effective_from(true, None));
    assert!(!first_person_effective_from(false, None));
    assert_eq!(first_person_env_override_from(Some("banana")), None);
    assert!(first_person_effective_from(
        true,
        first_person_env_override_from(Some("banana"))
    ));
}

#[test]
fn first_person_wire_pick_echo_and_old_sender() {
    for on in [true, false] {
        assert_eq!(first_person_from_wire(first_person_to_wire(on)), Some(on));
    }
    assert_eq!(first_person_from_wire(FirstPersonMode::Unspecified), None);

    let current = VideoSettings {
        first_person: true,
        ..VideoSettings::default()
    };
    let kept = validate_request(
        current,
        WindowMode::Windowed,
        (1280, 720),
        None,
        None,
        None,
        None,
        None,
            None,
        None,
        &[],
    );
    assert!(kept.first_person, "old sender cannot reset first person");
    let picked = validate_request(
        current,
        WindowMode::Windowed,
        (1280, 720),
        None,
        None,
        None,
        None,
        Some(false),
            None,
        None,
        &[],
    );
    assert!(!picked.first_person);
    assert_eq!(
        video_state(&current, &[], None, None).first_person,
        FirstPersonMode::On
    );
    assert_eq!(
        video_state(&VideoSettings::default(), &[], None, None).first_person,
        FirstPersonMode::Off
    );
}

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}

fn key_code_input(code: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = code;
    input.pressed = true;
    input
}

/// The exit-gate walk. Heading is seated south (180°) the
/// whole way, as if the player mouse-turned to face the
/// door: forward = south, back = north, left = east,
/// right = west. Every movement press is the code the
/// live window would forward for that arrow at that
/// heading; letters ('o' open, '<' ascend, 'i'
/// inventory) go raw, exactly as Phase 3 leaves them.
#[test]
fn fp_exit_gate_walk_door_stairs_menu() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("multistorey")).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);

    // Player starts on stair B's ground tile (7,7,0),
    // inside the building; the closed door is (5,9,0) in
    // the south wall.
    assert_eq!(world.player_pos(), Some([7, 7, 0]));
    assert_eq!(world.ui.mode(), UiMode::MapInput);

    let heading = 180.0;
    let mut live = FpLive::new();
    live.heading_deg = heading;
    let mut now_ms = 0u64;
    // Confirm the starting tile (first seating snaps).
    let anchor = |pos: [i32; 3]| {
        Vec3::new(
            pos[0] as f32 + 0.5,
            pos[2] as f32 * 3.0 + 1.0,
            -(pos[1] as f32 + 0.5),
        )
    };
    assert_eq!(
        live.confirm_tile([7, 7, 0], anchor([7, 7, 0]), now_ms),
        AnchorFollow::Snap
    );

    // One camera-relative arrow press + the publish
    // confirmation the live loop would seat.
    let mut step = |world: &mut World, rel: RelativeDir| -> AnchorFollow {
        let code = direction_key_code(camera_relative_delta(heading, rel));
        world.apply_input(&reg, &key_code_input(code));
        now_ms += 1000;
        let pos = world.player_pos().expect("player pos");
        live.confirm_tile(pos, anchor(pos), now_ms)
    };
    const FWD: RelativeDir = RelativeDir { forward: 1, right: 0 };
    const BACK: RelativeDir = RelativeDir { forward: -1, right: 0 };
    const RIGHT: RelativeDir = RelativeDir { forward: 0, right: 1 };
    const LEFT: RelativeDir = RelativeDir { forward: 0, right: -1 };

    // South to (7,8), west twice to (5,8), in front of
    // the closed door. Each confirmed one-tile move
    // glides.
    assert_eq!(step(&mut world, FWD), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([7, 8, 0]));
    assert_eq!(step(&mut world, LEFT), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([6, 8, 0]));
    assert_eq!(step(&mut world, LEFT), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([5, 8, 0]));

    // Open the door: 'o' raw, then the camera-relative
    // forward direction answers the prompt (south).
    world.apply_input(&reg, &key_code_input('o' as i32));
    let code = direction_key_code(camera_relative_delta(heading, FWD));
    world.apply_input(&reg, &key_code_input(code));
    assert_eq!(world.player_pos(), Some([5, 8, 0]), "opening is not a move");

    // Forward through the doorway, then out of the
    // building to (5,10).
    assert_eq!(step(&mut world, FWD), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([5, 9, 0]), "through the open door");
    // Blocked: strafe right (east) into the south wall —
    // no move, camera stays.
    assert_eq!(step(&mut world, RIGHT), AnchorFollow::Stay);
    assert_eq!(world.player_pos(), Some([5, 9, 0]), "wall blocks");
    assert_eq!(step(&mut world, FWD), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([5, 10, 0]), "outside");

    // Back inside and east/north to the stairs (7,7).
    assert_eq!(step(&mut world, BACK), AnchorFollow::Glide);
    assert_eq!(step(&mut world, BACK), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([5, 8, 0]));
    assert_eq!(step(&mut world, RIGHT), AnchorFollow::Glide);
    assert_eq!(step(&mut world, RIGHT), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([7, 8, 0]));
    assert_eq!(step(&mut world, BACK), AnchorFollow::Glide);
    assert_eq!(world.player_pos(), Some([7, 7, 0]));

    // Climb: '<' raw. A z change snaps the camera.
    world.apply_input(&reg, &key_code_input('<' as i32));
    assert_eq!(world.player_pos(), Some([7, 7, 1]), "upstairs");
    now_ms += 1000;
    assert_eq!(
        live.confirm_tile([7, 7, 1], anchor([7, 7, 1]), now_ms),
        AnchorFollow::Snap
    );

    // Menu and return, still in FP: inventory is UiInput
    // (pointer released, cursor keys raw), Esc returns
    // to MapInput (pointer re-locks). Heading and tile
    // never changed — no orbit anywhere in the walk.
    assert!(pointer_lock_desired(true, world.ui.mode() == UiMode::MapInput, true, false));
    world.apply_input(&reg, &key_code_input('i' as i32));
    assert_eq!(world.ui.mode(), UiMode::UiInput, "inventory is UiInput");
    assert!(!pointer_lock_desired(true, world.ui.mode() == UiMode::MapInput, true, false));
    world.apply_input(&reg, &key_code_input(ui_share::input::KEY_ESCAPE));
    assert_eq!(world.ui.mode(), UiMode::MapInput, "Esc returns to gameplay");
    assert!(pointer_lock_desired(true, world.ui.mode() == UiMode::MapInput, true, false));
    assert_eq!(world.player_pos(), Some([7, 7, 1]));
    assert_eq!(live.heading_deg, heading);
    assert_eq!(live.tile, Some([7, 7, 1]));
}

// ---------------------------------------------------------------------
// Phase 3b: WASD control scheme (plan Phase 3b exit gate:
// every chord costs exactly one turn, Classic behaves as
// before — the Classic half is pinned by the bin routing
// tests + goldens; here: setting persistence/wire/env, and
// a scripted sim session driven by the chord machine
// exactly as the live window drives it).
// ---------------------------------------------------------------------

use engine::video::{
    control_scheme_effective_from, control_scheme_env_override_from, control_scheme_from_wire,
    control_scheme_to_wire,
};
use engine::wasd::{ChordMachine, ControlScheme, WasdKey, WasdRemaps};
use proto::ControlSchemeMode;

#[test]
fn control_scheme_default_classic_and_persistence_round_trip() {
    // Default Classic: adding the row must not change
    // today's keys.
    assert_eq!(
        VideoSettings::default().control_scheme,
        ControlScheme::Classic
    );
    assert_eq!(VideoSettings::default().wasd_remaps, WasdRemaps::default());
    // Absent (settings file predating the row) = Classic.
    assert_eq!(
        VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).control_scheme,
        ControlScheme::Classic
    );
    // Setting survives restart: save -> load round-trip
    // with WASD + rebound keys + a tuned chord window.
    let dir = std::env::temp_dir().join(format!(
        "cdda-voxel-wasd-gate-{}",
        std::process::id()
    ));
    let path = dir.join("settings.json");
    let settings = VideoSettings {
        control_scheme: ControlScheme::Wasd,
        wasd_remaps: WasdRemaps {
            wield: 'u',
            apply: 'i',
            smash: 'o',
            drop: 'p',
        },
        wasd_chord_window_ms: 90,
        ..VideoSettings::default()
    };
    engine::video::save(&path, &settings).expect("save settings");
    assert_eq!(engine::video::load(Some(&path)), settings);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn control_scheme_env_override_and_wire() {
    assert_eq!(
        control_scheme_effective_from(
            ControlScheme::Wasd,
            control_scheme_env_override_from(Some("classic"))
        ),
        ControlScheme::Classic
    );
    assert_eq!(
        control_scheme_effective_from(
            ControlScheme::Classic,
            control_scheme_env_override_from(Some("wasd"))
        ),
        ControlScheme::Wasd
    );
    assert_eq!(control_scheme_env_override_from(Some("banana")), None);
    for scheme in [ControlScheme::Classic, ControlScheme::Wasd] {
        assert_eq!(
            control_scheme_from_wire(control_scheme_to_wire(scheme)),
            Some(scheme)
        );
    }
    assert_eq!(
        control_scheme_from_wire(ControlSchemeMode::Unspecified),
        None
    );
    // Old sender (Unspecified pick) cannot reset the
    // scheme or the hand-set remaps; the echo carries
    // the confirmed scheme.
    let current = VideoSettings {
        control_scheme: ControlScheme::Wasd,
        wasd_remaps: WasdRemaps {
            wield: 'u',
            ..WasdRemaps::default()
        },
        ..VideoSettings::default()
    };
    let kept = validate_request(
        current,
        WindowMode::Windowed,
        (1280, 720),
        None,
        None,
        None,
        None,
        None,
            None,
        None,
        &[],
    );
    assert_eq!(kept.control_scheme, ControlScheme::Wasd);
    assert_eq!(kept.wasd_remaps.wield, 'u');
    assert_eq!(
        video_state(&current, &[], None, None).control_scheme,
        ControlSchemeMode::Wasd
    );
    assert_eq!(
        video_state(&VideoSettings::default(), &[], None, None).control_scheme,
        ControlSchemeMode::Classic
    );
}

/// The exit-gate session: chord machine + sim, heading
/// north unless stated. Every code the machine emits is
/// applied to the sim exactly as the live window would
/// forward it, and each application is the publish that
/// answers the machine (`reply`).
#[test]
fn wasd_chord_costs_exactly_one_turn_and_answers_prompts() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("multistorey")).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    assert_eq!(world.player_pos(), Some([7, 7, 0]));
    assert_eq!(world.ui.mode(), UiMode::MapInput);

    let mut machine = ChordMachine::new(60);
    let mut now_ms = 0u64;
    // Apply every emitted code to the sim; returns how
    // many codes were sent.
    let mut apply = |world: &mut World, codes: Vec<i32>| -> usize {
        let n = codes.len();
        for code in codes {
            world.apply_input(&reg, &key_code_input(code));
        }
        n
    };

    // W then D inside the window at north heading: ONE
    // diagonal code, ONE tile NW (screen-right is west),
    // turn count +1 exactly.
    let turn_before = world.game_turn;
    assert!(machine.press(WasdKey::Forward, false, now_ms, 0.0).is_empty());
    now_ms += 30;
    let codes = machine.press(WasdKey::Right, false, now_ms, 0.0);
    assert_eq!(codes.len(), 1, "one diagonal code for the chord");
    assert_eq!(apply(&mut world, codes), 1);
    assert_eq!(world.player_pos(), Some([6, 6, 0]), "moved NW one tile");
    assert_eq!(
        world.game_turn,
        turn_before + 1,
        "chord costs exactly one turn"
    );
    // Staggered release before the reply: no extra step.
    now_ms += 20;
    assert!(machine.release(WasdKey::Right, now_ms, 0.0).is_empty());
    now_ms += 20;
    assert!(machine.release(WasdKey::Forward, now_ms, 0.0).is_empty());
    now_ms += 20;
    assert!(machine.reply(now_ms, 0.0).is_empty(), "no extra step");
    assert_eq!(world.player_pos(), Some([6, 6, 0]));
    assert_eq!(world.game_turn, turn_before + 1);

    // Held key repeats only after the sim answers: tap
    // S (back = south at north heading) and hold it.
    // The window expiry sends one step; no repeat until
    // the reply, then exactly one more.
    now_ms += 100;
    assert!(machine.press(WasdKey::Back, false, now_ms, 0.0).is_empty());
    now_ms += 60;
    let codes = machine.tick(now_ms, 0.0);
    assert_eq!(apply(&mut world, codes), 1);
    assert_eq!(world.player_pos(), Some([6, 7, 0]));
    let turn_before = world.game_turn;
    now_ms += 100;
    assert!(machine.tick(now_ms, 0.0).is_empty(), "no repeat before reply");
    let codes = machine.reply(now_ms, 0.0);
    assert_eq!(apply(&mut world, codes), 1, "one repeat on reply");
    assert_eq!(world.player_pos(), Some([6, 8, 0]));
    assert_eq!(world.game_turn, turn_before + 1);
    assert!(machine.release(WasdKey::Back, now_ms, 0.0).is_empty());
    assert!(machine.reply(now_ms, 0.0).is_empty());

    // Direction prompt answered by a chord: at (6,8),
    // `o` + W+A chord facing south (heading 180:
    // forward = south, screen-left = west, chord = SW)
    // opens the closed door at (5,9) diagonally.
    world.apply_input(&reg, &key_code_input('o' as i32));
    assert_eq!(world.ui.mode(), UiMode::MapInput, "prompt stays MapInput");
    now_ms += 100;
    assert!(machine.press(WasdKey::Forward, false, now_ms, 180.0).is_empty());
    now_ms += 30;
    let codes = machine.press(WasdKey::Left, false, now_ms, 180.0);
    assert_eq!(codes.len(), 1, "chord answers the prompt with one code");
    assert_eq!(apply(&mut world, codes), 1);
    assert_eq!(world.player_pos(), Some([6, 8, 0]), "opening is not a move");
    assert!(machine.release(WasdKey::Left, now_ms, 180.0).is_empty());
    assert!(machine.release(WasdKey::Forward, now_ms, 180.0).is_empty());
    assert!(machine.reply(now_ms, 180.0).is_empty());
    // The door is open: the same chord steps through
    // the doorway to (5,9).
    now_ms += 100;
    assert!(machine.press(WasdKey::Forward, false, now_ms, 180.0).is_empty());
    now_ms += 30;
    let codes = machine.press(WasdKey::Left, false, now_ms, 180.0);
    assert_eq!(apply(&mut world, codes), 1);
    assert_eq!(world.player_pos(), Some([5, 9, 0]), "through the open door");
    assert!(machine.release(WasdKey::Left, now_ms, 180.0).is_empty());
    assert!(machine.release(WasdKey::Forward, now_ms, 180.0).is_empty());
    assert!(machine.reply(now_ms, 180.0).is_empty());

    // Menus receive raw letters: inventory opens
    // (UiInput); the WASD + remap letters arrive raw
    // (the engine does not translate in UiInput — bin
    // routing test) and the menu does not interpret
    // them as movement or game actions: position and
    // turn are untouched, still in the menu. (This
    // scene's inventory is empty, so `j` has no cursor
    // to move; Options-cursor movement on raw `j` is
    // pinned by menu_view_gate.) Esc returns.
    world.apply_input(&reg, &key_code_input('i' as i32));
    assert_eq!(world.ui.mode(), UiMode::UiInput);
    let pos_before = world.player_pos();
    let turn_before = world.game_turn;
    for c in ['w', 'a', 's', 'd', 'h', 'j', 'k', 'l'] {
        world.apply_input(&reg, &key_code_input(c as i32));
        assert_eq!(world.ui.mode(), UiMode::UiInput, "raw {c} stays in menu");
    }
    assert_eq!(world.player_pos(), pos_before, "raw letters did not move");
    assert_eq!(world.game_turn, turn_before, "raw letters cost no turn");
    world.apply_input(&reg, &key_code_input(ui_share::input::KEY_ESCAPE));
    assert_eq!(world.ui.mode(), UiMode::MapInput);
}
