//! Turret-wire captures (2026-12-08, Joey "fix the coarse
//! wire issue"): armored_car / apc / humvee spawned in the
//! sim from their real prototype layouts
//! (crates/sim/tests/fixtures/armored_vehicles.txt), derived
//! through the wire path (TileDefs + Snapshot ->
//! WireScene::from_wire), captured textured raster. Before
//! the turret-def synthesis these vehicles could not spawn
//! in the sim at all and rendered coarse on the wire.
//! Run:
//!   VK_ICD_FILENAMES=~/workspace/stage-a-debs/lvp_icd_local.json \
//!     cargo run -p engine --example vehicle_turret_capture -- <out-dir>

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::frame::{LightingScene, SkyScene};
use engine::wire::WireScene;
use sim::{DefRegistry, Scene, World};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn textures_dir(root: &std::path::Path) -> PathBuf {
    if let Ok(d) = std::env::var("ULTICA_PACK_DIR") {
        return PathBuf::from(d);
    }
    let local = root.join("assets/ultica_run1");
    if local.join("materials.json").exists() {
        local
    } else {
        PathBuf::from("/home/hatch/workspace/cdda-voxel/assets/ultica_run1")
    }
}

fn scene_text(name: &str) -> String {
    let fixture = root().join("crates/sim/tests/fixtures/armored_vehicles.txt");
    let text = std::fs::read_to_string(&fixture).expect("armored fixture readable");
    let mut out = String::from(
        "name = \"turret_capture\"\nseed = 1\ntime = \"noon\"\nweather = \"clear\"\n\
         player = [11, 19, 0]\n\n[z0]\nlegend = { \",\" = \"t_grass\", \"R\" = \"t_pavement\" }\nmap = [\n",
    );
    for y in 0..24 {
        let row = if (10..17).contains(&y) {
            format!("{}{}{}", ",".repeat(6), "R".repeat(12), ",".repeat(6))
        } else {
            ",".repeat(24)
        };
        out.push_str(&format!("  \"{row}\",\n"));
    }
    out.push_str("]\n\n[[vehicle]]\nid = 1\n");
    out.push_str(&format!("name = \"{name}\"\nface_deg = 0.0\norigin = [12, 12, 0]\n"));
    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f[0] != name {
            continue;
        }
        let flags = if f[4] == "1" { 4 } else { 0 };
        out.push_str(&format!(
            "\n[[vpart]]\nvehicle = 1\ntype = \"{}\"\nmount = [{}, {}, 0]\nhp_frac = 255\nflags = {flags}\n",
            f[3], f[1], f[2]
        ));
    }
    out
}

fn capture(name: &str, out_dir: &PathBuf) {
    let root = root();
    let textures = textures_dir(&root);
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let scene = Scene::parse(&scene_text(name)).expect("scene parses");
    let mut world = World::from_scene(&reg, &scene)
        .unwrap_or_else(|e| panic!("{name} spawns in sim: {e}"));
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&textures).expect("table loads");
    let wire = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        Some(&*table),
    );
    let lit = LightingScene::from_snapshot(&snap, wire.min_game_z);
    let sky = SkyScene::from_snapshot(&snap);
    let wire = wire.with_companions(None, Some(lit));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.renderer = RendererKind::Raster;
    args.size = (1280, 800);
    args.cutaway_z = 0;
    args.textures = Some(textures);
    args.lighting = wire.lighting.clone();
    args.sky = sky;
    args.camera_target = (11.5, 13.0);
    args.yaw_deg = 45.0;
    args.pitch_deg = 38.0;
    args.distance = 16.0;
    args.out = out_dir.join(format!("{name}-wire-raster.png"));
    args.wire = Some(wire);
    match run_capture(&args) {
        Ok(o) => println!(
            "wrote {} ({}x{}, {} quads, {} distinct colors)",
            o.out.display(),
            o.size.0,
            o.size.1,
            o.quads,
            o.distinct_colors
        ),
        Err(e) => println!("capture {name} failed: {e}"),
    }
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("captures"));
    std::fs::create_dir_all(&out_dir).expect("out dir");
    for name in ["armored_car", "apc", "humvee"] {
        capture(name, &out_dir);
    }
}
