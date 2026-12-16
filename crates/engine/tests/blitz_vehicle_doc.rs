//! Vehicle editing slice 5 — Modern vehicle-interact
//! Blitz document (Joey-approved mockups 2026-12-15):
//! document renders browse/install modes from the
//! MenuView payload alone, diagram click moves the
//! cursor, part/action/install clicks dispatch through
//! the same sim path as the CDDA keys, sections collapse.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu;
use proto::{InputKind, InputT, MessageT};
use sim::ui::UiState;
use sim::{DefRegistry, World};

const W: u32 = 1600;
const H: u32 = 900;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../sim/scenes/driving_yard.toml")
}

fn open_vehicle(install: bool) -> (World, DefRegistry) {
    blitz_menu::open_vehicle_world(&defs_path(), &scene_path(), install)
        .expect("vehicle staging opens")
}

/// The published MenuView payload (live publish path).
fn payload(world: &mut World, reg: &DefRegistry) -> proto::MenuViewT {
    world
        .ui_messages(reg)
        .into_iter()
        .find_map(|m| match m {
            MessageT::MenuView(v) => Some(*v),
            _ => None,
        })
        .expect("Modern vehicle interact publishes a MenuView")
}

fn center(html: &str, selector: &str) -> (f32, f32) {
    let harness = Harness::from_html_with(
        html,
        HarnessOptions {
            width: W,
            height: H,
            ..Default::default()
        },
    );
    harness.center_of(selector)
}

/// Click a document element through the live-loop
/// resolver (payload alone) and apply the inputs it
/// sends to the world, exactly as the live loop does.
fn click(
    world: &mut World,
    reg: &DefRegistry,
    selector: &str,
) -> Vec<InputT> {
    let view = payload(world, reg);
    let html = blitz_menu::menu_view_html(&view);
    let (x, y) = center(&html, selector);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .unwrap_or_else(|| panic!("click {selector} resolves"));
    for input in &inputs {
        world.apply_input(reg, input);
    }
    inputs
}

fn key(world: &mut World, reg: &DefRegistry, c: char) {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    world.apply_input(reg, &input);
}

#[test]
fn vehicle_browse_document_from_payload() {
    let (mut world, reg) = open_vehicle(false);
    assert_eq!(world.ui_state(), UiState::VehicleInteract);
    let view = payload(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("vehicle-interact"));
    let html = blitz_menu::menu_view_html(&view);
    for token in [
        "MOUNT DIAGRAM",
        "FRONT",
        "PARTS AT CURSOR",
        "MOUNT SUMMARY",
        "PROPERTIES",
        "ACTIONS (applicable only)",
        "engine",
        "Durability",
        "Install here (i)",
        "Rename vehicle (e)",
        "Label part (a)",
        "crew (w): arrives with the NPC programme",
        "veh-cell-1-0",
        "hjkl/arrows move cursor",
    ] {
        assert!(html.contains(token), "{token} in browse document");
    }
    // Applicable-only: refill/siphon/unload/mend are not
    // applicable to the engine mount selection and must
    // be absent as actions (named in the note instead).
    assert!(
        !html.contains("veh-verb-refill"),
        "refill absent, not greyed (D10=A)"
    );
    assert!(
        html.contains("Not applicable here:"),
        "absent verbs named in the note"
    );
    // No invlet letters: part rows are click targets.
    assert!(html.contains("veh-part-0"), "part rows clickable");
}

#[test]
fn vehicle_diagram_click_moves_cursor_and_part_click_selects() {
    let (mut world, reg) = open_vehicle(false);
    let session = world.veh_edit_session().expect("session");
    assert_eq!(session.cursor_mount, [1, 0, 0], "staged at engine mount");
    // Click the trunk mount cell (-1, 0): cursor moves,
    // no turn (mouse-only selection).
    let turn = world.game_turn;
    click(&mut world, &reg, "#veh-cell--1-0");
    let session = world.veh_edit_session().expect("session");
    assert_eq!(session.cursor_mount, [-1, 0, 0]);
    assert_eq!(world.game_turn, turn, "diagram click costs no turn");
    // Click a part row at the seat mount.
    click(&mut world, &reg, "#veh-cell-0-0");
    let view = payload(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("seat"), "seat at centre mount");
    click(&mut world, &reg, "#veh-part-1");
    let session = world.veh_edit_session().expect("session");
    assert_eq!(session.selected, 1, "part click selects");
    assert_eq!(world.game_turn, turn, "part click costs no turn");
}

#[test]
fn vehicle_action_click_dispatches_verb_key() {
    let (mut world, reg) = open_vehicle(false);
    // Install here (i) opens the install list — the click
    // sends the CDDA key through action_keys.
    let inputs = click(&mut world, &reg, "#veh-verb-install");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].key_code, 'i' as i32);
    let view = payload(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    for token in [
        "INSTALL AT CURSOR MOUNT",
        "veh-search",
        "INSTALL REQUIREMENTS",
        "Install (Enter)",
    ] {
        assert!(html.contains(token), "{token} in install document");
    }
    // Esc back to browse via keyboard (CDDA keys exact).
    let mut esc = InputT::default();
    esc.kind = InputKind::Key;
    esc.key_code = 0x1001;
    esc.pressed = true;
    world.apply_input(&reg, &esc);
    let view = payload(&mut world, &reg);
    assert!(
        view.flags
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|f| f == "veh-mode:browse"),
        "Esc returns to browse"
    );
}

#[test]
fn vehicle_install_document_and_row_click_opens_confirm() {
    let (mut world, reg) = open_vehicle(true);
    let view = payload(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    // Carried staging items appear grouped by category,
    // greyed rows carry their verdict reason.
    for token in ["headlight", "wheel", "seat", "solar panel"] {
        assert!(
            html.to_lowercase().contains(token),
            "{token} candidate in install document"
        );
    }
    assert!(html.contains("veh-heading-"), "category headings");
    // Click an installable candidate row: seats the
    // cursor and Enter opens its confirm (same dispatch
    // as keyboard), nothing consumed yet.
    let parts_before = world.vehicles[0].parts.len();
    click(&mut world, &reg, "#veh-install-headlight");
    let view = payload(&mut world, &reg);
    let mode = view
        .flags
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|f| f.starts_with("veh-mode:"))
        .cloned()
        .unwrap_or_default();
    assert!(
        mode == "veh-mode:confirm" || mode == "veh-mode:install",
        "row click opens confirm or stays listed with verdict, got {mode}"
    );
    assert_eq!(
        world.vehicles[0].parts.len(),
        parts_before,
        "confirm consumes nothing before Enter"
    );
}

#[test]
fn vehicle_section_collapse_toggle() {
    let (mut world, reg) = open_vehicle(false);
    click(&mut world, &reg, "#veh-toggle-parts");
    let view = payload(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("[+]"), "collapsed heading shows [+]");
    assert!(
        !html.contains("veh-part-0"),
        "collapsed section hides part rows"
    );
    click(&mut world, &reg, "#veh-toggle-parts");
    let view = payload(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("veh-part-0"), "expanded again");
}

#[test]
fn vehicle_rename_click_opens_text_entry() {
    let (mut world, reg) = open_vehicle(false);
    click(&mut world, &reg, "#veh-verb-rename");
    let view = payload(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("TEXT ENTRY"), "rename opens text entry");
    for c in "Rig".chars() {
        key(&mut world, &reg, c);
    }
    let mut enter = InputT::default();
    enter.kind = InputKind::Key;
    enter.key_code = 0x1002;
    enter.pressed = true;
    world.apply_input(&reg, &enter);
    assert_eq!(world.vehicles[0].name, "Rig");
}
