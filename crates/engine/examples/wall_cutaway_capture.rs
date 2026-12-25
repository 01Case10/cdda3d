//! Wall-cutaway sign-off captures (Joey, 2026-12-24, D1–D7
//! all A): single room inside (on/off A/B, raster + RT),
//! multi-room with the player in the back room (intervening
//! room toward the camera), lab-style partition, noon and
//! midnight. Textured, player billboard seated, default
//! yaw 45 (eye NE: north+east runs stub).
//!
//! Run: cargo run -p engine --example wall_cutaway_capture -- <out-dir>

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::frame::{LightingScene, SkyScene};
use engine::wire::WireScene;
use sim::{DefRegistry, Scene, World};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scene_text(map_in: &[&str], furn_in: &[&str], player: [i32; 3], time: &str) -> String {
    // Scene maps must be multiples of 12 in both axes: pad
    // to 24x24 with grass / empty furniture.
    let pad = |rows: &[&str], fill: char| -> Vec<String> {
        let mut out: Vec<String> = rows
            .iter()
            .map(|r| format!("{r}{}", fill.to_string().repeat(24 - r.len())))
            .collect();
        while out.len() < 24 {
            out.push(fill.to_string().repeat(24));
        }
        out
    };
    let map_owned = pad(map_in, 'g');
    let furn_owned = pad(furn_in, '.');
    let map: Vec<&str> = map_owned.iter().map(|s| s.as_str()).collect();
    let furn: Vec<&str> = furn_owned.iter().map(|s| s.as_str()).collect();
    let map = &map[..];
    let furn = &furn[..];
    let h = map.len();
    let w = map[0].len();
    let air_row = ".".repeat(w);
    let z_air: Vec<String> = (0..h).map(|_| format!("  \"{air_row}\",")).collect();
    let roof: Vec<String> = map
        .iter()
        .map(|row| {
            let r: String = row
                .chars()
                .map(|c| if c == 'g' { '.' } else { 'S' })
                .collect();
            format!("  \"{r}\",")
        })
        .collect();
    let rows = |rs: &[&str]| {
        rs.iter()
            .map(|r| format!("  \"{r}\","))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        r##"name = "wall_cutaway"
seed = 1
time = "{time}"
weather = "clear"
player = [{p0}, {p1}, 0]
view_origin = [{p0}, {p1}, 0]
view_radius = 24
environment = true
emit_outside = true

[z-1]
legend = {{ "." = "t_open_air" }}
map = [
{z_air}
]

[z0]
legend = {{ "g" = "t_grass", "#" = "t_wall", "M" = "t_wall_metal", "." = "t_floor", "D" = "t_door_c", "d" = "t_door_o", "W" = "t_window", "T" = "f_table", "B" = "f_bench" }}
map = [
{map_rows}
]
furn = [
{furn_rows}
]

[z1]
legend = {{ "." = "t_open_air", "S" = "t_shingle_flat_roof" }}
map = [
{roof}
]

[[spawn]]
type = "player"
pos = [{p0}, {p1}, 0]
hp_frac = 255
facing = "RIGHT"
overlays = ["mut_base"]
"##,
        p0 = player[0],
        p1 = player[1],
        z_air = z_air.join("\n"),
        map_rows = rows(map),
        furn_rows = rows(furn),
        roof = roof.join("\n"),
    )
}

const SINGLE: &[&str] = &[
    "gggggggggggggggggggg",
    "gggggggggggggggggggg",
    "gggggggggggggggggggg",
    "gggg##W#######gggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "ggggW.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#####D#####ggggg",
    "gggggggggggggggggggg",
    "gggggggggggggggggggg",
];
const SINGLE_FURN: &[&str] = &[
    "....................",
    "....................",
    "....................",
    "....................",
    ".....T..............",
    "....................",
    "..........T.........",
    "....................",
    ".....T..............",
    "....................",
    "....................",
    "....................",
    "....................",
];
// Player in the SOUTH room; north room intervenes toward
// the NE camera. Partition at y=7 with an open door.
const MULTI: &[&str] = &[
    "gggggggggggggggggggg",
    "gggggggggggggggggggg",
    "gggg###########ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#####d#####ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#.........#ggggg",
    "gggg#####D#####ggggg",
    "gggggggggggggggggggg",
];
const MULTI_FURN: &[&str] = &[
    "....................",
    "....................",
    "....................",
    ".....T..............",
    "....................",
    "..........T.........",
    "....................",
    "....................",
    ".....T..............",
    "....................",
    "..........T.........",
    "....................",
    "....................",
    "....................",
];
// Lab-style: metal walls, partition with closed door,
// player in the south room, benches.
const LAB: &[&str] = &[
    "gggggggggggggggggggg",
    "gggggggggggggggggggg",
    "ggggMMMMMMMMMMMggggg",
    "ggggM.........Mggggg",
    "ggggM.........Mggggg",
    "ggggM.........Mggggg",
    "ggggMMMMMDMMMMMggggg",
    "ggggM.........Mggggg",
    "ggggM.........Mggggg",
    "ggggM.........Mggggg",
    "ggggMMMMMMMMMMMggggg",
    "gggggggggggggggggggg",
];
const LAB_FURN: &[&str] = &[
    "....................",
    "....................",
    "....................",
    ".....B...B..........",
    "....................",
    ".....B...B..........",
    "....................",
    ".....B...B..........",
    "....................",
    ".....B...B..........",
    "....................",
    "....................",
];

