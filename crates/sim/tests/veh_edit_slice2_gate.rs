//! Vehicle editing slice 2 gates: core verb execution
//! (install/remove/repair/mend/rename/label), confirm
//! flow, exact verdicts, time cost, consumption, capacity,
//! breaks_into. Plan 2026-12-14 §2.6-2.7, §3 slice 2.

use std::path::PathBuf;

use proto::{InputKind, InputT, MessageT};
use sim::defs::{Kind, VPartRequirement};
use sim::ui::UiState;
use sim::veh_edit::{allocate_requirement, CantDoReason, VehEditMode, VehVerb};
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
const KEY_BACKSPACE: i32 = 0x1004;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

/// Same lot as slice 1: player (5,5), vehicle origin (6,5),
/// frame+seat(labelled, hp 151/300)+controls at mount
/// [0,0,0], tank (fuel 5000) [-1,0,0], trunk (cargo)
/// [-2,0,0], wheel hp 100/200 at [1,-1,0].
fn scene_text(extra_top: &str) -> String {
    let row = "RRRRRRRRRRRR";
    let map = (0..12)
        .map(|_| format!("  \"{row}\","))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"
name = "veh_edit_slice2_gate"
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
    fn new(extra_top: &str) -> Driver {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene = Scene::parse(&scene_text(extra_top)).expect("scene parses");
        let mut world = World::from_scene(&reg, &scene).expect("world builds");
        // Prime the Snapshot baseline: the first flush_turn
        // IS the Snapshot and would eat a turn cost.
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
    /// Examine east onto the frame mount; session open at
    /// cursor [0,0,0], frame selected.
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
    fn part_hp(&self, sid: &str) -> Option<i32> {
        let view = self.world.veh_edit_view_for(&self.reg, 1, [0, 0, 0])?;
        let _ = view;
        let vid = self.reg.id_of(Kind::VehiclePart, sid);
        self.world.vehicles[0]
            .parts
            .iter()
            .find(|p| p.vpart == vid)
            .map(|p| p.hp)
    }
    fn last_log(&self) -> String {
        self.world
            .messages
            .last()
            .map(|m| m.text.clone())
            .unwrap_or_default()
    }
    /// Move install-list cursor to candidate `sid`, Enter
    /// into Confirm.
    fn install_select(&mut self, sid: &str) {
        let view = self.world.veh_edit_view(&self.reg).expect("view");
        let idx = view
            .install_candidates
            .iter()
            .position(|c| c.string_id == sid)
            .unwrap_or_else(|| panic!("candidate {sid} in list"));
        for _ in 0..idx {
            self.key('j');
        }
        self.key_code(KEY_ENTER);
    }
}

#[test]
fn install_success_consumes_item_and_time() {
    let top = format!(
        "skills = {{ mechanics = 1 }}\n{}",
        carried(&[("car_headlight", 1), ("screwdriver", 1)])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    let t0 = drv.world.game_turn;
    drv.key('i');
    assert_eq!(drv.mode(), VehEditMode::InstallList);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let cand = view
        .install_candidates
        .iter()
        .find(|c| c.string_id == "headlight")
        .expect("headlight candidate");
    assert_eq!(cand.reason, CantDoReason::CanDo);
    assert_eq!(cand.time_seconds, 200);
    drv.install_select("headlight");
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let confirm = view.confirm.expect("confirm summary");
    assert_eq!(confirm.time_seconds, 200);
    assert_eq!(confirm.skills, vec![("mechanics".to_string(), 1, 1)]);
    assert!(confirm
        .component_lines
        .iter()
        .any(|l| l.contains("car_headlight")));
    assert_eq!(drv.world.game_turn, t0, "no time before confirm");
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.part_hp("headlight"), Some(20), "full hp installed");
    assert_eq!(drv.carried_count("car_headlight"), 0, "base item consumed");
    assert_eq!(drv.carried_count("screwdriver"), 1, "tool not consumed");
    assert_eq!(drv.world.game_turn, t0 + 200, "requirement time elapsed");
}

#[test]
fn install_list_greyed_reasons_and_filter() {
    // Seat item on hand but seat already at cursor mount;
    // engine item on hand but mechanics 0 < 3.
    let top = carried(&[("seat", 1), ("v8_combustion", 1), ("car_headlight", 1)]);
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('i');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let reason = |sid: &str| {
        view.install_candidates
            .iter()
            .find(|c| c.string_id == sid)
            .unwrap_or_else(|| panic!("candidate {sid}"))
            .clone()
    };
    let seat = reason("seat");
    assert_eq!(seat.reason, CantDoReason::InvalidTarget);
    assert!(seat.detail.contains("already installed"), "{}", seat.detail);
    let engine = reason("engine_v8");
    // Slot is free; skill and/or tools refuse (tools first
    // in upstream order: WRENCH 2 quality missing here).
    assert_ne!(engine.reason, CantDoReason::CanDo);
    // Enter on a greyed row refuses, stays in the list.
    let idx = view
        .install_candidates
        .iter()
        .position(|c| c.string_id == "seat")
        .unwrap();
    for _ in 0..idx {
        drv.key('j');
    }
    let t0 = drv.world.game_turn;
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::InstallList);
    assert_eq!(drv.world.game_turn, t0);
    assert!(drv.last_log().contains("Cannot install"), "{}", drv.last_log());
    // Filter narrows the list.
    drv.key('/');
    drv.type_text("head");
    drv.key_code(KEY_ENTER);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    assert!(view
        .install_candidates
        .iter()
        .all(|c| c.name.to_ascii_lowercase().contains("head")));
    assert!(view
        .install_candidates
        .iter()
        .any(|c| c.string_id == "headlight"));
    // Esc returns to Browse, session stays open.
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
}

