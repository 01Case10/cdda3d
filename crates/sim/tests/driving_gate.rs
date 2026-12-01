//! S9 gates (T13): driving — boarding, '^' control, pldrive
//! routing, per-second vehicle motion, riding, crashes.
//!
//! Grounding (0.I-1, the sim's pinned base): boarding via
//! VPFLAG_BOARDABLE (src/avatar_action.cpp:653-672), control
//! via `game::control_vehicle` + a CONTROLS part at the
//! player's mount (src/game.cpp:5931+, src/vehicle.cpp:279),
//! pldrive steering/throttle (src/handle_action.cpp:2360-2367,
//! 500-577; src/vehicle_move.cpp:1427+, 635+; steer_increment
//! 15_degrees and vmiph_per_tile 400.0, src/vehicle.h:88/86),
//! motion via `vehicle::gain_moves` (src/vehicle.cpp:6478+)
//! and `vehicle::move` (src/vehicle_move.cpp:~1837+). The
//! named simplifications (boardable-or-blocked passability,
//! folded engine-start, cruise caps, one thrust/drag rate,
//! no collision damage) are documented in rules.rs.
//!
//! Failing-first: verified by stashing the S9 change and
//! running this gate against the base 7fce6ab code — it
//! fails to compile with 36 errors, every one a missing S9
//! API (`player_in_vehicle`, `vehicle_velocity`,
//! `vehicle_part_with_flag_at`, ...), because pre-S9 there
//! is no '^' handling, no boarding, and VehiclePart defs
//! carried no flags.

use std::path::PathBuf;

use proto::{EffectKind, InputKind, InputT, MessageT, SnapshotT};
use sim::world::vehicle_precalc;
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

struct Driver {
    reg: DefRegistry,
    world: World,
    seq: u64,
    epoch: u64,
}

impl Driver {
    fn new(scene_name: &str) -> (Driver, SnapshotT) {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
        let mut world = World::from_scene(&reg, &scene).expect("world builds");
        let snap = world.snapshot(&reg);
        assert_eq!(snap.seq, 1);
        assert_eq!(snap.epoch, 1);
        (
            Driver {
                reg,
                world,
                seq: 1,
                epoch: 1,
            },
            snap,
        )
    }

    fn key(&mut self, c: char) -> Vec<MessageT> {
        let msgs = self.world.apply_input(&self.reg, &key_input(c));
        for m in &msgs {
            match m {
                MessageT::Delta(d) => {
                    assert_eq!(d.seq, self.seq + 1, "delta seq");
                    assert_eq!(d.epoch, self.epoch, "delta epoch");
                    self.seq = d.seq;
                }
                MessageT::Snapshot(s) => {
                    assert_eq!(s.seq, self.seq + 1, "snapshot seq");
                    self.seq = s.seq;
                    self.epoch = s.epoch;
                }
                MessageT::LightUpdate(lu) => {
                    assert_eq!(lu.seq, self.seq + 1, "light seq");
                    self.seq = lu.seq;
                }
                MessageT::EnvironmentUpdate(e) => {
                    assert_eq!(e.seq, self.seq + 1, "env seq");
                    self.seq = e.seq;
                }
                MessageT::Effects(fx) => {
                    assert_eq!(fx.seq, self.seq + 1, "effects seq");
                    self.seq = fx.seq;
                }
                MessageT::UiFrame(_) => {}
                other => panic!("a turn produced an unexpected message: {other:?}"),
            }
        }
        msgs
    }

    /// Board the driving_yard car and take control: two east
    /// steps (trunk, then seat/controls), then '^'.
    fn board_and_control(&mut self) {
        self.key('l');
        self.key('l');
        self.key('^');
        assert_eq!(self.world.player_controlling(), Some(CAR));
    }
}

const CAR: u64 = 1;

/// Registry-level: the S9 importer change gives VehiclePart
/// defs their JSON flag strings (hot_flags stays 0 — that
/// bitset is ter/furn-only).
#[test]
fn importer_vehicle_part_flags() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let seat = reg
        .def_by_string(Kind::VehiclePart, "seat")
        .expect("seat def");
    assert!(
        seat.flags.iter().any(|f| f == "BOARDABLE"),
        "seat carries BOARDABLE, got {:?}",
        seat.flags
    );
    assert_eq!(seat.hot_flags, 0, "vehicle parts have no ter/furn hot_flags");
    let controls = reg
        .def_by_string(Kind::VehiclePart, "controls")
        .expect("controls def");
    assert!(
        controls.flags.iter().any(|f| f == "CONTROLS"),
        "controls carries CONTROLS, got {:?}",
        controls.flags
    );
    let engine = reg
        .def_by_string(Kind::VehiclePart, "engine_inline4")
        .expect("engine_inline4 is a real kind-6 def (used by the driving scenes)");
    assert!(engine.flags.iter().any(|f| f == "ENGINE"));
}

