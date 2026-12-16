//! Slice 3 capture harness: renders the Classic vehicle
//! screen (browse / install / confirm) for the gate
//! fixture vehicle into text captures at 132x45.
//! Usage: veh_classic_capture <out_dir>

use std::path::PathBuf;

use proto::{InputKind, InputT};
use sim::ui::CellGrid;
use sim::{DefRegistry, Scene, World};

fn main() {
    let out_dir = PathBuf::from(std::env::args().nth(1).expect("out_dir arg"));
    std::fs::create_dir_all(&out_dir).expect("create out dir");
    let defs = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/sim-defs/generated/defs.json");
    let reg = DefRegistry::load(&defs).expect("registry loads");
    let row = "RRRRRRRRRRRR";
    let map = (0..12)
        .map(|_| format!("  \"{row}\","))
        .collect::<Vec<_>>()
        .join("\n");
    let scene_text = format!(
        r#"
name = "veh_classic_capture"
seed = 1
time = "noon"
weather = "clear"
player = [5, 5, 0]
environment = true
skills = {{ mechanics = 1 }}
[[carried]]
type = "car_headlight"
count = 1
[[carried]]
type = "seat"
count = 1
[[carried]]
type = "screwdriver"
count = 1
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
    );
    let scene = Scene::parse(&scene_text).expect("scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    let _ = world.snapshot(&reg);
    let key = |world: &mut World, code: i32| {
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = code;
        input.pressed = true;
        let _ = world.apply_input(&reg, &input);
    };
    let capture = |world: &World, name: &str| {
        let view = world.veh_edit_view(&reg).expect("view");
        let mut grid = CellGrid::new(132, 45);
        sim::veh_classic::render(&mut grid, Some(&view));
        let text = grid.row_strings().join("\n");
        let path = out_dir.join(name);
        std::fs::write(&path, text).expect("write capture");
        println!("{}", path.display());
    };
    key(&mut world, 'e' as i32);
    key(&mut world, 'l' as i32);
    capture(&world, "01-classic-browse.txt");
    key(&mut world, 'i' as i32);
    capture(&world, "02-classic-install.txt");
    let view = world.veh_edit_view(&reg).expect("view");
    let idx = view
        .install_candidates
        .iter()
        .position(|c| c.string_id == "headlight")
        .expect("headlight candidate");
    for _ in 0..idx {
        key(&mut world, 'j' as i32);
    }
    key(&mut world, 0x1002); // Enter -> Confirm
    capture(&world, "03-classic-confirm.txt");
}
