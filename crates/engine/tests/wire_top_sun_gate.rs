//! Wire top-sun gate (2026-11-30, Joey's call: "top faces open
//! to the sky get direct sun regardless of the tile's outside
//! verdict").
//!
//! The bug: in the RT renderer, street_block's wall tops
//! rendered flat zenith blue (sRGB ~(106, 160, 235)) at noon.
//! The sim's `outside` verdict (the game's build_outside_cache
//! port) stamps wall tiles NOT outside — the interior floor
//! tiles within Chebyshev-1 carry INDOORS — so the engine
//! cleared their per-voxel sky exposure, the RT shade zeroed
//! the direct sun term on every wall face, and the top faces
//! were lit only by the hemisphere term, which for an
//! up-facing face is the pure noon zenith colour. The wall
//! top texture itself is beige; beige x blue-only light was
//! the blue band (it is in Joey's 2026-11-25 screenshot and
//! every pre-fix RT capture).
//!
//! The fix: a per-voxel `top_open` fact — the cell is the
//! highest occupied cell of its (x, y) column in the
//! UNFILTERED world (engine::rt::stamp_top_open, judged
//! pre-cutaway so a roof the cutaway hides does not make the
//! floor below "open") — carried as FLAG_TOP_OPEN; the RT
//! shade gives an up-facing face of such a cell the full sky
//! factor for the direct sun/moon term only. Hemisphere, the
//! Option B interior floor, AO and the lit-band cap keep the
//! tile verdict, and the sun shadow ray still gates real
//! occlusion when something is actually above the face.
//!
//! Measured at this gate's capture setup (640x360, noon,
//! textured): zenith-family pixels (|R-106|<=14, |G-160|<=14,
//! |B-235|<=14) — pre-fix 1557, post-fix 0. (The parent's
//! 1280x720 captures measured 6245 -> 0.) The remaining light
//! blue in the scene is the window glass (fresnel toward sky
//! colour), a different family, present before and after.
//!
//! Update 2026-12-24 (Joey's clarification): the walls even
//! without stories above them have a roof (implicit roof_result
//! over the whole footprint); cutaway removes it visually only,
//! so an enclosed room gets no sun on rim or interior and faces
//! follow the game's tile light values. The lit contract now
//! clears top_open for every sheltered (outside=false) cell and
//! stamps sheltered shell cells so the shade clamps their up
//! face to the enclosed LOW band (rim_enclosed_top_gate pins
//! the raster multiplier; the zenith test below still pins
//! not-blue). The stamp_top_open column judgment itself is
//! unchanged — it still governs fake scenes with no outside
//! data, and genuinely open tops (outside=true) already take
//! full sky factor without the override. The world test below
//! therefore still asserts the stamp layer's column judgment;
//! end behaviour is the lit contract's clearing on top of it.
//!
//! Failing-first: the GPU test uses only pre-existing APIs
//! and was run against the pre-fix tree (src changes stashed)
//! — it failed with the pre-fix count above. The world-level
//! test references the new `top_open` field, so on pre-fix
//! code it fails to compile, which is its failing-first form.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, RendererKind};
use engine::frame::LightingScene;
use engine::rt::{capture_visible_levels, world_from_wire, SkyExposure};
use engine::wire::{palette_resolver, WireScene};
use proto::{SnapshotT, TileDefsT, TileKind};
use sim::{DefRegistry, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../crates/sim/scenes/{name}.toml"))
}