#[test]
fn boarding_rules() {
    let (mut drv, _snap) = Driver::new("driving_yard");
    // Creature passability is unchanged: every vehicle-part
    // tile still blocks through `passable` (the boarding
    // exception lives in the player's try_move only).
    assert!(
        !drv.world.passable(&drv.reg, [7, 6, 0]),
        "seat tile blocks via passable()"
    );
    assert!(
        !drv.world.passable(&drv.reg, [8, 5, 0]),
        "wheel tile blocks via passable()"
    );

    // A wheel tile is not BOARDABLE: stepping onto it is
    // blocked even for the player. Player placed south of the
    // (8,5) wheel, stepping north.
    drv.world.set_player_pos([8, 8, 0]); // pavement south of the (8,7) wheel
    drv.key('k');
    assert_eq!(drv.world.player_pos(), Some([8, 8, 0]), "wheel step blocked");
    assert_eq!(drv.world.player_in_vehicle(), None);

    // Board via the trunk (BOARDABLE), walk within the
    // vehicle onto the seat, step off, re-board via the seat.
    drv.world.set_player_pos([5, 6, 0]);
    drv.key('l');
    assert_eq!(drv.world.player_pos(), Some([6, 6, 0]));
    assert_eq!(drv.world.player_in_vehicle(), Some(CAR), "trunk boards");
    drv.key('l');
    assert_eq!(drv.world.player_pos(), Some([7, 6, 0]));
    assert_eq!(
        drv.world.player_in_vehicle(),
        Some(CAR),
        "within-vehicle step keeps the player boarded"
    );
    drv.key('k'); // north onto the door tile (7,5): same vehicle
    assert_eq!(drv.world.player_pos(), Some([7, 5, 0]));
    assert_eq!(
        drv.world.player_in_vehicle(),
        Some(CAR),
        "the door tile is part of the same vehicle"
    );
    drv.key('k'); // north off the car onto pavement (7,4)
    assert_eq!(drv.world.player_pos(), Some([7, 4, 0]));
    assert_eq!(drv.world.player_in_vehicle(), None, "stepping off unboards");
    drv.key('j'); // south back onto the door (BOARDABLE)
    assert_eq!(drv.world.player_in_vehicle(), Some(CAR), "door re-boards");
    drv.key('j'); // south onto the seat, still boarded
    assert_eq!(drv.world.player_pos(), Some([7, 6, 0]));
    assert_eq!(drv.world.player_in_vehicle(), Some(CAR));
    drv.key('h'); // west within the vehicle (trunk tile)
    assert_eq!(drv.world.player_in_vehicle(), Some(CAR));
    drv.key('h'); // west off the car onto the ground
    assert_eq!(drv.world.player_pos(), Some([5, 6, 0]));
    assert_eq!(drv.world.player_in_vehicle(), None);
}

#[test]
fn control_gating() {
    let (mut drv, _snap) = Driver::new("driving_yard");
    // '^' off-vehicle: silent no-op.
    drv.key('^');
    assert_eq!(drv.world.player_controlling(), None);
    assert_eq!(drv.world.vehicle_engine_on(CAR), Some(false));
    // Boarded on the trunk (no CONTROLS part there): no-op
    // with the named message.
    drv.key('l');
    assert_eq!(drv.world.player_in_vehicle(), Some(CAR));
    drv.key('^');
    assert_eq!(drv.world.player_controlling(), None);
    assert_eq!(drv.world.vehicle_engine_on(CAR), Some(false));
    assert_eq!(
        drv.world.messages.last().map(|m| m.text.as_str()),
        Some("You can't drive the vehicle from here.")
    );
    // On the seat/controls tile: '^' starts the engine and
    // takes control in one press (the folded simplification).
    drv.key('l');
    drv.key('^');
    assert_eq!(drv.world.player_controlling(), Some(CAR));
    assert_eq!(drv.world.vehicle_engine_on(CAR), Some(true));
    assert_eq!(
        drv.world.messages.last().map(|m| m.text.as_str()),
        Some("You take control of the car.")
    );
    // '^' again releases; the engine stays on, cruise/speed
    // untouched (both zero here).
    drv.key('^');
    assert_eq!(drv.world.player_controlling(), None);
    assert_eq!(drv.world.vehicle_engine_on(CAR), Some(true));
    assert_eq!(
        drv.world.messages.last().map(|m| m.text.as_str()),
        Some("You release the controls of the car.")
    );
}

