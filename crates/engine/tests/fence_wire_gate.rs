//! Fence wire gate (plan brick-face-fence-gap P0b/P2/P3,
//! Joey's D3-A): a wire world's fences must seat as fine
//! lattice models — in BOTH renderers, with textures on
//! and `fine_props` at its default (fine props are always
//! on now; there is no flag in this test).
//!
//! Before the fix, the wire prepares never seated fence
//! models at all (`extend_prop_scene_with_terrain` ran
//! only on the fixture path): a wire fence rendered as
//! its coarse block — an OPAQUE cube dressed with the
//! composited sprite. The discriminator this gate keys
//! on is exactly that: the fine lattice is SEE-THROUGH,
//! so inside the fence's screen bounding box most
//! pixels are the lit ground behind it (mid-bright),
//! interleaved with bright lattice pixels in every
//! horizontal band from rail to ground. The coarse
//! block's box is dominated by the sprite's dark
//! backing — the black-banded wall of the pre-fix
//! captures.
//!
//! The composition property itself (no bare span on any
//! connected side, for every mask) is pinned separately
//! by the hermetic unit gate
//! `scene_prep::fence_composition_gate`.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, CaptureError, RendererKind};
use engine::materials::MaterialTable;
use engine::wire::WireScene;
use proto::{SnapshotT, TileDefsT};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn table_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}

/// Grass field with a 7-tile E-W chainfence run.
fn yard_scene() -> String {
    let mut grid = vec![vec!['.'; 24]; 12];
    for x in 4..=10 {
        grid[8][x] = '#';
    }
    let rows: Vec<String> = grid
        .iter()
        .map(|r| format!("  \"{}\"", r.iter().collect::<String>()))
        .collect();
    format!(
        "name = \"fence_wire_yard\"\nseed = 1\ntime = \"noon\"\nweather = \"clear\"\nview_origin = [0, 0, 0]\nview_radius = 60\nenvironment = true\nemit_outside = true\n\n[z0]\nlegend = {{ \"#\" = \"t_chainfence\", \".\" = \"t_grass\" }}\nmap = [\n{},\n]\n",
        rows.join(",\n")
    )
}

fn sim_side() -> (TileDefsT, SnapshotT) {
    let reg = DefRegistry::load(&defs_path()).expect("sim registry loads");
    let scene = Scene::parse(&yard_scene()).expect("yard scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("sim world builds");
    let snap = world.snapshot(&reg);
    (reg.tiledefs().clone(), snap)
}

fn is_grass(p: &image::Rgba<u8>) -> bool {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    g > r + 12 && g > b + 8
}

fn is_wire(p: &image::Rgba<u8>) -> bool {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    let mn = r.min(g).min(b);
    // Lattice pixels: the chainfence palette is bright
    // steel (158,164,166). The raster path shades it
    // neutral; the RT path's blue sky ambient tints it
    // periwinkle — both are bright and NOT grass-green,
    // which is the invariant this keys on. The yard's
    // grass, ground and (black) RT sky do not qualify.
    mn > 95 && !is_grass(p)
}

fn is_dark(p: &image::Rgba<u8>) -> bool {
    p[0].max(p[1]).max(p[2]) < 60
}

/// Render the yard and check the fence's screen box:
/// see-through holes (grass share) + wire in every
/// horizontal quintile band. Returns Err(reason) on a
/// failed property, Ok(None) when no adapter exists.
fn check_renderer(
    scene: &WireScene,
    renderer: RendererKind,
    textures: &std::path::Path,
) -> Result<Option<()>, String> {
    let out = std::env::temp_dir().join(format!(
        "fence_wire_gate_{}_{}.png",
        std::process::id(),
        match renderer {
            RendererKind::Raster => "raster",
            RendererKind::Rt => "rt",
        }
    ));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".to_string();
    args.wire = Some(scene.clone());
    args.renderer = renderer;
    args.textures = Some(textures.to_path_buf());
    args.size = (640, 360);
    args.cutaway_z = 0;
    args.camera_target = (7.5, 8.5);
    args.yaw_deg = 180.0;
    args.pitch_deg = 35.0;
    args.distance = 6.0;
    args.out = out.clone();
    // NOTE: args.fine_props stays at its default (false).
    // D3-A: textured captures seat fine props anyway.
    match run_capture(&args) {
        Ok(_) => {}
        Err(CaptureError::NoAdapter) => return Ok(None),
        Err(e) => return Err(format!("{renderer:?} capture failed: {e}")),
    }
    let img = image::open(&out).expect("capture png").to_rgba8();
    // Fence bounding box from wire pixels in the central
    // 70% of the frame (the run is centred; this keeps
    // any bright background at the frame edges out).
    let (w, h) = (img.width(), img.height());
    let (x0, x1) = (w * 15 / 100, w * 85 / 100);
    let (mut top, mut bot, mut wire_total) = (h, 0u32, 0u32);
    for y in 0..h {
        for x in x0..x1 {
            if is_wire(img.get_pixel(x, y)) {
                top = top.min(y);
                bot = bot.max(y);
                wire_total += 1;
            }
        }
    }
    if wire_total < 200 {
        return Err(format!(
            "{renderer:?}: only {wire_total} wire pixels in frame — fence lattice not rendered"
        ));
    }
    let box_h = bot - top + 1;
    let mut dark = 0u32;
    let mut inside = 0u32;
    let mut band_wire = [0u32; 5];
    for y in top..=bot {
        for x in x0..x1 {
            let p = img.get_pixel(x, y);
            inside += 1;
            if is_dark(p) {
                dark += 1;
            }
            if is_wire(p) {
                let band = ((y - top) * 5 / box_h).min(4) as usize;
                band_wire[band] += 1;
            }
        }
    }
    // See-through test: the fine lattice's holes show
    // the lit ground behind the fence, so the box is
    // mostly mid-bright. The coarse block's box is
    // dominated by the composited sprite's dark backing
    // (the black-banded wall of the pre-fix captures).
    let dark_share = dark as f32 / inside as f32;
    if dark_share > 0.35 {
        return Err(format!(
            "{renderer:?}: dark share inside the fence box is {dark_share:.2} — \
             the fence is not see-through (coarse block seating?)"
        ));
    }
    for (i, &n) in band_wire.iter().enumerate() {
        if n == 0 {
            return Err(format!(
                "{renderer:?}: no wire pixels in horizontal band {i}/5 of the fence box — \
                 a bare span (the reported gap) is present"
            ));
        }
    }
    Ok(Some(()))
}

#[test]
fn wire_fences_seat_as_fine_lattice_by_default() {
    let dir = table_dir();
    if !dir.join("materials.json").exists() {
        println!("NOT RUN: assets/ultica_run1 not present");
        return;
    }
    let table = MaterialTable::load(&dir).expect("run1 table loads");
    let (defs, snap) = sim_side();
    let scene = WireScene::from_wire(
        &defs,
        &snap,
        &engine::wire::palette_resolver(&defs),
        Some(&table),
    );
    let mut failures: Vec<String> = Vec::new();
    let mut ran = false;
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        match check_renderer(&scene, renderer, &dir) {
            Ok(Some(())) => ran = true,
            Ok(None) => eprintln!("SKIP {renderer:?}: no GPU adapter"),
            Err(e) => {
                ran = true;
                failures.push(e);
            }
        }
    }
    if !ran {
        eprintln!("SKIP wire fence gate: no GPU adapter");
        return;
    }
    assert!(
        failures.is_empty(),
        "wire fence seating failures:\n{}",
        failures.join("\n")
    );
}