#[test]
fn install_no_structure_and_adjacency_refusals() {
    let top = format!(
        "skills = {{ mechanics = 1 }}\n{}",
        carried(&[("car_headlight", 1), ("screwdriver", 1), ("frame", 1)])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    // Empty mount [1,0,0] (wheel is [1,-1]): headlight has
    // no structure under it.
    drv.key('l');
    drv.key('i');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let head = view
        .install_candidates
        .iter()
        .find(|c| c.string_id == "headlight")
        .unwrap();
    assert_eq!(head.reason, CantDoReason::InvalidTarget);
    assert!(head.detail.contains("no structure"), "{}", head.detail);
    drv.key_code(KEY_ESCAPE);
    // Far mount [2,0,0]: frame is structure but not
    // adjacent to existing structure.
    drv.key('l');
    drv.key('i');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let frame = view
        .install_candidates
        .iter()
        .find(|c| c.string_id == "frame")
        .unwrap();
    assert_eq!(frame.reason, CantDoReason::InvalidTarget);
    assert!(frame.detail.contains("adjacent"), "{}", frame.detail);
}

#[test]
fn remove_success_yields_item_and_time() {
    let top = carried(&[("lug_wrench", 1)]);
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('l');
    drv.key('k'); // wheel mount [1,-1,0]
    let t0 = drv.world.game_turn;
    drv.key('o');
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let confirm = view.confirm.unwrap();
    assert_eq!(confirm.time_seconds, 900);
    assert!(confirm.yield_lines.iter().any(|l| l.contains("wheel")));
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.part_hp("wheel"), None, "wheel removed");
    assert_eq!(drv.carried_count("wheel"), 1, "item returned");
    assert_eq!(drv.carried_count("lug_wrench"), 1);
    assert_eq!(drv.world.game_turn, t0 + 900);
    assert_eq!(drv.mode(), VehEditMode::Browse);
}