#[test]
fn throttle_and_steering_semantics() {
    let (mut drv, _snap) = Driver::new("driving_yard");
    drv.board_and_control();
    // 'k' is THROTTLE, not a northward step: cruise +400, and
    // the car rolls EAST along its facing — the player's y
    // never changes.
    drv.key('k');
    assert_eq!(drv.world.vehicle_cruise(CAR), Some(400));
    assert_eq!(drv.world.vehicle_velocity(CAR), Some(400));
    assert_eq!(drv.world.vehicle_origin(CAR), Some([8, 6, 0]));
    assert_eq!(drv.world.player_pos(), Some([8, 6, 0]), "player rode east, not north");

    // Steering at a standstill: brake to cruise 0 first
    // ('j'), wait out the speed, then 'l' turns turn_dir by
    // +15 while face_deg stays 0.0 — the hull follows only
    // on displacement.
    drv.key('j');
    assert_eq!(drv.world.vehicle_cruise(CAR), Some(0));
    drv.key('.');
    assert_eq!(drv.world.vehicle_velocity(CAR), Some(0));
    let origin_before = drv.world.vehicle_origin(CAR);
    drv.key('l');
    assert_eq!(drv.world.vehicle_turn_dir(CAR), Some(15.0));
    assert_eq!(
        drv.world.vehicle_face(CAR),
        Some(0.0),
        "face unchanged until a displacement"
    );
    assert_eq!(drv.world.vehicle_origin(CAR), origin_before);
    // Throttle again: the displacement lands and face follows.
    drv.key('k');
    assert_eq!(drv.world.vehicle_face(CAR), Some(15.0));
}

#[test]
fn reverse_backs_along_minus_facing() {
    let (mut drv, _snap) = Driver::new("driving_yard");
    drv.board_and_control();
    drv.key('j');
    assert_eq!(drv.world.vehicle_cruise(CAR), Some(-400));
    assert_eq!(drv.world.vehicle_velocity(CAR), Some(-400));
    assert_eq!(
        drv.world.vehicle_origin(CAR),
        Some([6, 6, 0]),
        "reverse rolls the car west, along -facing"
    );
    assert_eq!(drv.world.player_pos(), Some([6, 6, 0]), "player rode in reverse");
}

#[test]
fn motion_math_tiles_per_second() {
    // Cruise values are multiples of 400 (one pldrive step),
    // so sub-400 velocities are unreachable through pldrive
    // and the of_turn carry never engages from driving inputs
    // alone; the pinned rates are the reachable ones:
    // 400 -> 1 tile/s, 800 -> 2, 1200 -> 3.
    let (mut drv, _snap) = Driver::new("driving_yard");
    drv.board_and_control();
    drv.key('k');
    assert_eq!(drv.world.vehicle_origin(CAR), Some([8, 6, 0]), "400 vmiph: +1 tile in the press's second");
    drv.key('k');
    assert_eq!(drv.world.vehicle_origin(CAR), Some([10, 6, 0]), "800 vmiph: +2 tiles");
    drv.key('k');
    assert_eq!(drv.world.vehicle_origin(CAR), Some([13, 6, 0]), "1200 vmiph: +3 tiles");
}

#[test]
fn player_rides_rotation() {
    let (mut drv, _snap) = Driver::new("driving_yard");
    drv.board_and_control();
    drv.key('k'); // cruise 400, rolling east at face 0
    // Six 'l' presses: turn_dir 15..90, one tile per second.
    // The tileray deltas are (1,0) at 15/30, (1,1) at 45,
    // (0,1) at 60/75/90 — origin ends at (11,10), face 90.
    for _ in 0..6 {
        drv.key('l');
    }
    assert_eq!(drv.world.vehicle_turn_dir(CAR), Some(90.0));
    assert_eq!(drv.world.vehicle_face(CAR), Some(90.0));
    let origin = drv.world.vehicle_origin(CAR).expect("origin");
    assert_eq!(origin, [11, 10, 0]);
    // The rider ends on the part they stand on (seat, mount
    // (0,0)) recomputed at the new origin/facing — here the
    // origin tile itself, via the ported precalc.
    let rel = vehicle_precalc(90.0, [0, 0, 0]);
    let want = [origin[0] + rel[0], origin[1] + rel[1], origin[2] + rel[2]];
    assert_eq!(drv.world.player_pos(), Some(want));
    assert_eq!(drv.world.player_pos(), Some([11, 10, 0]));
    assert_eq!(drv.world.player_in_vehicle(), Some(CAR), "still aboard after the turn");
}

