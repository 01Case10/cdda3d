//! Vehicle editing slice 1 gates: sim state + session +
//! examine entry (plan 2026-12-14 §2.2-2.4, §3 slice 1).
//! No verb execution — that is slice 2; verb verdicts are
//! computed data only.

use std::path::PathBuf;

use proto::{InputKind, InputT, MessageT};
use sim::ui::{MenuStyle, UiState};
use sim::veh_edit::{hp_frac_from_hp, hp_from_frac, CantDoReason, VehVerb};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

/// A 12x12 pavement lot. Player at (5,5); vehicle id 1 with
/// origin (6,5). Parts (mount frame coords):
/// frame [0,0,0] + seat [0,0,0] (labelled, hp_frac seed 128)
/// + controls [0,0,0], tank [-1,0,0] with seeded fuel,
/// trunk [-2,0,0] with seeded cargo, wheel [1,-1,0] hp seed.
fn scene_text(face_deg: f32, extra_top: &str) -> String {
    let row = "RRRRRRRRRRRR";
    let map = (0..12)
        .map(|_| format!("  \"{row}\","))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"
name = "veh_edit_gate"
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
face_deg = {face_deg}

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
hp_frac = 128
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
type = "tank"
mount = [-1, 0, 0]
hp_frac = 255
flags = 0
fuel_item = "gasoline"
fuel_charges = 5000

[[vpart]]
vehicle = 1
type = "trunk"
mount = [-2, 0, 0]
hp_frac = 255
flags = 0
cargo = ["rock:3", "stick:1"]

[[vpart]]
vehicle = 1
type = "wheel"
mount = [1, -1, 0]
hp = 100
flags = 0
"#
    )
}

struct Driver {
    reg: DefRegistry,
    world: World,
}

impl Driver {
    fn new(face_deg: f32) -> Driver {
        Self::with_top(face_deg, "")
    }
    fn with_top(face_deg: f32, extra_top: &str) -> Driver {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene = Scene::parse(&scene_text(face_deg, extra_top)).expect("scene parses");
        let world = World::from_scene(&reg, &scene).expect("world builds");
        Driver { reg, world }
    }
    fn key(&mut self, c: char) -> Vec<MessageT> {
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = c as i32;
        input.pressed = true;
        self.world.apply_input(&self.reg, &input)
    }
    fn key_code(&mut self, code: i32) -> Vec<MessageT> {
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = code;
        input.pressed = true;
        self.world.apply_input(&self.reg, &input)
    }

    fn has_delta(msgs: &[MessageT]) -> bool {
        msgs.iter().any(|m| matches!(m, MessageT::Delta(_)))
    }
}

#[test]
fn hp_derivation_rounding_is_pinned() {
    // Full / broken anchors.
    assert_eq!(hp_frac_from_hp(200, 200), 255);
    assert_eq!(hp_frac_from_hp(0, 200), 0);
    assert_eq!(hp_from_frac(255, 200), 200);
    assert_eq!(hp_from_frac(0, 200), 0);
    // Nearest rounding both ways.
    assert_eq!(hp_frac_from_hp(100, 200), 128); // 127.5 -> 128
    assert_eq!(hp_from_frac(128, 300), 151); // 150.58 -> 151
    assert_eq!(hp_frac_from_hp(151, 300), 128); // seed round-trips
    assert_eq!(hp_frac_from_hp(125, 225), 142); // door after 100 dmg
                                                // A live part never reads broken; a seeded live part
                                                // never seeds dead.
    assert_eq!(hp_frac_from_hp(1, 100_000), 1);
    assert_eq!(hp_from_frac(1, 10), 1);
    // No-durability fallback never divides by zero.
    assert_eq!(hp_frac_from_hp(10, 0), 10);
    assert_eq!(hp_from_frac(10, 0), 10);
}