#[test]
fn remove_refusals_not_free_fuel_and_capacity() {
    // Not free: frame under seat/controls, tools+skill ok.
    let top = format!(
        "skills = {{ mechanics = 2 }}\n{}",
        carried(&[("wrench", 1), ("hacksaw", 1)])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let remove = view.verbs.iter().find(|v| v.verb == VehVerb::Remove).unwrap();
    assert_eq!(remove.reason, CantDoReason::NotFree, "{}", remove.detail);
    let t0 = drv.world.game_turn;
    drv.key('o');
    assert_eq!(drv.mode(), VehEditMode::Browse, "refusal opens no confirm");
    assert_eq!(drv.world.game_turn, t0);
    // Fuel: tank still holds gasoline.
    drv.key('h'); // tank mount
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let remove = view.verbs.iter().find(|v| v.verb == VehVerb::Remove).unwrap();
    assert_eq!(remove.reason, CantDoReason::InvalidTarget);
    assert!(remove.detail.contains("fuel"), "{}", remove.detail);

    // Capacity: 2 frame items = 40 kg of 45 kg; wheel
    // yield 8.845 kg does not fit (D8=A, naming the item).
    let top = carried(&[("frame", 2), ("lug_wrench", 1)]);
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('l');
    drv.key('k');
    drv.key('o');
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let t0 = drv.world.game_turn;
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.part_hp("wheel"), Some(100), "part stays");
    assert_eq!(drv.carried_count("wheel"), 0);
    assert_eq!(drv.world.game_turn, t0, "no time on refusal");
    assert!(
        drv.last_log().contains("cannot carry the wheel"),
        "{}",
        drv.last_log()
    );
    assert_eq!(drv.mode(), VehEditMode::Browse);
}

#[test]
fn remove_cargo_contents_return_with_part() {
    // Trunk removal: mechanics 2, SAW_M 2 + WRENCH 2.
    let top = format!(
        "skills = {{ mechanics = 2 }}\n{}",
        carried(&[("wrench", 1), ("hacksaw", 1)])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('h');
    drv.key('h'); // trunk mount [-2,0,0]
    drv.key('o');
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.part_hp("trunk"), None);
    assert_eq!(drv.carried_count("rock"), 3, "cargo returned");
    assert_eq!(drv.carried_count("stick"), 1);
    assert_eq!(drv.carried_count("frame"), 1, "trunk item is frame");
}

#[test]
fn repair_success_scaled_by_damage_levels() {
    // Wheel 100/200: damage levels = 1 + 4*100/200 = 3.
    // Repair req x3: rubber_cement 3, chunk_rubber 6,
    // mechanics 4, 600s x3 = 1800s, full hp restored.
    let top = format!(
        "skills = {{ mechanics = 4 }}\n{}",
        carried(&[("rubber_cement", 5), ("chunk_rubber", 10)])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('l');
    drv.key('k');
    drv.key('r');
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let confirm = view.confirm.unwrap();
    assert_eq!(confirm.time_seconds, 1800);
    assert!(confirm
        .component_lines
        .iter()
        .any(|l| l == "3 rubber_cement"));
    assert!(confirm
        .component_lines
        .iter()
        .any(|l| l == "6 chunk_rubber"));
    let t0 = drv.world.game_turn;
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.part_hp("wheel"), Some(200), "full durability");
    assert_eq!(drv.carried_count("rubber_cement"), 2);
    assert_eq!(drv.carried_count("chunk_rubber"), 4);
    assert_eq!(drv.world.game_turn, t0 + 1800);
}

#[test]
fn repair_refusals_skill_and_undamaged() {
    let mut drv = Driver::new("");
    drv.open();
    // Frame undamaged.
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let repair = view.verbs.iter().find(|v| v.verb == VehVerb::Repair).unwrap();
    assert_eq!(repair.reason, CantDoReason::InvalidTarget);
    // Wheel damaged, mechanics 0 < 4 and no components:
    // tools/components refuse before skill (upstream).
    drv.key('l');
    drv.key('k');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let repair = view.verbs.iter().find(|v| v.verb == VehVerb::Repair).unwrap();
    assert_eq!(repair.reason, CantDoReason::LackTools, "{}", repair.detail);
    // Components on hand, skill short: LackSkill.
    let top = carried(&[("rubber_cement", 3), ("chunk_rubber", 6)]);
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('l');
    drv.key('k');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let repair = view.verbs.iter().find(|v| v.verb == VehVerb::Repair).unwrap();
    assert_eq!(repair.reason, CantDoReason::LackSkill, "{}", repair.detail);
    let t0 = drv.world.game_turn;
    drv.key('r');
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.world.game_turn, t0);
}

