//! Vehicle editing slice 3 gates: Classic CDDA-exact
//! screen layout landmarks + upstream pane/tab/scroll
//! keys. Plan 2026-12-14 §2.8, §3 slice 3. Layout oracle:
//! 0.I-1 veh_interact.cpp allocate_windows/display_*.

use std::path::PathBuf;

use proto::{InputKind, InputT};
use sim::ui::{CellGrid, UiState, COL_HILITE_BG};
use sim::veh_edit::VehEditMode;
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
const KEY_TAB: i32 = 0x1003;
const KEY_PAGE_DOWN: i32 = 0x1017;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

/// Same lot as slices 1-2: player (5,5), vehicle origin
/// (6,5), frame+seat(labelled, damaged)+controls at mount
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
name = "veh_edit_slice3_gate"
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
        let _ = world.snapshot(&reg);
        Driver { reg, world }
    }
    fn key(&mut self, c: char) {
        self.key_code(c as i32);
    }
    fn key_code(&mut self, code: i32) {
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = code;
        input.pressed = true;
        let _ = self.world.apply_input(&self.reg, &input);
    }
    fn open(&mut self) {
        self.key('e');
        self.key('l');
        assert_eq!(self.world.ui_state(), UiState::VehicleInteract);
    }
    fn mode(&self) -> VehEditMode {
        self.world.veh_edit_session().expect("session").mode
    }
    /// Deterministic Classic render at a fixed terminal
    /// size (upstream allocate_windows geometry).
    fn classic_rows(&self) -> Vec<String> {
        let view = self.world.veh_edit_view(&self.reg).expect("view");
        let mut grid = CellGrid::new(132, 45);
        sim::veh_classic::render(&mut grid, Some(&view));
        grid.row_strings()
    }
    fn classic_text(&self) -> String {
        self.classic_rows().join("\n")
    }
}

#[test]
fn browse_layout_landmarks() {
    let mut drv = Driver::new("");
    drv.open();
    let rows = drv.classic_rows();
    let text = rows.join("\n");
    // Mode bar: 12 upstream verbs, inline hotkeys, q-back
    // separate form.
    for verb in [
        "install", "repair", "mend", "refill", "remove", "siphon", "unload", "crew", "shape",
        "rename", "label", "q-back",
    ] {
        assert!(rows[1].contains(verb), "mode bar missing {verb}: {}", rows[1]);
    }
    // Borders + pane dividers (display_grid).
    assert!(rows[0].starts_with('┌') && rows[0].ends_with('┐'), "{}", rows[0]);
    assert!(rows[2].contains('┬'), "divider junctions: {}", rows[2]);
    // Parts at cursor (print_part_list brackets + hp).
    assert!(text.contains("[frame"), "{text}");
    assert!(text.contains("bucket seat"), "{text}");
    assert!(text.contains("Label: driver seat"), "{text}");
    // Overview sections (calc_overview): tank + seat here.
    assert!(text.contains("Tanks"), "{text}");
    assert!(text.contains("Seats"), "{text}");
    assert!(text.contains("gasoline"), "{text}");
    // Msg pane descriptions (print_vparts_descs).
    assert!(text.contains("metal framework"), "{text}");
    // Name + stats (display_name / display_stats subset).
    assert!(text.contains("Name: gate car"), "{text}");
    assert!(text.contains("Status:"), "{text}");
    assert!(text.contains("Parts: 6"), "{text}");
    assert!(text.contains("Most damaged:"), "{text}");
    // Diagram cursor cell highlighted at pane centre.
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let mut grid = CellGrid::new(132, 45);
    sim::veh_classic::render(&mut grid, Some(&view));
    let hilite = grid.cells.iter().filter(|c| c.bg == COL_HILITE_BG).count();
    assert!(hilite >= 1, "cursor/selected highlight present");
}

#[test]
fn desc_scroll_selects_part_tab_is_not_part_cycle() {
    let mut drv = Driver::new("");
    drv.open();
    let session = drv.world.veh_edit_session().unwrap();
    assert_eq!(session.selected, 0);
    // Slice 1's Tab-cycles-part default is retired:
    // upstream browse has no NEXT_TAB action.
    drv.key_code(KEY_TAB);
    assert_eq!(drv.world.veh_edit_session().unwrap().selected, 0);
    // DESC_LIST_DOWN moves description + selection.
    drv.key('.');
    let session = drv.world.veh_edit_session().unwrap();
    assert_eq!(session.desc_scroll, 1);
    assert_eq!(session.selected, 1);
    assert!(drv.classic_text().contains("More parts here"));
    drv.key(',');
    let session = drv.world.veh_edit_session().unwrap();
    assert_eq!(session.desc_scroll, 0);
    assert_eq!(session.selected, 0);
    // PAGE_DOWN pages descriptions, clamped to last part.
    drv.key_code(KEY_PAGE_DOWN);
    let session = drv.world.veh_edit_session().unwrap();
    assert_eq!(session.selected, 2, "clamped to last of 3 parts");
    // Cursor move resets description scroll (move_cursor).
    drv.key('h');
    let session = drv.world.veh_edit_session().unwrap();
    assert_eq!(session.desc_scroll, 0);
    assert_eq!(session.selected, 0);
}