#[test]
fn scene_seeds_real_hp_contents_and_label() {
    let drv = Driver::new(0.0);
    let wire = drv.world.vehicle_wire(1).expect("vehicle on wire");
    let parts = wire.parts.as_ref().expect("parts");
    assert_eq!(parts.len(), 6);
    // hp_frac seeds convert and derive back identically.
    let fracs: Vec<u8> = parts.iter().map(|p| p.hp_frac).collect();
    assert_eq!(fracs, vec![255, 128, 255, 255, 255, 128]);
    // Wheel hp seed 100 of durability 200 -> frac 128 above.

    let view = drv
        .world
        .veh_edit_view_for(&drv.reg, 1, [0, 0, 0])
        .expect("view model");
    assert_eq!(view.name, "gate car");
    assert_eq!(view.overview.part_count, 6);
    assert_eq!(
        view.overview.fuel_totals,
        vec![("gasoline".to_string(), 5000)]
    );
    let seat = view
        .parts_at_cursor
        .iter()
        .find(|p| p.string_id == "seat")
        .expect("seat at cursor");
    assert_eq!(seat.hp, 151);
    assert_eq!(seat.durability, 300);
    assert_eq!(seat.label.as_deref(), Some("driver seat"));

    let trunk_view = drv
        .world
        .veh_edit_view_for(&drv.reg, 1, [-2, 0, 0])
        .expect("trunk view");
    let trunk = &trunk_view.parts_at_cursor[0];
    assert_eq!(trunk.string_id, "trunk");
    assert_eq!(
        trunk.contents.cargo,
        vec![("rock".to_string(), 3), ("stick".to_string(), 1)]
    );
    let tank_view = drv
        .world
        .veh_edit_view_for(&drv.reg, 1, [-1, 0, 0])
        .expect("tank view");
    let fuel = tank_view.parts_at_cursor[0]
        .contents
        .fuel
        .as_ref()
        .expect("fuel seeded");
    assert_eq!(fuel.item, "gasoline");
    assert_eq!(fuel.charges, 5000);
}

#[test]
fn examine_vehicle_tile_opens_session_no_turn() {
    let mut drv = Driver::new(0.0);
    // Player (5,5); vehicle parts at (6,5) frame/seat/controls,
    // (5,5) tank (own tile), (4,5) trunk, (7,4) wheel.
    // Several examine targets -> direction prompt, then east.
    let msgs = drv.key('e');
    assert!(!Driver::has_delta(&msgs), "examine prompt is not a turn");
    let msgs = drv.key('l'); // east onto the frame mount tile
    assert!(!Driver::has_delta(&msgs), "opening is not a turn");
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    let session = drv.world.veh_edit_session().expect("session");
    assert_eq!(session.vehicle_id, 1);
    assert_eq!(session.cursor_mount, [0, 0, 0]);

    // Cursor movement in mount coords, clamped to diagram
    // bounds (mount x -2..=1 padded by 1 => -3..=2).
    drv.key('h');
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [-1, 0, 0]
    );
    drv.key('h');
    drv.key('h');
    drv.key('h');
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [-3, 0, 0],
        "clamped at padded bound"
    );
    drv.key('h');
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [-3, 0, 0]
    );

    // Close with q: back to Gameplay, no turn.
    let msgs = drv.key('q');
    assert!(!Driver::has_delta(&msgs));
    assert_eq!(drv.world.ui_state(), UiState::Gameplay);
    assert!(drv.world.veh_edit_session().is_none());

    // Reopen and close with Esc (KEY_ESCAPE = 0x1001).
    drv.key('e');
    drv.key('l');
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    let msgs = drv.key_code(0x1001);
    assert!(!Driver::has_delta(&msgs));
    assert_eq!(drv.world.ui_state(), UiState::Gameplay);
}

#[test]
fn examine_rotated_vehicle_cursor_is_frame_coords() {
    // face 90: mount (x,y) -> abs origin + (-y, x). Frame
    // mount [0,0,0] is still (6,5); wheel [1,-1,0] -> (7,6).
    let mut drv = Driver::new(90.0);
    drv.key('e');
    drv.key('l'); // east tile (6,5)
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [0, 0, 0]
    );
    // Diagram movement is frame coords regardless of facing:
    // 'l' (east key) moves +x mount, toward the wheel mount.
    drv.key('l');
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [1, 0, 0]
    );
    drv.key('k'); // north key: -y mount
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [1, -1, 0]
    );
    let view = drv.world.veh_edit_view(&drv.reg).expect("view");
    assert_eq!(view.parts_at_cursor.len(), 1);
    assert_eq!(view.parts_at_cursor[0].string_id, "wheel");
}