#[test]
fn crash_into_the_wall() {
    let (mut drv, _snap) = Driver::new("driving_yard");
    drv.board_and_control();
    for _ in 0..3 {
        drv.key('k');
    }
    assert_eq!(drv.world.vehicle_cruise(CAR), Some(1200));
    // Hold cruise east with waits until the car stops. The
    // wall is the x=34 column; the car's front parts sit at
    // origin+1, so the last legal origin is x=32 (front at
    // 33, one step short of the wall).
    let mut crash_msgs: Vec<MessageT> = Vec::new();
    for _ in 0..30 {
        let msgs = drv.key('.');
        if drv.world.vehicle_velocity(CAR) == Some(0) {
            crash_msgs = msgs;
            break;
        }
    }
    assert_eq!(drv.world.vehicle_velocity(CAR), Some(0), "the crash stops the car");
    assert_eq!(drv.world.vehicle_cruise(CAR), Some(0), "the crash zeroes cruise");
    assert_eq!(drv.world.vehicle_origin(CAR), Some([32, 6, 0]));
    let wire = drv.world.vehicle_wire(CAR).expect("car on the wire");
    let max_x = wire
        .parts
        .as_ref()
        .expect("parts")
        .iter()
        .map(|p| p.abs_pos.as_ref().expect("abs").x)
        .max()
        .expect("a part");
    assert_eq!(max_x, 33, "front parts stop one tile short of the x=34 wall");
    // The crash rides the flush as a HitFlash effect.
    let has_flash = crash_msgs.iter().any(|m| match m {
        MessageT::Effects(fx) => fx
            .events
            .as_ref()
            .is_some_and(|evs| evs.iter().any(|e| e.kind == EffectKind::HitFlash)),
        _ => false,
    });
    assert!(has_flash, "crash flush carries a HitFlash: {crash_msgs:?}");
    assert_eq!(
        drv.world.messages.last().map(|m| m.text.as_str()),
        Some("The car crashes!")
    );
    // The driver keeps the controls after the crash.
    assert_eq!(drv.world.player_controlling(), Some(CAR));
}

#[test]
fn destructible_car_has_no_controls() {
    // The negative case: destructible_street's car seats the
    // player (BOARDABLE) but has no CONTROLS part — '^' does
    // nothing there.
    let (mut drv, _snap) = Driver::new("destructible_street");
    // The seat is at the origin tile (17,5) (face 23 precalc
    // is the identity for mount (0,0)).
    drv.world.set_player_pos([16, 5, 0]);
    drv.key('l');
    assert_eq!(drv.world.player_pos(), Some([17, 5, 0]));
    assert_eq!(drv.world.player_in_vehicle(), Some(CAR), "the seat boards");
    drv.key('^');
    assert_eq!(drv.world.player_controlling(), None, "no CONTROLS part, no control");
    assert_eq!(drv.world.vehicle_engine_on(CAR), Some(false));
    assert_eq!(
        drv.world.messages.last().map(|m| m.text.as_str()),
        Some("You can't drive the vehicle from here.")
    );
}

#[test]
fn parked_car_wire_is_stable() {
    // T11 regression shape: a never-driven vehicle emits
    // identical wire across 10 wait turns.
    let (mut drv, _snap) = Driver::new("destructible_street");
    let before = drv.world.vehicle_wire(CAR).expect("car on the wire");
    for _ in 0..10 {
        let msgs = drv.key('.');
        for m in &msgs {
            if let MessageT::Delta(d) = m {
                let updates = d.vehicle_updates.as_ref().map_or(0, |v| v.len());
                assert_eq!(updates, 0, "a parked car never rides a Delta");
            }
        }
        assert_eq!(drv.world.vehicle_wire(CAR).expect("wire"), before);
    }
}

#[test]
fn street_block_car_is_driveable_shaped() {
    // The street_block car (S9 addition) carries CONTROLS +
    // BOARDABLE parts at the expected tiles: seat/controls at
    // the origin (20,16), doors at (21,16)/(19,16) under the
    // 90-degree mount map.
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("street_block")).expect("scene loads");
    let world = World::from_scene(&reg, &scene).expect("world builds");
    assert_eq!(
        world.vehicle_part_with_flag_at(&reg, [20, 16, 0], "CONTROLS").map(|(v, _)| v),
        Some(CAR)
    );
    assert_eq!(
        world.vehicle_part_with_flag_at(&reg, [21, 16, 0], "BOARDABLE").map(|(v, _)| v),
        Some(CAR)
    );
    assert_eq!(world.vehicle_face(CAR), Some(90.0));
    assert_eq!(world.vehicle_origin(CAR), Some([20, 16, 0]));
}
