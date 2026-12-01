//! Conditional-cutaway sign-off captures (Joey's rule,
//! 2026-11-30): the roofed house from
//! `crates/sim/scenes/roofed_house_explicit.toml`, re-authored
//! with the live posture (`environment = true`,
//! `emit_outside = true` — the fixture file itself predates
//! both and keeps them off), in the three postures Joey asked
//! to see before merging:
//!
//! 1. player outside, cannot see in -> roof stays;
//! 2. player outside, sees in through the north window ->
//!    roof cut;
//! 3. player inside -> roof cut.
//!
//! The visibility in each snapshot is the sim's own (computed
//! from the player position), and each shot prints the
//! derived `roof_cuts` count so the picture and the rule's
//! verdict can be checked against each other: 0 cuts in
//! scenario 1, the full 36-column footprint in 2 and 3.
//!
//! Run:
//!   VK_ICD_FILENAMES=~/workspace/stage-a-debs/lvp_icd_local.json \
//!     cargo run -p engine --example cutaway_capture -- <out-dir>

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::frame::{LightingScene, SkyScene};
use engine::wire::WireScene;
use sim::{DefRegistry, Scene, World};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scene_text(player: [i32; 3]) -> String {
    format!(
        r##"name = "cutaway_house"
seed = 1
time = "noon"
weather = "clear"
player = [{p0}, {p1}, 0]
view_origin = [{p0}, {p1}, 0]
view_radius = 12
environment = true
emit_outside = true

[z-1]
legend = {{ "." = "t_open_air" }}
map = [
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
]

[z0]
legend = {{ "g" = "t_grass", "#" = "t_wall", "." = "t_floor", "D" = "t_door_c", "W" = "t_window", "T" = "f_table" }}
map = [
  "gggggggggggg",
  "gggggggggggg",
  "gggggggggggg",
  "ggg##W###ggg",
  "ggg#....#ggg",
  "ggg#....#ggg",
  "gggW....#ggg",
  "ggg#....#ggg",
  "ggg###D##ggg",
  "gggggggggggg",
  "gggggggggggg",
  "gggggggggggg",
]
furn = [
  "............",
  "............",
  "............",
  "............",
  "............",
  ".....T......",
  "............",
  "............",
  "............",
  "............",
  "............",
  "............",
]

[z1]
legend = {{ "." = "t_open_air", "S" = "t_shingle_flat_roof" }}
map = [
  "............",
  "............",
  "............",
  "...SSSSSS...",
  "...SSSSSS...",
  "...SSSSSS...",
  "...SSSSSS...",
  "...SSSSSS...",
  "...SSSSSS...",
  "............",
  "............",
  "............",
]

[[spawn]]
type = "player"
pos = [{p0}, {p1}, 0]
hp_frac = 255
facing = "RIGHT"
overlays = ["mut_base"]
"##,
        p0 = player[0],
        p1 = player[1]
    )
}

fn build_args(player: [i32; 3]) -> (CaptureArgs, usize) {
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
    let scene = Scene::parse(&scene_text(player)).expect("scene parses");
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
    let cuts = wire.roof_cuts.len();
    if std::env::var("CUTAWAY_DEBUG").is_ok() {
        let g = lighting::proto_adapter::grid_from_snapshot(&snap);
        for xy in [(5, 4), (5, 5), (4, 4), (5, 3), (3, 6), (6, 8)] {
            let t = g.get(xy.0, xy.1, 0);
            eprintln!("tile {:?}: lit={:?} seen={} outside={} occ={}", xy, t.lit, t.seen, t.outside, t.occluding);
        }
        for y in 2..=8 {
            let mut row = String::new();
            for x in 2..=9 {
                let t = g.get(x, y, 0);
                row.push(match (t.outside, t.visibility()) {
                    (true, _) => '.',
                    (false, lighting::Visibility::Visible) => 'V',
                    (false, lighting::Visibility::Memorized) => 'm',
                    (false, lighting::Visibility::Hidden) => '#',
                });
            }
            eprintln!("grid y={y}: {row}");
        }
    }
    let lit = LightingScene::from_snapshot(&snap, wire.min_game_z);
    let sky = SkyScene::from_snapshot(&snap);
    let wire = wire.with_companions(None, Some(lit));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".into();
    args.renderer = RendererKind::Rt;
    args.size = (960, 540);
    // Live posture: cutaway_z is the TOP KEPT LEVEL, so 1
    // keeps the roof level (player z + 1); the conditional
    // rule then decides per building whether it is drawn.
    args.cutaway_z = 1;
    args.textures = Some(textures);
    args.lighting = wire.lighting.clone();
    args.sky = sky;
    args.wire = Some(wire);
    (args, cuts)
}

fn shot(args: &CaptureArgs, out: PathBuf) {
    let mut a = args.clone();
    a.out = out.clone();
    // One fixed pose for all three scenarios so the only
    // difference between frames is the rule's verdict:
    // oblique from the south-west, the door side.
    a.camera_target = (5.5, 5.5);
    a.yaw_deg = 225.0;
    a.pitch_deg = 52.0;
    a.distance = 30.0;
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
    // (name, player pos, expected roof_cuts)
    let scenarios: [(&str, [i32; 3], usize); 3] = [
        ("cutaway-s1-outside-blind-2026-11-30.png", [11, 11, 0], 0),
        ("cutaway-s2-outside-window-2026-11-30.png", [5, 2, 0], 36),
        ("cutaway-s3-inside-2026-11-30.png", [5, 5, 0], 36),
    ];
    for (name, player, expect) in scenarios {
        let (args, cuts) = build_args(player);
        println!(
            "{name}: player {player:?} -> roof_cuts = {cuts} (expected {expect}){}",
            if cuts == expect { "" } else { "  <-- MISMATCH" }
        );
        shot(&args, out_dir.join(name));
    }
}