fn build_args(map: &[&str], furn: &[&str], player: [i32; 3], time: &str) -> CaptureArgs {
    let root = root();
    let textures = {
        let local = root.join("assets/ultica_run1");
        if local.join("materials.json").exists() {
            local
        } else {
            PathBuf::from("/home/hatch/workspace/cdda-voxel/assets/ultica_run1")
        }
    };
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let scene = Scene::parse(&scene_text(map, furn, player, time)).expect("scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&textures).expect("table loads");
    let wire = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        Some(&*table),
    );
    println!(
        "player {player:?} time {time}: roof_cuts={} wall_cuts(NE)={} wall_cuts(SW)={}",
        wire.roof_cuts.len(),
        wire.wall_cuts([1, -1], true).len(),
        wire.wall_cuts([-1, 1], true).len(),
    );
    let lit = LightingScene::from_snapshot(&snap, wire.min_game_z);
    let sky = SkyScene::from_snapshot(&snap);
    let billboards = billboard::atlas::SpriteAtlas::load(&textures)
        .ok()
        .and_then(|atlas| wire.billboard_scene(atlas));
    let wire = wire.with_companions(None, Some(lit));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.size = (1280, 720);
    args.cutaway_z = 1;
    args.textures = Some(textures);
    args.lighting = wire.lighting.clone();
    args.sky = sky;
    args.billboards = billboards;
    args.wire = Some(wire);
    args.camera_target = (player[0] as f32 + 0.5, player[1] as f32 + 0.5);
    args.yaw_deg = 45.0;
    args.wall_eye_dir = engine::cutaway::eye_dir_for_yaw(45.0);
    args.pitch_deg = 45.0;
    args.distance = 24.0;
    args
}

fn shot(args: &CaptureArgs, out: PathBuf, renderer: RendererKind, wall_on: bool) {
    let mut a = args.clone();
    a.out = out.clone();
    a.renderer = renderer;
    a.wall_cutaway = wall_on;
    match run_capture(&a) {
        Ok(o) => println!("wrote {} ({} quads/leaves)", out.display(), o.quads),
        Err(e) => println!("FAILED {}: {e}", out.display()),
    }
}

fn main() {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "/home/hatch/workspace/your_files/wall-cutaway-2026-12-24".into()),
    );
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let single = build_args(SINGLE, SINGLE_FURN, [9, 6, 0], "noon");
    shot(&single, out_dir.join("single-inside-raster-noon-on-cornerpost.png"), RendererKind::Raster, true);
    shot(&single, out_dir.join("single-inside-raster-noon-off-cornerpost.png"), RendererKind::Raster, false);
    shot(&single, out_dir.join("single-inside-rt-noon-on-cornerpost.png"), RendererKind::Rt, true);
    let single_night = build_args(SINGLE, SINGLE_FURN, [9, 6, 0], "midnight");
    shot(&single_night, out_dir.join("single-inside-raster-midnight-on-cornerpost.png"), RendererKind::Raster, true);
    let multi = build_args(MULTI, MULTI_FURN, [9, 9, 0], "noon");
    shot(&multi, out_dir.join("multi-backroom-raster-noon-on-cornerpost.png"), RendererKind::Raster, true);
    shot(&multi, out_dir.join("multi-backroom-rt-noon-on-cornerpost.png"), RendererKind::Rt, true);
    // Back corner (SW, farthest from NE camera) at default
    // and worst-case low pitch / close distance.
    let corner = build_args(SINGLE, SINGLE_FURN, [5, 8, 0], "noon");
    shot(&corner, out_dir.join("back-corner-raster-noon-on-cornerpost.png"), RendererKind::Raster, true);
    let mut corner_low = corner.clone();
    corner_low.pitch_deg = 20.0;
    corner_low.distance = 12.0;
    shot(&corner_low, out_dir.join("back-corner-lowpitch-raster-noon-on-cornerpost.png"), RendererKind::Raster, true);
    let lab = build_args(LAB, LAB_FURN, [9, 8, 0], "noon");
    shot(&lab, out_dir.join("lab-partition-raster-noon-on-cornerpost.png"), RendererKind::Raster, true);
    shot(&lab, out_dir.join("lab-partition-rt-noon-on-cornerpost.png"), RendererKind::Rt, true);
}