#[test]
fn broken_part_repair_replaces_and_yields_scrap() {
    let top = carried(&[("wheel", 1), ("lug_wrench", 1)]);
    let mut drv = Driver::new(&top);
    drv.world.vehicles[0].parts[5].hp = 0; // wheel broken
    drv.open();
    drv.key('l');
    drv.key('k');
    drv.key('r');
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let confirm = view.confirm.unwrap();
    assert!(confirm.title.starts_with("Replace"), "{}", confirm.title);
    assert_eq!(confirm.time_seconds, 900, "install time");
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.part_hp("wheel"), Some(200));
    assert_eq!(drv.carried_count("wheel"), 0, "base item consumed");
    // breaks_into midpoints: chunk_rubber (8+19)/2 = 13,
    // shredded_rubber (8+20)/2 = 14, mc_steel_lump 1.
    assert_eq!(drv.carried_count("chunk_rubber"), 13);
    assert_eq!(drv.carried_count("shredded_rubber"), 14);
    assert_eq!(drv.carried_count("mc_steel_lump"), 1);
}

#[test]
fn broken_part_remove_yields_breaks_into() {
    let top = carried(&[("lug_wrench", 1)]);
    let mut drv = Driver::new(&top);
    drv.world.vehicles[0].parts[5].hp = 0;
    drv.open();
    drv.key('l');
    drv.key('k');
    drv.key('o');
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.part_hp("wheel"), None);
    assert_eq!(drv.carried_count("wheel"), 0, "no intact item");
    assert_eq!(drv.carried_count("chunk_rubber"), 13);
    assert_eq!(drv.carried_count("scrap"), 1);
}

#[test]
fn mend_crew_contents_refuse_declared_shape_opens() {
    let mut drv = Driver::new("");
    drv.open();
    let t0 = drv.world.game_turn;
    drv.key('m');
    assert_eq!(drv.last_log(), "No faulty parts require mending.");
    drv.key('w');
    assert!(drv.last_log().contains("NPC programme"), "{}", drv.last_log());
    // Shape slice: 'p' on the frame (19 variants) opens
    // the cosmetic-variant chooser; Esc reverts, no turn.
    drv.key('p');
    assert_eq!(drv.mode(), VehEditMode::ShapeList);
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    drv.key('f'); // slice 4: refill targets selected part (frame)
    assert!(
        drv.last_log().contains("No parts can currently be refilled"),
        "{}",
        drv.last_log()
    );
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.world.game_turn, t0, "no turns spent");
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let mend = view.verbs.iter().find(|v| v.verb == VehVerb::Mend).unwrap();
    assert_eq!(mend.reason, CantDoReason::InvalidTarget);
    let crew = view.verbs.iter().find(|v| v.verb == VehVerb::Crew).unwrap();
    assert!(crew.detail.contains("NPC programme"));
    let shape = view.verbs.iter().find(|v| v.verb == VehVerb::Shape).unwrap();
    assert_eq!(shape.reason, CantDoReason::CanDo);
}

