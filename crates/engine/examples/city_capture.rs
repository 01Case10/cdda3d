//! P4 city captures (city-scene plan 2026-11-30): textured
//! renders of the wire-fed city at the three D5 poses, plus a
//! midnight oblique. Run:
//!   VK_ICD_FILENAMES=~/workspace/stage-a-debs/lvp_icd_local.json \
//!     cargo run -p engine --example city_capture -- <out-dir>
//! Writes city-vista-noon.png, city-grazing-noon.png,
//! city-oblique-noon.png, city-oblique-midnight.png (RT path),
//! and city-oblique-noon-raster.png for the raster path.
//! Mode "rt-fine" instead writes the *-fine.png set: the same
//! noon poses with the fine-prop scene seated.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::frame::{LightingScene, SkyScene};
use engine::wire::WireScene;
use sim::{DefRegistry, Scene, World};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Asset pack: ULTICA_PACK_DIR (scratch regen) wins; else
/// the in-tree pack, else the main tree's copy (a fresh
/// worktree may not have the untracked pack).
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

fn build_args(time_swap: Option<&str>) -> CaptureArgs {
    build_args_props(time_swap, true)
}

/// Capture variant with the player + view origin at the city
/// centre: the sim's 60-tile view bubble then covers the middle
/// of the city, so an oblique frame shows a full disc of city
/// instead of the spawn corner's quarter-disc.
fn build_args_centre(time_swap: Option<&str>) -> CaptureArgs {
    build_args_centre_props(time_swap, false)
}

fn build_args_centre_props(time_swap: Option<&str>, with_props: bool) -> CaptureArgs {
    let root = root();
    let textures = textures_dir(&root);
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let text = std::fs::read_to_string(root.join("crates/sim/scenes/city.toml"))
        .expect("city scene read");
    let mut text = text.replace("[2, 141, 0]", "[72, 72, 0]");
    if let Some(t) = time_swap {
        text = text.replace("time = \"noon\"", &format!("time = \"{t}\""));
    }
    let scene = Scene::parse(&text).expect("centre scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("centre world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&textures).expect("table loads");
    // from_wire seats props+trees from the table itself
    // (2026-11-30) — this site used to load the table and
    // then discard it (`let _ = table`), which is exactly
    // how the city captures lost their fine models. The
    // rt-fine mode's with_props contrast is chosen at the
    // constructor: Some(table) seats, None stays bare.
    let wire = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        with_props.then_some(&*table),
    );
    let lit = LightingScene::from_snapshot(&snap, wire.min_game_z);
    let sky = SkyScene::from_snapshot(&snap);
    let wire = wire.with_companions(None, Some(lit));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.renderer = RendererKind::Rt;
    args.size = (960, 540);
    args.cutaway_z = 0;
    args.textures = Some(textures);
    args.lighting = wire.lighting.clone();
    args.sky = sky;
    args.wire = Some(wire);
    args
}

fn build_args_props(time_swap: Option<&str>, with_props: bool) -> CaptureArgs {
    let root = root();
    let textures = textures_dir(&root);
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let text = std::fs::read_to_string(root.join("crates/sim/scenes/city.toml"))
        .expect("city scene read");
    let text = match time_swap {
        Some(t) => text.replace("time = \"noon\"", &format!("time = \"{t}\"")),
        None => text,
    };
    let scene = Scene::parse(&text).expect("city scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("city world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&textures).expect("table loads");
    // The with_props contrast is now fine-models-on vs off,
    // chosen at the constructor (2026-11-30): the "on" scene
    // carries props AND trees, both seated by from_wire.
    let wire = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        with_props.then_some(&*table),
    );
    let lit = LightingScene::from_snapshot(&snap, wire.min_game_z);
    let sky = SkyScene::from_snapshot(&snap);
    let wire = wire.with_companions(None, Some(lit));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.renderer = RendererKind::Rt;
    args.size = (960, 540);
    args.cutaway_z = 0;
    args.textures = Some(textures);
    args.lighting = wire.lighting.clone();
    args.sky = sky;
    args.wire = Some(wire);
    args
}

fn shot(args: &CaptureArgs, out: PathBuf, target: (f32, f32), yaw: f32, pitch: f32, dist: f32) {
    let mut a = args.clone();
    a.out = out.clone();
    a.camera_target = target;
    a.yaw_deg = yaw;
    a.pitch_deg = pitch;
    a.distance = dist;
    match run_capture(&a) {
        Ok(_) => println!("wrote {}", out.display()),
        Err(e) => println!("FAILED {}: {e}", out.display()),
    }
}

fn main() {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "/home/hatch/workspace/your_files".into()),
    );
    let mode = std::env::args().nth(2).unwrap_or_else(|| "all".into());
    println!("textures pack: {}", textures_dir(&root()).display());
    if mode == "raster-props" {
        let mut raster = build_args(None);
        raster.renderer = RendererKind::Raster;
        shot(&raster, out_dir.join("city-oblique-noon-raster.png"), (72.0, 72.0), 225.0, 52.0, 170.0);
        return;
    }
    if mode == "rt-fine-oblique" {
        // Just the centre oblique fine shot (shrub shape
        // lane proof), fresh filename for the image cache.
        let centre = build_args_centre_props(None, true);
        shot(&centre, out_dir.join("city-oblique-noon-fine-v2.png"), (72.0, 72.0), 225.0, 52.0, 150.0);
        return;
    }
    if mode == "rt-fine" {
        // RT captures WITH the fine-prop scene seated (fix/rt-fine-span):
        // standing terrain carries its texture only in its fine
        // voxelizer model, so these are the captures that show
        // textured walls/trees. Vista + grazing from the spawn
        // corner, oblique from the centre viewpoint.
        let noon = build_args_props(None, true);
        shot(&noon, out_dir.join("city-vista-noon-fine.png"), (2.0, 128.0), 180.0, 6.0, 16.0);
        shot(&noon, out_dir.join("city-grazing-noon-fine.png"), (2.0, 110.0), 180.0, 2.0, 10.0);
        let centre = build_args_centre_props(None, true);
        shot(&centre, out_dir.join("city-oblique-noon-fine.png"), (72.0, 72.0), 225.0, 52.0, 150.0);
        return;
    }
    // The default RT captures run without the fine-prop scene
    // (the P4 baseline set). The "rt-fine" mode above re-takes
    // them with props seated; that used to fail with a fine tree
    // span rejection ([12, 4362, 45]) until fix/rt-fine-span
    // raised build_tree's auto-depth cap.
    let noon = build_args_props(None, false);
    // Vista: down the west street from the spawn corner.
    shot(&noon, out_dir.join("city-vista-noon.png"), (2.0, 128.0), 180.0, 6.0, 16.0);
    // Grazing: low over the road, looking north along it
    // (close orbit distance so the road surface fills the frame).
    shot(&noon, out_dir.join("city-grazing-noon.png"), (2.0, 110.0), 180.0, 2.0, 10.0);
    // Rooftop oblique from the centre viewpoint (the view
    // bubble is centred there, so the frame fills with city).
    let centre = build_args_centre(None);
    shot(&centre, out_dir.join("city-oblique-noon.png"), (72.0, 72.0), 225.0, 52.0, 150.0);
    // Midnight oblique (sim time swapped; streetlights carry it).
    let midnight = build_args_centre(Some("midnight"));
    shot(&midnight, out_dir.join("city-oblique-midnight.png"), (72.0, 72.0), 225.0, 52.0, 150.0);
}
