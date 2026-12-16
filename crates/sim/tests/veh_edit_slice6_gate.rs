//! Vehicle editing slice 6 gates: polish / close-out —
//! right-click dropdown Edit vehicle entry, F4 palette
//! entry, VEH_INTERACT help rows (plan 2026-12-14 §3
//! slice 6; capability MIS-10 close-out).

use std::path::PathBuf;

use proto::{InputKind, InputT, MessageT};
use sim::ui::{MenuStyle, PaletteAction, TileAction, UiState, KEYBINDINGS};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

/// Same fixture shape as veh_edit_gate: player (5,5),
/// vehicle id 1 "gate car" origin (6,5); frame/seat/
/// controls mount [0,0,0] at (6,5), tank [-1,0,0] at the
/// player's own tile (5,5), trunk [-2,0,0] at (4,5),
/// wheel [1,-1,0] at (7,4) — out of reach.
fn scene_text(with_vehicle: bool) -> String {
    let row = "RRRRRRRRRRRR";
    let map = (0..12)
        .map(|_| format!("  \"{row}\","))
        .collect::<Vec<_>>()
        .join("\n");
    let vehicle = if with_vehicle {
        r#"
[[vehicle]]
id = 1
name = "gate car"
origin = [6, 5, 0]
face_deg = 0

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
type = "tank"
mount = [-1, 0, 0]
hp_frac = 255
flags = 0
"#
    } else {
        ""
    };
    format!(
        r#"
name = "veh_edit_slice6_gate"
seed = 1
time = "noon"
weather = "clear"
player = [5, 5, 0]
environment = true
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
{vehicle}
"#
    )
}

struct Driver {
    reg: DefRegistry,
    world: World,
}

impl Driver {
    fn new(with_vehicle: bool) -> Driver {
        let reg = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene = Scene::parse(&scene_text(with_vehicle)).expect("scene parses");
        let world = World::from_scene(&reg, &scene).expect("world builds");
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
    fn has_delta(msgs: &[MessageT]) -> bool {
        msgs.iter().any(|m| matches!(m, MessageT::Delta(_)))
    }
}

#[test]
fn dropdown_offers_edit_vehicle_in_reach_only() {
    let drv = Driver::new(true);
    // Vehicle tile adjacent: Edit vehicle present, header
    // is the vehicle's name.
    let entries = drv.world.tile_actions(&drv.reg, [6, 5, 0]);
    assert!(
        entries.contains(&TileAction::EditVehicle),
        "vehicle tile in reach offers Edit vehicle: {entries:?}"
    );
    assert_eq!(drv.world.tile_title(&drv.reg, [6, 5, 0]), "gate car");
    // Own tile carries the tank mount: also in reach.
    assert!(drv
        .world
        .tile_actions(&drv.reg, [5, 5, 0])
        .contains(&TileAction::EditVehicle));
    // Plain pavement adjacent: no vehicle entry.
    assert!(!drv
        .world
        .tile_actions(&drv.reg, [5, 4, 0])
        .contains(&TileAction::EditVehicle));
    // Out of reach pavement: no vehicle entry either.
    assert!(!drv
        .world
        .tile_actions(&drv.reg, [8, 5, 0])
        .contains(&TileAction::EditVehicle));
}

#[test]
fn dropdown_edit_vehicle_opens_session_on_clicked_mount_no_turn() {
    let mut drv = Driver::new(true);
    drv.world.ui.set_menu_style(MenuStyle::Modern);
    let entries = drv.world.tile_actions(&drv.reg, [6, 5, 0]);
    let idx = entries
        .iter()
        .position(|a| *a == TileAction::EditVehicle)
        .expect("Edit vehicle entry");
    let msgs = drv.world.open_context_menu(&drv.reg, [6, 5, 0]);
    assert!(!Driver::has_delta(&msgs), "opening dropdown is not a turn");
    assert_eq!(drv.world.ui_state(), UiState::ContextMenu);
    let msgs = drv.world.execute_context_entry(&drv.reg, idx);
    assert!(!Driver::has_delta(&msgs), "Edit vehicle is not a turn");
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    let session = drv.world.veh_edit_session().expect("session open");
    assert_eq!(session.vehicle_id, 1);
    assert_eq!(session.cursor_mount, [0, 0, 0], "cursor on clicked mount");
}

#[test]
fn palette_edit_vehicle_opens_session_and_refuses_without_vehicle() {
    // Entry exists in the palette index.
    let mut drv = Driver::new(true);
    drv.world.ui.set_menu_style(MenuStyle::Modern);
    assert!(drv
        .world
        .ui
        .palette_entries()
        .iter()
        .any(|e| e.action == PaletteAction::EditVehicle && e.label == "Edit vehicle"));

    // F4, filter to the entry, Enter: session opens (own
    // tile's tank mount wins the target choice), no turn.
    drv.key_code(0x1101 + 3); // F4
    assert_eq!(drv.world.ui_state(), UiState::Palette);
    for c in "edit vehicle".chars() {
        drv.key(c);
    }
    let msgs = drv.key_code(0x1002);
    assert!(!Driver::has_delta(&msgs), "palette Edit vehicle is not a turn");
    assert_eq!(drv.world.ui_state(), UiState::VehicleInteract);
    assert_eq!(
        drv.world.veh_edit_session().unwrap().cursor_mount,
        [-1, 0, 0],
        "own-tile mount is the palette target"
    );

    // No vehicle anywhere: entry still listed, execution
    // refuses by name and stays in Gameplay, no turn.
    let mut drv = Driver::new(false);
    drv.world.ui.set_menu_style(MenuStyle::Modern);
    drv.key_code(0x1101 + 3);
    for c in "edit vehicle".chars() {
        drv.key(c);
    }
    let msgs = drv.key_code(0x1002);
    assert!(!Driver::has_delta(&msgs), "refusal is not a turn");
    assert_eq!(drv.world.ui_state(), UiState::Gameplay);
    assert!(drv.world.veh_edit_session().is_none());
}

#[test]
fn help_rows_cover_veh_interact_honestly() {
    let rows: Vec<_> = KEYBINDINGS
        .iter()
        .filter(|(ctx, _, _, _)| *ctx == "VEH_INTERACT")
        .collect();
    // Every upstream verb key present with upstream name.
    for (key, name, implemented) in [
        ("i", "Install part", true),
        ("r", "Repair part", true),
        ("m", "Mend part", true),
        ("f", "Refill tank/battery", true),
        ("d", "Unload fuel bunker", true),
        ("o", "Remove part", true),
        ("e", "Rename vehicle", true),
        ("s", "Siphon from tank", true),
        ("c", "Change tire", false),
        ("p", "Change part shape", true),
        ("w", "Assign crew", false),
        ("a", "Relabel a portion of a vehicle", true),
    ] {
        assert!(
            rows.iter()
                .any(|(_, k, n, imp)| *k == key && *n == name && *imp == implemented),
            "help row {key} {name} implemented={implemented}"
        );
    }
}
