//! Vehicle editing shape slice gates: cosmetic variants
//! (verb `p`), variant import census, chooser commit /
//! cancel-revert, refusals, scene seeding, install
//! default + post-install chooser, wire propagation,
//! diagram glyph. Joey 2026-12-15 "You should simulate
//! it"; upstream veh_shape.cpp / veh_type.cpp semantics:
//! a chooser menu (not a cycle), instant, cancel reverts.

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

/// Player (5,5), vehicle origin (6,5): frame+halfboard
/// [0,0,0] (both multi-variant), wheel [1,0,0] (single
/// variant). `extra_top` seeds skills/carried; `halfboard
/// _variant` optionally seeds the halfboard variant.
fn scene_text(extra_top: &str, halfboard_variant: Option<&str>) -> String {
    let row = "RRRRRRRRRRRR";
    let map = (0..12)
        .map(|_| format!("  \"{row}\","))
        .collect::<Vec<_>>()
        .join("\n");
    let variant_line = halfboard_variant
        .map(|v| format!("variant = \"{v}\"\n"))
        .unwrap_or_default();
    format!(
        r#"
name = "veh_edit_shape_gate"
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
type = "halfboard"
mount = [0, 0, 0]
hp_frac = 255
flags = 0
{variant_line}
[[vpart]]
vehicle = 1
type = "wheel"
mount = [1, 0, 0]
hp_frac = 255
flags = 0
"#
    )
}

struct Driver {
    reg: DefRegistry,
    world: World,
}

impl Driver {
    fn new(extra_top: &str, halfboard_variant: Option<&str>) -> Driver {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene =
            Scene::parse(&scene_text(extra_top, halfboard_variant)).expect("scene parses");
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
    fn open(&mut self) {
        self.key('e');
        if self.world.ui_state() != UiState::VehicleInteract {
            self.key('l');
        }
        assert_eq!(self.world.ui_state(), UiState::VehicleInteract);
        assert_eq!(
            self.world.veh_edit_session().unwrap().cursor_mount,
            [0, 0, 0]
        );
    }
    fn mode(&self) -> VehEditMode {
        self.world.veh_edit_session().expect("session").mode
    }
    fn part(&self, sid: &str) -> &sim::world::VehiclePartState {
        let vid = self.reg.id_of(Kind::VehiclePart, sid);
        self.world.vehicles[0]
            .parts
            .iter()
            .find(|p| p.vpart == vid)
            .expect("part exists")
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
    /// Select the halfboard at the cursor mount (store
    /// order frame, halfboard; `.` scrolls selection).
    fn select_halfboard(&mut self) {
        self.key('.');
        let view = self.world.veh_edit_view(&self.reg).expect("view");
        assert_eq!(view.parts_at_cursor[view.selected].string_id, "halfboard");
    }
}

#[test]
fn variant_census_matches_pinned_corpus() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let parts: Vec<_> = reg
        .defs()
        .iter()
        .filter(|d| d.kind_enum() == Kind::VehiclePart)
        .collect();
    assert_eq!(parts.len(), 699);
    // Every part carries a finalize-generated variant set
    // (upstream: empty set gains synthetic Default).
    assert!(parts
        .iter()
        .all(|d| d.vpart.as_ref().is_some_and(|v| !v.variants.is_empty())));
    let multi = parts
        .iter()
        .filter(|d| d.vpart.as_ref().is_some_and(|v| v.variants.len() > 1))
        .count();
    assert_eq!(multi, 70, "multi-variant parts");
    let total: usize = parts
        .iter()
        .map(|d| d.vpart.as_ref().map(|v| v.variants.len()).unwrap_or(0))
        .sum();
    assert_eq!(total, 1995, "total variants incl. variants_bases expansion");
    let info = |sid: &str| {
        reg.def_by_string(Kind::VehiclePart, sid)
            .and_then(|d| d.vpart.as_ref())
            .expect("vpart info")
    };
    assert_eq!(info("halfboard").variants.len(), 28);
    assert_eq!(info("halfboard").variant_default, "horizontal");
    // door: 17 JSON variants + variants_bases full_* = 34.
    assert_eq!(info("door").variants.len(), 34);
    assert_eq!(info("door").variant_default, "front");
    assert!(info("door").variant("full_front_left").is_some());
    assert_eq!(info("wheel").variants.len(), 1);
    assert_eq!(info("wing_mirror").variant_default, "left");
    // Default is always a member of the set.
    assert!(parts.iter().all(|d| {
        let v = d.vpart.as_ref().unwrap();
        v.variant(&v.variant_default).is_some()
    }));
}

#[test]
fn shape_chooser_commits_variant_instantly() {
    let mut drv = Driver::new("", None);
    drv.open();
    drv.select_halfboard();
    assert_eq!(drv.part("halfboard").variant, "horizontal");
    let (reason, detail) = drv.verdict(VehVerb::Shape);
    assert_eq!(reason, CantDoReason::CanDo);
    assert!(detail.contains("28 variants"), "{detail}");
    drv.key('p');
    assert_eq!(drv.mode(), VehEditMode::ShapeList);
    let view = drv.world.veh_edit_view(&drv.reg).expect("view");
    let shape = view.shape.expect("shape view");
    assert_eq!(shape.options.len(), 28);
    // Cursor starts on the current variant; upstream
    // line-drawing sort puts │ (vertical) first.
    assert!(shape.options[shape.cursor].current);
    assert_eq!(shape.options[0].symbol, '│');
    // Move to the next option and commit.
    drv.key('j');
    let view = drv.world.veh_edit_view(&drv.reg).expect("view");
    let shape = view.shape.expect("shape view");
    let chosen = shape.options[shape.cursor].clone();
    assert_ne!(chosen.variant_id, "horizontal");
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.part("halfboard").variant, chosen.variant_id);
    assert!(
        drv.last_log().contains(&chosen.label),
        "log names new variant: {}",
        drv.last_log()
    );
}

