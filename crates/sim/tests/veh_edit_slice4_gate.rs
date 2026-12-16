//! Vehicle editing slice 4 gates: contents verbs
//! (refill/siphon/unload), amount chooser, exact verdicts,
//! charge conservation, capacity bounds, time cost.
//! Plan 2026-12-14 §2.6, §3 slice 4.

use std::path::PathBuf;

use proto::{InputKind, InputT, MessageT};
use sim::defs::Kind;
use sim::ui::UiState;
use sim::veh_edit::{CantDoReason, VehEditMode, VehVerb};
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

/// Player (5,5), vehicle origin (6,5): frame+seat+controls
/// [0,0,0], tank (gasoline `tank_charges`) [-1,0,0], trunk
/// (cargo rock:3 stick:1) [-2,0,0], battery_car (battery 10)
/// [0,1,0], turret_m249 (ammo 556:10) [1,0,0].
/// Tank capacity: metal_tank 60050 ml / gasoline 200 ml
/// = 300 charges. Battery capacity: 10000/100 = 100.
fn scene_text(extra_top: &str, tank_charges: i64) -> String {
    let row = "RRRRRRRRRRRR";
    let map = (0..12)
        .map(|_| format!("  \"{row}\","))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"
name = "veh_edit_slice4_gate"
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
"#
    )
}

fn carried(items: &[(&str, u16)]) -> String {
    items
        .iter()
        .map(|(id, n)| format!("[[carried]]\ntype = \"{id}\"\ncount = {n}\n"))
        .collect()
}

struct Driver {
    reg: DefRegistry,
    world: World,
}

impl Driver {
    fn new(extra_top: &str, tank_charges: i64) -> Driver {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene = Scene::parse(&scene_text(extra_top, tank_charges)).expect("scene parses");
        let mut world = World::from_scene(&reg, &scene).expect("world builds");
        let _ = world.snapshot(&reg);
        Driver { reg, world }
    }
    fn key(&mut self, c: char) -> Vec<MessageT> {
        self.key_code(c as i32)
    }
    fn key_code(&mut self, code: i32) -> Vec<MessageT> {
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = code;
        input.pressed = true;
        self.world.apply_input(&self.reg, &input)
    }
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(c);
        }
    }
    fn open(&mut self) {
        self.key('e');
        self.key('l');
        assert_eq!(self.world.ui_state(), UiState::VehicleInteract);
    }
    fn mode(&self) -> VehEditMode {
        self.world.veh_edit_session().expect("session").mode
    }
    fn carried_count(&self, sid: &str) -> u16 {
        let id = self.reg.id_of(Kind::Item, sid);
        self.world
            .carried_items()
            .iter()
            .find(|(s, _)| *s == id)
            .map(|(_, n)| *n)
            .unwrap_or(0)
    }
    fn part(&self, sid: &str) -> &sim::world::VehiclePartState {
        let vid = self.reg.id_of(Kind::VehiclePart, sid);
        self.world.vehicles[0]
            .parts
            .iter()
            .find(|p| p.vpart == vid)
            .expect("part exists")
    }
    fn fuel(&self, sid: &str) -> (String, i64) {
        let f = self.part(sid).contents.fuel.clone().expect("fuel");
        (f.item, f.charges)
    }
    fn verdict(&self, verb: VehVerb) -> (CantDoReason, String) {
        let view = self.world.veh_edit_view(&self.reg).expect("view");
        let v = view.verbs.iter().find(|v| v.verb == verb).expect("verdict");
        (v.reason, v.detail.clone())
    }
    fn last_log(&self) -> String {
        self.world
            .messages
            .last()
            .map(|m| m.text.clone())
            .unwrap_or_default()
    }
}

#[test]
fn refill_partial_amount_conserves_charges_and_time() {
    let mut drv = Driver::new(&carried(&[("gasoline", 50)]), 100);
    drv.open();
    drv.key('h'); // cursor to tank mount
    assert_eq!(drv.verdict(VehVerb::Refill).0, CantDoReason::CanDo);
    let t0 = drv.world.game_turn;
    drv.key('f');
    assert_eq!(drv.mode(), VehEditMode::ContentsList);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let contents = view.contents.expect("contents view");
    assert_eq!(contents.options.len(), 1);
    assert_eq!(contents.options[0].item, "gasoline");
    assert_eq!(contents.options[0].max_amount, 50);
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::ContentsAmount);
    drv.type_text("20");
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.fuel("tank"), ("gasoline".into(), 120));
    assert_eq!(drv.carried_count("gasoline"), 30);
    assert_eq!(drv.world.game_turn, t0 + 20, "1s per charge moved");
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    assert!(view
        .overview
        .fuel_totals
        .contains(&("gasoline".to_string(), 120)));
}

