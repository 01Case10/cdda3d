//! Street-lamp base flush lane (2026-12-29): in-context
//! capture of a street light on its sidewalk tile,
//! for before/after comparison. Pack via ULTICA_PACK_DIR
//! (live pack = before, spliced scratch pack = after);
//! output path is argv[1]. Raster path, noon, gameplay
//! oblique plus a closer base-contact shot (argv[1]
//! with `-close` inserted before the extension).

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

fn main() {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("usage: streetlamp_capture <out.png>"),
    );
    let root = root();
    let textures = textures_dir(&root);
    println!("textures pack: {}", textures.display());
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    // Small street scene (the full city wire build is
    // minutes in a debug binary): sidewalk + pavement +
    // grass, street lights beside bench/trashcan/mailbox/
    // utility pole, building front for scale. Lamp under
    // test at (8, 4) on t_sidewalk, as citygen seats it.
    let text = r#"
name = "streetlamp_base"
seed = 1
time = "noon"
weather = "clear"
player = [8, 10, 0]
view_origin = [8, 10, 0]
view_radius = 30
environment = true
emit_outside = true

[z0]
legend = { "g" = "t_grass", "c" = "t_sidewalk", "b" = "t_pavement", "d" = "t_manhole", "x" = "t_tree", "h" = "t_tree_pine", "j" = "t_shrub", "n" = "t_wall", "m" = "t_window", "A" = "t_door_c", "q" = "t_floor", "Q" = "f_street_light", "R" = "f_bench_park", "W" = "f_trashcan", "T" = "f_mailbox", "1" = "f_utility_pole", "U" = "f_bench" }
map = [
  "gggggggggggggggggggggggg",
  "gggggggggggggggggghggggg",
  "gggxgggggggggggggggggggg",
  "gggggggggggggggggggggggg",
  "cccccccccccccccccccccccc",
  "bbbbbbbbbbbbbbbbbbbbbbbb",
  "bbbbbbbbbbbbdbbbbbbbbbbb",
  "bbbbbbbbbbbbbbbbbbbbbbbb",
  "bbbbbbbbbbbbbbbbbbbbbbbb",
  "cccccccccccccccccccccccc",
  "gggggggggggggggggggggggg",
  "ggggggjgggggggggggggxggg",
  "ggnnnmnnnAnmnngggggggggg",
  "ggqqqqqqqqqqqqgggggggggg",
  "ggqqqqqqqqqqqqgggggggggg",
  "ggnnnnnnnnnnnngggggggggg",
  "gggggggggggggggggggggggg",
  "gggggggggggggggggggggggg",
  "gggggggggggggggggggggggg",
  "gggggggggggggggggggggggg",
  "gggggggggggggggggggggggg",
  "gggggggggggggggggggggggg",
  "gggggggggggggggggggggggg",
  "gggggggggggggggggggggggg",
]
furn = [
  "........................",
  "........................",
  "........................",
  "........................",
  "........Q..R..W..T..Q...",
  "........................",
  "........................",
  "........................",
  "........................",
  "....1...........U.......",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
  "........................",
]
"#;
    let scene = Scene::parse(text).expect("street scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("city world builds");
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
    args.size = (960, 540);
    args.cutaway_z = 0;
    args.textures = Some(textures);
    args.lighting = wire.lighting.clone();
    args.sky = sky;
    args.wire = Some(wire);
    // Gameplay oblique on the (8, 4) lamp, then close
    // on the base/ground contact.
    for (path, target, yaw, pitch, dist) in [
        (out.clone(), (8.0f32, 4.0f32), 225.0f32, 42.0f32, 14.0f32),
        (
            out.with_file_name(format!(
                "{}-close.png",
                out.file_stem().unwrap().to_string_lossy()
            )),
            (8.0, 4.0),
            225.0,
            30.0,
            6.0,
        ),
    ] {
        let mut a = args.clone();
        a.out = path.clone();
        a.camera_target = target;
        a.yaw_deg = yaw;
        a.pitch_deg = pitch;
        a.distance = dist;
        match run_capture(&a) {
            Ok(_) => println!("wrote {}", path.display()),
            Err(e) => println!("FAILED {}: {e}", path.display()),
        }
    }
}