#[test]
fn shape_cancel_reverts() {
    let mut drv = Driver::new("", None);
    drv.open();
    drv.select_halfboard();
    drv.key('p');
    assert_eq!(drv.mode(), VehEditMode::ShapeList);
    drv.key('j');
    drv.key('j');
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.part("halfboard").variant, "horizontal");
}

#[test]
fn shape_refusals_single_variant_and_moving() {
    let mut drv = Driver::new("", None);
    drv.open();
    // Cursor east to the wheel mount [1,0,0]: 'l' is a
    // movement key in the session (vi-keys).
    drv.key('l');
    let (reason, detail) = drv.verdict(VehVerb::Shape);
    assert_eq!(reason, CantDoReason::InvalidTarget);
    assert_eq!(detail, "Only one shape");
    drv.key('p');
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.last_log(), "Only one shape");
    // Moving vehicle refuses even a multi-variant part.
    drv.key('h');
    drv.select_halfboard();
    drv.world.vehicles[0].velocity = 200;
    let (reason, _) = drv.verdict(VehVerb::Shape);
    assert_eq!(reason, CantDoReason::MovingVehicle);
    drv.key('p');
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.part("halfboard").variant, "horizontal");
    // Crew verdict unchanged: footnote names NPC programme.
    let (reason, detail) = drv.verdict(VehVerb::Crew);
    assert_eq!(reason, CantDoReason::DeclaredDisabled);
    assert!(detail.contains("NPC"), "{detail}");
}

#[test]
fn scene_seed_variant_and_invalid_seed_refused() {
    let drv = Driver::new("", Some("vertical"));
    assert_eq!(drv.part("halfboard").variant, "vertical");
    // Unseeded parts take variant_default.
    assert_eq!(drv.part("frame").variant, "horizontal");
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::parse(&scene_text("", Some("no_such_variant"))).expect("scene parses");
    let err = match World::from_scene(&reg, &scene) { Ok(_) => panic!("invalid variant refused"), Err(e) => e };
    assert!(err.contains("no_such_variant"), "{err}");
}

#[test]
fn install_sets_default_and_opens_shape_chooser() {
    // wing_mirror: item mirror, mechanics 1, SCREW 1,
    // 100 s, variants left/right (default left).
    let extra = "skills = { mechanics = 1 }\n\
                 [[carried]]\ntype = \"mirror\"\ncount = 1\n\
                 [[carried]]\ntype = \"screwdriver\"\ncount = 1\n";
    let mut drv = Driver::new(extra, None);
    drv.open();
    drv.key('j'); // empty mount beside the frame (structure slot free)
    drv.key('i');
    assert_eq!(drv.mode(), VehEditMode::InstallList);
    // Filter to the mirror candidate.
    drv.key('/');
    for c in "wing".chars() {
        drv.key(c);
    }
    drv.key_code(KEY_ENTER);
    let view = drv.world.veh_edit_view(&drv.reg).expect("view");
    let idx = view
        .install_candidates
        .iter()
        .position(|c| c.string_id == "wing_mirror")
        .expect("wing_mirror candidate");
    for _ in 0..idx {
        drv.key('j');
    }
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    drv.key_code(KEY_ENTER);
    // Upstream complete_vehicle opens the shape menu on a
    // freshly installed multi-variant part.
    assert_eq!(drv.mode(), VehEditMode::ShapeList);
    assert_eq!(drv.part("wing_mirror").variant, "left");
    drv.key('j');
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Browse);
    assert_eq!(drv.part("wing_mirror").variant, "right");
}

#[test]
fn variant_reaches_wire_and_diagram_glyph() {
    let mut drv = Driver::new("", Some("vertical"));
    drv.open();
    // Diagram glyph = displayed part variant symbol.
    // Halfboard outranks frame? location priority:
    // halfboard center > frame structure, so the cell
    // shows halfboard vertical │.
    let view = drv.world.veh_edit_view(&drv.reg).expect("view");
    let cell = view
        .cells
        .iter()
        .find(|c| c.mount_xy == [0, 0])
        .expect("cell");
    assert_eq!(cell.glyph, '│');
    // Wire: snapshot part carries the variant string.
    let snap = drv.world.snapshot(&drv.reg);
    let vehicles = snap.vehicles.expect("vehicles");
    let halfboard_id = drv.reg.id_of(Kind::VehiclePart, "halfboard");
    let wire = vehicles[0]
        .parts
        .as_ref()
        .expect("parts")
        .iter()
        .find(|p| p.vpart == halfboard_id)
        .expect("wire halfboard");
    assert_eq!(wire.variant.as_deref(), Some("vertical"));
}