#[test]
fn refill_full_clamps_to_capacity() {
    let mut drv = Driver::new(&carried(&[("gasoline", 500)]), 100);
    drv.open();
    drv.key('h');
    drv.key('f');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    assert_eq!(view.contents.unwrap().options[0].max_amount, 200);
    drv.key_code(KEY_ENTER);
    drv.key_code(KEY_ENTER); // empty amount = max
    assert_eq!(drv.fuel("tank").1, 300);
    assert_eq!(drv.carried_count("gasoline"), 300);
    // Full tank: verdict refuses.
    let (reason, detail) = drv.verdict(VehVerb::Refill);
    assert_eq!(reason, CantDoReason::InvalidTarget);
    assert!(detail.contains("full"), "{detail}");
}

#[test]
fn refill_wrong_fuel_and_no_source_refuse() {
    // Tank holds gasoline; only diesel on hand.
    let mut drv = Driver::new(&carried(&[("diesel", 50)]), 100);
    drv.open();
    drv.key('h');
    let (reason, detail) = drv.verdict(VehVerb::Refill);
    assert_eq!(reason, CantDoReason::InvalidTarget);
    assert!(detail.contains("gasoline"), "{detail}");
    let t0 = drv.world.game_turn;
    drv.key('f');
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.world.game_turn, t0);
    assert_eq!(drv.fuel("tank").1, 100);
    assert_eq!(drv.carried_count("diesel"), 50);

    // Nothing on hand at all.
    let mut drv = Driver::new("", 100);
    drv.open();
    drv.key('h');
    assert_eq!(drv.verdict(VehVerb::Refill).0, CantDoReason::InvalidTarget);
}

#[test]
fn refill_empty_tank_accepts_chosen_fuel() {
    let mut drv = Driver::new(&carried(&[("diesel", 40), ("gasoline", 40)]), 0);
    drv.open();
    drv.key('h');
    drv.key('f');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let items: Vec<&str> = view
        .contents
        .as_ref()
        .unwrap()
        .options
        .iter()
        .map(|o| o.item.as_str())
        .collect();
    assert!(items.contains(&"diesel") && items.contains(&"gasoline"), "{items:?}");
    // Choose diesel (sorted by item id).
    let idx = items.iter().position(|i| *i == "diesel").unwrap();
    for _ in 0..idx {
        drv.key('j');
    }
    drv.key_code(KEY_ENTER);
    drv.type_text("15");
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.fuel("tank"), ("diesel".into(), 15));
    assert_eq!(drv.carried_count("diesel"), 25);
}

#[test]
fn refill_battery_from_carried_batteries() {
    let mut drv = Driver::new(&carried(&[("battery", 30)]), 100);
    drv.open();
    drv.key('j'); // cursor to battery mount [0,1,0]
    drv.key('f');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    assert_eq!(view.contents.unwrap().options[0].max_amount, 30);
    drv.key_code(KEY_ENTER);
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.fuel("battery_car"), ("battery".into(), 40));
    assert_eq!(drv.carried_count("battery"), 0);
}

#[test]
fn refill_turret_ammo() {
    let mut drv = Driver::new(&carried(&[("556", 30)]), 100);
    drv.open();
    drv.key('l'); // turret mount [1,0,0]
    drv.key('f');
    assert_eq!(drv.mode(), VehEditMode::ContentsList);
    drv.key_code(KEY_ENTER);
    drv.type_text("5");
    drv.key_code(KEY_ENTER);
    let ammo = drv.part("turret_m249").contents.ammo.clone().unwrap();
    assert_eq!((ammo.item.as_str(), ammo.charges), ("556", 15));
    assert_eq!(drv.carried_count("556"), 25);
}

#[test]
fn siphon_verdicts_hose_and_container() {
    // No hose, no container.
    let mut drv = Driver::new("", 100);
    drv.open();
    drv.key('h');
    assert_eq!(drv.verdict(VehVerb::Siphon).0, CantDoReason::LackTools);
    drv.key('s');
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert!(drv.last_log().contains("hose"), "{}", drv.last_log());

    // Hose but no container.
    let mut drv = Driver::new(&carried(&[("hose", 1)]), 100);
    drv.open();
    drv.key('h');
    let (reason, detail) = drv.verdict(VehVerb::Siphon);
    assert_eq!(reason, CantDoReason::LackTools);
    assert!(detail.contains("container"), "{detail}");

    // Empty tank.
    let mut drv = Driver::new(&carried(&[("hose", 1), ("jerrycan", 1)]), 0);
    drv.open();
    drv.key('h');
    let (reason, detail) = drv.verdict(VehVerb::Siphon);
    assert_eq!(reason, CantDoReason::InvalidTarget);
    assert!(detail.contains("no liquid fuel"), "{detail}");
}