#[test]
fn session_invalidates_when_vehicle_removed() {
    let mut drv = Driver::new(0.0);
    drv.key('e');
    drv.key('l');
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    // Remove every part via the scenario API; next key must
    // close the session instead of acting on stale state.
    for i in (0..6).rev() {
        assert!(drv.world.remove_vehicle_part(1, i));
    }
    let msgs = drv.key('h');
    assert!(
        !Driver::has_delta(&msgs),
        "invalidation close is not a turn"
    );
    assert_eq!(drv.world.ui_state(), UiState::Gameplay);
    assert!(drv.world.veh_edit_session().is_none());
}

#[test]
fn verb_verdicts_computed_not_executed() {
    let drv = Driver::new(0.0);
    let view = drv
        .world
        .veh_edit_view_for(&drv.reg, 1, [0, 0, 0])
        .expect("view");
    assert_eq!(view.verbs.len(), 12);
    let reason = |v: VehVerb| {
        view.verbs
            .iter()
            .find(|x| x.verb == v)
            .unwrap_or_else(|| panic!("verb {v:?} present"))
            .reason
    };
    assert_eq!(reason(VehVerb::Crew), CantDoReason::DeclaredDisabled);
    // Shape slice: frame has 19 variants, so shape is CanDo.
    assert_eq!(reason(VehVerb::Shape), CantDoReason::CanDo);
    assert_eq!(reason(VehVerb::Rename), CantDoReason::CanDo);
    // Selected part is the frame (first at cursor): other
    // parts share its mount, so removal is not-free (or a
    // tools refusal first, upstream order) — never CanDo at
    // flat-0 skills with no tools carried.
    assert_ne!(reason(VehVerb::Remove), CantDoReason::CanDo);
    // Slice 4: contents verdicts target the selected part
    // (frame here — no tank/cargo), not the whole vehicle.
    assert_eq!(reason(VehVerb::Siphon), CantDoReason::InvalidTarget);
    assert_eq!(reason(VehVerb::Unload), CantDoReason::InvalidTarget);
    assert_eq!(reason(VehVerb::Refill), CantDoReason::InvalidTarget);
    // Install: nothing installable carried.
    assert_eq!(reason(VehVerb::Install), CantDoReason::InvalidTarget);
}

#[test]
fn moving_vehicle_verdicts_and_driving_examine() {
    let mut drv = Driver::new(0.0);
    drv.world.vehicles[0].velocity = 200;
    let view = drv
        .world
        .veh_edit_view_for(&drv.reg, 1, [0, 0, 0])
        .expect("view");
    for verdict in &view.verbs {
        match verdict.verb {
            VehVerb::Back | VehVerb::Rename => {
                assert_eq!(verdict.reason, CantDoReason::CanDo, "{:?}", verdict.verb)
            }
            VehVerb::Crew => {
                assert_eq!(verdict.reason, CantDoReason::DeclaredDisabled)
            }
            // Shape slice: moving refuses shape (upstream
            // cant_do 'p' falls through to the moving check).
            VehVerb::Shape => {
                assert_eq!(verdict.reason, CantDoReason::MovingVehicle)
            }
            _ => assert_eq!(
                verdict.reason,
                CantDoReason::MovingVehicle,
                "{:?}",
                verdict.verb
            ),
        }
    }
    drv.world.vehicles[0].velocity = 0;

    // Board east onto the seat/controls tile, take control,
    // examine while driving: opens on the own tile directly
    // (no direction prompt), no turn.
    drv.key('l');
    drv.key('^');
    let msgs = drv.key('e');
    assert!(!Driver::has_delta(&msgs), "driving examine is not a turn");
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [0, 0, 0]
    );
}

#[test]
fn modern_publish_carries_vehicle_interact_menu_view() {
    let mut drv = Driver::new(0.0);
    drv.world.ui.set_menu_style(MenuStyle::Modern);
    drv.key('e');
    let msgs = drv.key('l');
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    let menu = msgs.iter().find_map(|m| match m {
        MessageT::MenuView(v) => Some(v),
        _ => None,
    });
    let menu = menu.expect("Modern publishes a MenuView (8b invariant)");
    assert_eq!(menu.menu_id.as_deref(), Some("vehicle-interact"));
    assert!(
        msgs.iter().any(|m| matches!(m, MessageT::HudView(_))),
        "HUD seated alongside"
    );
}
