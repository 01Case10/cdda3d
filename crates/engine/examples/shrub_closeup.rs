//! Isolated shrub close-ups (shrub model shape lane,
//! 2026-12-08): one `t_shrub` from front/back/left/right
//! and one `t_underbrush`, textured RT renders through the
//! wire path, so the model shape is judged in-engine, not
//! only on voxelizer strips. Run:
//!   ULTICA_PACK_DIR=<pack> cargo run -p engine \
//!     --example shrub_closeup -- <out-dir>
//! The pack actually used is printed; ULTICA_PACK_DIR
//! points at a scratch regen when the in-tree pack is the
//! shared main-tree symlink.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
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

/// One plant tile centred in a floor room; player parked
/// in the far corner, out of the close-up frame.
fn scene_text(plant: &str) -> String {
    let mut rows: Vec<String> = Vec::new();
    for y in 0..12 {
        let mut row = String::new();
        for x in 0..12 {
            row.push(if x == 5 && y == 5 { 'S' } else { '.' });
        }
        rows.push(format!("  \"{row}\","));
    }
    format!(
        "name = \"shrub_closeup\"\nseed = 1\ntime = \"noon\"\nweather = \"clear\"\n\
         player = [0, 11, 0]\nenvironment = true\n\n[z0]\n\
         legend = {{ \".\" = \"t_grass\", \"S\" = \"{plant}\" }}\nmap = [\n{}\n]\n\n\
         [[spawn]]\ntype = \"player\"\npos = [0, 11, 0]\nhp_frac = 255\nfacing = \"NONE\"\n",
        rows.join("\n")
    )
}

fn shot(plant: &str, yaw: f32, out: PathBuf) {
    let root = root();
    let textures = textures_dir(&root);
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let scene = Scene::parse(&scene_text(plant)).expect("scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&textures).expect("table loads");
    let wire = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        Some(&table),
    );
    let shrubs = wire.shrubs.as_ref().map_or(0, |s| s.placements.len());
    println!(
        "{plant} yaw {yaw}: {shrubs} shrub placement(s), pack {}",
        textures.display()
    );
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.renderer = RendererKind::Rt;
    args.textures = Some(textures);
    args.wire = Some(wire);
    args.cutaway_z = 0;
    args.camera_target = (5.5, 5.5);
    args.yaw_deg = yaw;
    args.pitch_deg = 28.0;
    args.distance = 4.2;
    args.size = (800, 600);
    args.out = out.clone();
    match run_capture(&args) {
        Ok(_) => println!("wrote {}", out.display()),
        Err(e) => println!("FAILED {}: {e}", out.display()),
    }
}

fn main() {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "/home/hatch/workspace/city-captures-shrub-v2".into()),
    );
    std::fs::create_dir_all(&out_dir).expect("out dir");
    for (name, yaw) in [
        ("front", 0.0),
        ("back", 180.0),
        ("left", 90.0),
        ("right", 270.0),
    ] {
        shot("t_shrub", yaw, out_dir.join(format!("shrub-{name}-v4.png")));
    }
    shot("t_underbrush", 0.0, out_dir.join("underbrush-front-v4.png"));
    shot("t_underbrush", 90.0, out_dir.join("underbrush-left-v4.png"));
}