#[test]
fn rename_and_label_text_entry_no_turn() {
    let mut drv = Driver::new("");
    drv.open();
    let t0 = drv.world.game_turn;
    drv.key('e');
    assert_eq!(drv.mode(), VehEditMode::TextEntry);
    drv.type_text("Rig");
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.world.vehicles[0].name, "Rig");
    assert_eq!(
        drv.world.vehicle_wire(1).unwrap().name.as_deref(),
        Some("Rig"),
        "name rides the wire"
    );
    // Empty rename keeps the old name (upstream).
    drv.key('e');
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.world.vehicles[0].name, "Rig");
    // Label: DESC_LIST_DOWN to seat (frame, seat,
    // controls; slice 3 retired Tab-cycles-part, the
    // description scroll moves selection), seed is the
    // existing label; append and commit.
    drv.key('.');
    drv.key('a');
    assert_eq!(drv.mode(), VehEditMode::TextEntry);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    assert_eq!(
        view.text_prompt,
        Some(("New label:".to_string(), "driver seat".to_string()))
    );
    drv.key('!');
    drv.key_code(KEY_ENTER);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let seat = view
        .parts_at_cursor
        .iter()
        .find(|p| p.string_id == "seat")
        .unwrap();
    assert_eq!(seat.label.as_deref(), Some("driver seat!"));
    // Esc cancels text entry without changes.
    drv.key('a');
    drv.type_text("xyz");
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let seat = view
        .parts_at_cursor
        .iter()
        .find(|p| p.string_id == "seat")
        .unwrap();
    assert_eq!(seat.label.as_deref(), Some("driver seat!"));
    assert_eq!(drv.world.game_turn, t0, "text entry is never a turn");
}

#[test]
fn confirm_cancel_no_cost() {
    let top = carried(&[("lug_wrench", 1)]);
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('l');
    drv.key('k');
    drv.key('o');
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let t0 = drv.world.game_turn;
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.part_hp("wheel"), Some(100));
    assert_eq!(drv.world.game_turn, t0);
}

#[test]
fn cumulative_component_allocation() {
    // Two groups both wanting steel_chunk: 5 on hand
    // cannot cover 3 + 3 cumulatively, though each group
    // alone is covered.
    let req = VPartRequirement {
        skills: vec![],
        time_seconds: Some(60),
        components: vec![
            vec![("steel_chunk".into(), 3)],
            vec![("steel_chunk".into(), 3), ("scrap".into(), 1)],
        ],
        tools: vec![],
        qualities: vec![],
    };
    let have: std::collections::HashMap<String, u32> =
        [("steel_chunk".to_string(), 5)].into_iter().collect();
    let err = allocate_requirement(
        Some(&req),
        &Default::default(),
        &have,
        &Default::default(),
        &[],
    )
    .expect_err("cumulative shortage refuses");
    assert_eq!(err.0, CantDoReason::LackTools);
    // With scrap on hand the second group takes it.
    let have: std::collections::HashMap<String, u32> = [
        ("steel_chunk".to_string(), 5),
        ("scrap".to_string(), 1),
    ]
    .into_iter()
    .collect();
    let alloc = allocate_requirement(
        Some(&req),
        &Default::default(),
        &have,
        &Default::default(),
        &[],
    )
    .expect("allocates");
    assert_eq!(
        alloc.components,
        vec![("steel_chunk".to_string(), 3), ("scrap".to_string(), 1)]
    );
}

/// 3600s install flush perf (plan §2.7): frame install at
/// the wheel mount. Ignored by default; run explicitly
/// with --ignored --nocapture to measure.
#[test]
#[ignore]
fn install_3600s_flush_perf() {
    let top = format!(
        "skills = {{ mechanics = 1 }}\n{}",
        carried(&[
            ("frame", 1),
            ("welding_rod_steel", 200),
            ("nuts_bolts", 40),
            ("welder", 1),
            ("wrench", 1),
            ("hand_drill", 1),
            ("goggles_welding", 1),
        ])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('l'); // empty mount [1,0,0], adjacent to frame structure
    drv.key('i');
    drv.install_select("frame");
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let t0 = drv.world.game_turn;
    let start = std::time::Instant::now();
    drv.key_code(KEY_ENTER);
    let elapsed = start.elapsed();
    assert_eq!(drv.world.game_turn, t0 + 3600);
    assert_eq!(drv.carried_count("welding_rod_steel"), 0);
    assert_eq!(drv.carried_count("nuts_bolts"), 0);
    eprintln!("3600s install flush wall time: {elapsed:?}");
}