#[test]
fn siphon_then_remove_succeeds() {
    let top = format!(
        "skills = {{ mechanics = 1 }}\n{}",
        carried(&[("hose", 1), ("jerrycan", 1), ("wrench", 1)])
    );
    let mut drv = Driver::new(&top, 100);
    drv.open();
    drv.key('h');
    // Removal refused while fuel aboard (slice 2 rule).
    assert_eq!(drv.verdict(VehVerb::Remove).0, CantDoReason::InvalidTarget);
    // Jerrycan capacity: 10500 ml / 200 ml = 52 charges.
    drv.key('s');
    assert_eq!(drv.mode(), VehEditMode::ContentsList);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let contents = view.contents.unwrap();
    assert_eq!(contents.options[0].item, "jerrycan");
    assert_eq!(contents.options[0].max_amount, 52);
    drv.key_code(KEY_ENTER);
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.fuel("tank").1, 48);
    assert_eq!(drv.carried_count("gasoline"), 52);
    // Second siphon drains the rest.
    drv.key('s');
    drv.key_code(KEY_ENTER);
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.fuel("tank").1, 0);
    assert_eq!(drv.carried_count("gasoline"), 100);
    // Now removal succeeds (mechanics 1 + wrench WRENCH 2).
    assert_eq!(drv.verdict(VehVerb::Remove).0, CantDoReason::CanDo);
    drv.key('o');
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    let tank_id = drv.reg.id_of(Kind::VehiclePart, "tank");
    assert!(drv.world.vehicles[0].parts.iter().all(|p| p.vpart != tank_id));
    assert_eq!(drv.carried_count("metal_tank"), 1);
}

#[test]
fn unload_cargo_and_ammo() {
    let mut drv = Driver::new("", 100);
    drv.open();
    drv.key('h');
    drv.key('h'); // trunk mount
    assert_eq!(drv.verdict(VehVerb::Unload).0, CantDoReason::CanDo);
    let t0 = drv.world.game_turn;
    drv.key('d');
    assert_eq!(drv.mode(), VehEditMode::ContentsList);
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.carried_count("rock"), 3);
    assert_eq!(drv.carried_count("stick"), 1);
    assert!(drv.part("trunk").contents.cargo.is_empty());
    assert_eq!(drv.world.game_turn, t0 + 4, "1s per unit unloaded");
    assert_eq!(drv.verdict(VehVerb::Unload).0, CantDoReason::InvalidTarget);

    // Turret ammo unloads as carried units.
    drv.key('l');
    drv.key('l');
    drv.key('l'); // turret mount
    drv.key('d');
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.carried_count("556"), 10);
    assert!(drv.part("turret_m249").contents.ammo.is_none());
}

#[test]
fn unload_over_capacity_refuses_naming_item() {
    // 200 rocks = 131.4 kg, already over capacity; unload
    // must refuse before moving anything.
    let mut drv = Driver::new(&carried(&[("rock", 200)]), 100);
    drv.open();
    drv.key('h');
    drv.key('h');
    let t0 = drv.world.game_turn;
    drv.key('d');
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.world.game_turn, t0, "no time on refusal");
    assert!(!drv.part("trunk").contents.cargo.is_empty());
    assert_eq!(drv.carried_count("stick"), 0);
    assert!(
        drv.last_log().contains("cannot carry"),
        "{}",
        drv.last_log()
    );
}

#[test]
fn contents_verdicts_at_wrong_part_and_moving() {
    let mut drv = Driver::new(
        &carried(&[("gasoline", 10), ("hose", 1), ("jerrycan", 1)]),
        100,
    );
    drv.open(); // frame selected
    assert_eq!(drv.verdict(VehVerb::Refill).0, CantDoReason::InvalidTarget);
    assert_eq!(drv.verdict(VehVerb::Siphon).0, CantDoReason::InvalidTarget);
    assert_eq!(drv.verdict(VehVerb::Unload).0, CantDoReason::InvalidTarget);
    drv.key('f');
    assert_eq!(drv.mode(), VehEditMode::Browse);

    // Moving vehicle: contents verbs refuse first.
    drv.world.vehicles[0].velocity = 200;
    drv.key('h');
    assert_eq!(drv.verdict(VehVerb::Refill).0, CantDoReason::MovingVehicle);
    assert_eq!(drv.verdict(VehVerb::Siphon).0, CantDoReason::MovingVehicle);
    assert_eq!(drv.verdict(VehVerb::Unload).0, CantDoReason::MovingVehicle);
}

#[test]
fn contents_amount_cancel_and_clamp() {
    let mut drv = Driver::new(&carried(&[("gasoline", 50)]), 100);
    drv.open();
    drv.key('h');
    drv.key('f');
    drv.key_code(KEY_ENTER);
    drv.type_text("999");
    drv.key_code(KEY_ENTER); // clamps to max 50
    assert_eq!(drv.fuel("tank").1, 150);
    assert_eq!(drv.carried_count("gasoline"), 0);

    // Esc in amount mode cancels, nothing moves.
    let mut drv = Driver::new(&carried(&[("gasoline", 50)]), 100);
    drv.open();
    drv.key('h');
    drv.key('f');
    drv.key_code(KEY_ENTER);
    drv.type_text("10");
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.fuel("tank").1, 100);
    assert_eq!(drv.carried_count("gasoline"), 50);
}