fn wire_for(scene_name: &str) -> (TileDefsT, SnapshotT) {
    let reg = DefRegistry::load(&defs_path()).expect("sim registry loads");
    let scene = Scene::load_file(&scene_path(scene_name)).expect("scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("sim world builds");
    let snap = world.snapshot(&reg);
    (reg.tiledefs().clone(), snap)
}

fn terrain_id(defs: &TileDefsT, sid: &str) -> u32 {
    defs.defs
        .as_ref()
        .expect("defs present")
        .iter()
        .find(|d| d.kind == TileKind::Terrain && d.string_id.as_deref() == Some(sid))
        .unwrap_or_else(|| panic!("terrain def {sid} present"))
        .id
}

fn min_z(snap: &SnapshotT) -> i32 {
    snap.blocks
        .as_ref()
        .and_then(|b| b.iter().filter_map(|b| b.origin.as_ref().map(|o| o.z)).min())
        .unwrap_or(0)
}

/// The coarse wire world with the capture path's two stamps:
/// top_open (inside world_from_wire) and sky exposure (the
/// public half of apply_lit_contract).
fn stamped_world(
    defs: &TileDefsT,
    snap: &SnapshotT,
    levels: &[i32],
) -> treebuild::world::VoxelWorld {
    let scene = WireScene::from_wire(defs, snap, &palette_resolver(defs), None);
    let mut world = world_from_wire(levels, &scene, None);
    let lit = LightingScene::from_snapshot(snap, min_z(snap));
    SkyExposure::from_grid(&lit.grid, lit.min_game_z).apply(&mut world);
    world
}

#[test]
fn wall_cells_are_sheltered_but_top_open() {
    let (defs, snap) = wire_for("street_block");
    let world = stamped_world(&defs, &snap, &capture_visible_levels(0));
    let wall = terrain_id(&defs, "t_wall");
    let grass = terrain_id(&defs, "t_grass");
    let (mut walls, mut grasses) = (0usize, 0usize);
    // The flag is per-cell: only the TOP block of each wall
    // column carries it (its up face is the one the sky sees).
    let mut wall_top: std::collections::HashMap<(i32, i32), i32> =
        std::collections::HashMap::new();
    for (pos, cell) in world.iter() {
        if cell.material_id == wall {
            let e = wall_top.entry((pos[0], pos[1])).or_insert(pos[2]);
            if pos[2] > *e {
                *e = pos[2];
            }
        }
    }
    for (pos, cell) in world.iter() {
        if cell.material_id == wall {
            walls += 1;
            assert!(
                !cell.sky_exposed,
                "precondition: wall tiles are stamped not-outside by the game's cache rule"
            );
            if pos[2] == wall_top[&(pos[0], pos[1])] {
                assert!(
                    cell.top_open,
                    "the top cell of a wall column must be top_open (the fix's input)"
                );
            } else {
                assert!(
                    !cell.top_open,
                    "a wall cell with wall above it is not its column's top"
                );
            }
        }
        if cell.material_id == grass {
            grasses += 1;
            assert!(cell.sky_exposed, "grass tiles are outside");
            assert!(cell.top_open, "a grass slab is its column's top");
        }
    }
    assert_eq!(walls, 72, "24 wall tiles x 3 blocks (standing fill)");
    assert_eq!(wall_top.len(), 24, "24 wall columns");
    assert!(grasses > 400, "street_block grass census (got {grasses})");
}

#[test]
fn roofed_house_floor_is_not_top_open() {
    let (defs, snap) = wire_for("roofed_house_implicit");
    // The scene's roof is implicit (the z 0 defs' roof_result
    // values, materialized into the wire map one level up).
    // Build the world WITH the cutaway applied (roof level
    // filtered out, exactly as the capture path renders it):
    // the stamp is judged on the unfiltered map, so the
    // floors below the hidden roof must still NOT read as
    // open to the sky. This is the pre-cutaway judgment the
    // design exists for.
    let world = stamped_world(&defs, &snap, &capture_visible_levels(0));
    let floor = terrain_id(&defs, "t_floor");
    let grass = terrain_id(&defs, "t_grass");
    let (mut floors, mut grasses) = (0usize, 0usize);
    for (_, cell) in world.iter() {
        if cell.material_id == floor {
            floors += 1;
            assert!(
                !cell.top_open,
                "a floor cell with roof above it in the unfiltered world is not top_open, \
                 even when the cutaway has filtered the roof out of this world"
            );
        }
        if cell.material_id == grass {
            grasses += 1;
            assert!(cell.top_open, "grass outside the house is its column's top");
        }
    }
    assert!(floors > 0, "roofed house has floor cells (got {floors})");
    assert!(grasses > 0, "roofed house has grass cells (got {grasses})");
}

#[test]
fn street_block_wall_tops_are_not_zenith_blue() {
    let (defs, snap) = wire_for("street_block");
    let scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), None);
    let out = std::env::temp_dir().join(format!(
        "cdda-wire-top-sun-gate-{}.png",
        std::process::id()
    ));
    let mut args = CaptureArgs::default();
    args.snapshot = "wire".to_string();
    args.wire = Some(scene);
    args.renderer = RendererKind::Rt;
    args.textures =
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1"));
    args.sky = Some(engine::frame::SkyScene::named("noon-clear").expect("noon-clear"));
    args.lighting = Some(LightingScene::from_snapshot(&snap, 0));
    args.camera_target = (12.0, 12.0);
    args.cutaway_z = 0;
    args.distance = 34.0;
    args.size = (640, 360);
    args.out = out.clone();
    let outcome = run_capture(&args).expect("rt capture renders");
    assert!(
        outcome.distinct_colors > 10,
        "the wire capture must not be a flat slab ({} distinct colours)",
        outcome.distinct_colors
    );
    let img = image::open(&out).expect("capture png").to_rgba8();
    let mut zenith = 0usize;
    for p in img.pixels() {
        let (r, g, b) = (p.0[0] as i32, p.0[1] as i32, p.0[2] as i32);
        if (r - 106).abs() <= 14 && (g - 160).abs() <= 14 && (b - 235).abs() <= 14 {
            zenith += 1;
        }
    }
    assert!(
        zenith < 40,
        "wall tops must not render in the zenith-only family (106,160,235): \
         got {zenith} px (pre-fix measured 1557 at this setup)"
    );
}
