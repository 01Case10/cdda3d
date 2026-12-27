//! Black-unseen slice 4 capture sheets (Joey, 2026-12-24).
//! Renders sim wire scenes textured, raster + RT, Auto vs
//! ForceSky (before/after), into the output dir argument.
//!
//! Staging note: sim scenes start the player indoors, so
//! exterior/rooftop/basement shots stage the policy's
//! player tile at the named tile (verdict read from the
//! scene's own light grid) and point the camera there —
//! the classification inputs are the scene's real data,
//! only the player's standing tile is staged.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::capture::{CaptureArgs, RendererKind};
use engine::frame::{self, LightingScene, SkyScene};
use engine::wire::WireScene;
use lighting::{BackgroundMode, BackgroundPolicy};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Scene {
    wire: WireScene,
    lighting: LightingScene,
    player: [i32; 3],
}

fn load_scene(name: &str, textures: &Path) -> Scene {
    let reg = sim::DefRegistry::load(&root().join("tools/sim-defs/generated/defs.json"))
        .expect("registry");
    let scene = sim::Scene::load_file(&root().join(format!("crates/sim/scenes/{name}.toml")))
        .expect("scene");
    let mut world = sim::World::from_scene(&reg, &scene).expect("world");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(textures).ok();
    let resolver = engine::wire::palette_resolver(&defs);
    let wire = WireScene::from_wire(&defs, &snap, &resolver, table.as_deref());
    let lighting = LightingScene::from_snapshot_with_defs(&snap, wire.min_game_z, &defs);
    let wire = wire.with_companions(None, Some(lighting.clone()));
    let player = wire
        .entities
        .iter()
        .find(|e| e.sprite_id == "player_male" || e.sprite_id == "player_female")
        .map(|e| e.pos)
        .unwrap_or([0, 0, 0]);
    Scene {
        wire,
        lighting,
        player,
    }
}