#[test]
fn overview_and_fuel_scroll_keys() {
    let mut drv = Driver::new("");
    drv.open();
    drv.key('}');
    assert_eq!(drv.world.veh_edit_session().unwrap().overview_scroll, 1);
    drv.key('{');
    assert_eq!(drv.world.veh_edit_session().unwrap().overview_scroll, 0);
    drv.key(']');
    assert_eq!(drv.world.veh_edit_session().unwrap().fuel_scroll, 1);
    drv.key('[');
    assert_eq!(drv.world.veh_edit_session().unwrap().fuel_scroll, 0);
}

#[test]
fn install_tabs_filter_and_list_layout() {
    let top = format!(
        "skills = {{ mechanics = 1 }}\n{}",
        carried(&[("car_headlight", 1), ("seat", 1), ("screwdriver", 1)])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('i');
    assert_eq!(drv.mode(), VehEditMode::InstallList);
    let text = drv.classic_text();
    assert!(text.contains("Choose new part to install here:"), "{text}");
    assert!(text.contains("<All>"), "{text}");
    assert!(text.contains("headlight"), "{text}");
    // Msg pane requirements for the selected candidate.
    assert!(text.contains("Time required:"), "{text}");
    assert!(text.contains("Skills required:"), "{text}");
    // Details window.
    assert!(text.contains("Durability:"), "{text}");
    // NEXT_TAB cycles category tabs: Movement excludes
    // the lighting headlight.
    drv.key_code(KEY_TAB);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    assert_eq!(view.install_tab, 1);
    assert!(
        view.install_candidates
            .iter()
            .all(|c| c.categories.iter().any(|cat| cat == "movement")),
        "movement tab filters by category"
    );
    // FILTER commit lands on the filter tab with the
    // text filter applied (upstream do_install).
    drv.key('/');
    for c in "head".chars() {
        drv.key(c);
    }
    drv.key_code(KEY_ENTER);
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    assert_eq!(view.install_tab, sim::veh_edit::INSTALL_TABS.len() - 1);
    assert!(
        view.install_candidates
            .iter()
            .any(|c| c.string_id == "headlight"),
        "filter tab shows headlight"
    );
    assert!(drv.classic_text().contains("Filter: head"));
    // q returns to browse (sub-loop QUIT).
    drv.key('q');
    assert_eq!(drv.mode(), VehEditMode::Browse);
}

#[test]
fn confirm_layout_landmarks() {
    let top = format!(
        "skills = {{ mechanics = 1 }}\n{}",
        carried(&[("car_headlight", 1), ("screwdriver", 1)])
    );
    let mut drv = Driver::new(&top);
    drv.open();
    drv.key('i');
    let view = drv.world.veh_edit_view(&drv.reg).unwrap();
    let idx = view
        .install_candidates
        .iter()
        .position(|c| c.string_id == "headlight")
        .expect("headlight candidate");
    for _ in 0..idx {
        drv.key('j');
    }
    drv.key_code(KEY_ENTER);
    assert_eq!(drv.mode(), VehEditMode::Confirm);
    let text = drv.classic_text();
    assert!(text.contains("Install headlight here?"), "{text}");
    assert!(text.contains("Time required:"), "{text}");
    assert!(text.contains("mechanics 1"), "{text}");
    assert!(text.contains("car_headlight"), "{text}");
    assert!(text.contains("Durability: 20"), "{text}");
    assert!(text.contains("Enter to confirm"), "{text}");
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
}

#[test]
fn text_entry_layout() {
    let mut drv = Driver::new("");
    drv.open();
    drv.key('e');
    assert_eq!(drv.mode(), VehEditMode::TextEntry);
    drv.key('X');
    let text = drv.classic_text();
    assert!(text.contains("Enter new vehicle name:"), "{text}");
    assert!(text.contains("X_"), "{text}");
    drv.key_code(KEY_ESCAPE);
    assert_eq!(drv.mode(), VehEditMode::Browse);
}