fn gpu() -> (wgpu::Device, wgpu::Queue) {
    pollster::block_on(async {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .expect("adapter");
        println!("adapter: {}", adapter.get_info().name);
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("background-captures"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .expect("device")
    })
}

struct Shot {
    name: &'static str,
    scene: &'static str,
    /// Staged player tile; None = scene's real player.
    stage_player: Option<[i32; 3]>,
    target: (f32, f32),
    yaw: f32,
    pitch: f32,
    distance: f32,
    cutaway_z: i32,
    hour: f32,
    before_after: bool,
}

fn main() {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "background-captures".into()),
    );
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let textures = root().join("assets/ultica_run1");
    let (device, queue) = gpu();
    let atlas = billboard::atlas::SpriteAtlas::load(&textures).ok();

    let shots = [
        Shot { name: "lab-inside", scene: "parity_lab", stage_player: None, target: (8.5, 8.5), yaw: 45.0, pitch: 45.0, distance: 28.0, cutaway_z: 1, hour: 12.0, before_after: true },
        Shot { name: "house-interior", scene: "street_block", stage_player: None, target: (5.5, 5.5), yaw: 45.0, pitch: 45.0, distance: 28.0, cutaway_z: 1, hour: 12.0, before_after: true },
        Shot { name: "window-inside", scene: "street_block", stage_player: None, target: (5.5, 5.5), yaw: 180.0, pitch: 20.0, distance: 18.0, cutaway_z: 0, hour: 12.0, before_after: false },
        Shot { name: "house-exterior", scene: "street_block", stage_player: Some([14, 5, 0]), target: (5.5, 5.5), yaw: 90.0, pitch: 35.0, distance: 30.0, cutaway_z: 1, hour: 12.0, before_after: false },
        Shot { name: "street-outside-noon", scene: "street_block", stage_player: Some([20, 5, 0]), target: (20.5, 5.5), yaw: 45.0, pitch: 45.0, distance: 28.0, cutaway_z: 1, hour: 12.0, before_after: true },
        Shot { name: "street-outside-midnight", scene: "street_block", stage_player: Some([20, 5, 0]), target: (20.5, 5.5), yaw: 45.0, pitch: 45.0, distance: 28.0, cutaway_z: 1, hour: 0.0, before_after: false },
        Shot { name: "street-pitch20", scene: "street_block", stage_player: Some([20, 5, 0]), target: (20.5, 5.5), yaw: 45.0, pitch: 20.0, distance: 28.0, cutaway_z: 1, hour: 12.0, before_after: false },
        Shot { name: "street-pitch45", scene: "street_block", stage_player: Some([20, 5, 0]), target: (20.5, 5.5), yaw: 45.0, pitch: 45.0, distance: 28.0, cutaway_z: 1, hour: 12.0, before_after: false },
        Shot { name: "street-pitch85", scene: "street_block", stage_player: Some([20, 5, 0]), target: (20.5, 5.5), yaw: 45.0, pitch: 85.0, distance: 28.0, cutaway_z: 1, hour: 12.0, before_after: false },
        Shot { name: "multistorey", scene: "multistorey", stage_player: None, target: (7.5, 7.5), yaw: 45.0, pitch: 45.0, distance: 34.0, cutaway_z: 2, hour: 12.0, before_after: true },
        Shot { name: "rooftop", scene: "multistorey", stage_player: Some([7, 7, 2]), target: (7.5, 7.5), yaw: 45.0, pitch: 35.0, distance: 34.0, cutaway_z: 2, hour: 12.0, before_after: false },
        Shot { name: "basement", scene: "underground_lab", stage_player: Some([4, 4, -1]), target: (4.5, 4.5), yaw: 45.0, pitch: 45.0, distance: 28.0, cutaway_z: 0, hour: 12.0, before_after: true },
    ];

    // Optional recapture controls: BG_SHOTS=name,name limits
    // the sheet; BG_SUFFIX=-noframe renames Auto outputs so a
    // fix recapture sits beside the shots it supersedes.
    let only: Vec<String> = std::env::var("BG_SHOTS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let auto_suffix = std::env::var("BG_SUFFIX").unwrap_or_default();
    let mut cache: std::collections::HashMap<&str, Arc<Scene>> = Default::default();
    for shot in &shots {
        if !only.is_empty() && !only.iter().any(|n| n == shot.name) {
            continue;
        }
        let scene = cache
            .entry(shot.scene)
            .or_insert_with(|| Arc::new(load_scene(shot.scene, &textures)))
            .clone();
        let player = shot.stage_player.unwrap_or(scene.player);
        let outside = scene
            .lighting
            .grid
            .get(player[0], player[1], player[2])
            .outside;
        println!(
            "{}: scene {} player {:?} outside={} (staged={})",
            shot.name,
            shot.scene,
            player,
            outside,
            shot.stage_player.is_some()
        );
        for renderer in [RendererKind::Raster, RendererKind::Rt] {
            for mode in [BackgroundMode::Auto, BackgroundMode::ForceSky] {
                if mode == BackgroundMode::ForceSky && !shot.before_after {
                    continue;
                }
                let mut args = CaptureArgs::default();
                args.snapshot = "wire".into();
                args.wire = Some(scene.wire.clone());
                args.lighting = Some(scene.lighting.clone());
                args.sky = Some(SkyScene::fake_day(shot.hour, 4));
                args.renderer = renderer;
                args.size = (640, 360);
                args.camera_target = shot.target;
                args.yaw_deg = shot.yaw;
                args.pitch_deg = shot.pitch;
                args.distance = shot.distance;
                args.cutaway_z = shot.cutaway_z;
                args.textures = Some(textures.clone());
                args.background = BackgroundPolicy::auto(player, outside);
                args.background.mode = mode;
                if let Some(atlas) = &atlas {
                    args.billboards = scene.wire.billboard_scene(atlas.clone());
                }
                let suffix = match (renderer, mode) {
                    (RendererKind::Raster, BackgroundMode::Auto) => {
                        format!("raster-auto{auto_suffix}")
                    }
                    (RendererKind::Rt, BackgroundMode::Auto) => {
                        format!("rt-auto{auto_suffix}")
                    }
                    (RendererKind::Raster, _) => "raster-before-sky".into(),
                    (RendererKind::Rt, _) => "rt-before-sky".into(),
                };
                let path = out_dir.join(format!("{}-{}.png", shot.name, suffix));
                if path.exists() {
                    println!("  {} (exists, skipped)", path.display());
                    continue;
                }
                let t0 = std::time::Instant::now();
                let outcome = frame::render_frame(&device, &queue, &args).expect("render");
                let (img, _) = frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
                    .expect("readback");
                img.save(&path).expect("save");
                println!("  {} ({:.0} ms)", path.display(), t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
}
