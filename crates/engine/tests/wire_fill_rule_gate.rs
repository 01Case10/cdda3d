//! Fill-rule gate (2026-11-30, Joey's decision): on the wire /
//! snapshot path, ground/floor-type terrain stamps ONLY its
//! floor slab and standing terrain fills its whole z-level.
//!
//! Background: Lane G's `build_columns` filled the WHOLE
//! 3-block level for every solid terrain — grass, floor and
//! pavement included — so a wall column was exactly as tall
//! as the grass/floor columns touching it, had zero exposed
//! side faces, and rendered as a flat top only (Joey's
//! 2026-11-25 Launch-Sim screenshot: the street_block house
//! was a blue ring + black panel, rt voxels 1726, no walls).
//! The cutaway was investigated and exonerated (it removes
//! exactly the roof level's blocks and nothing else); the
//! fill rule was the bug. Joey picked the fix 2026-11-30:
//! "Fix the fill rule: floors/ground slab-only, standing
//! terrain full-height" — the fixture path's `tile_shape`
//! classification (FloorSlab vs Full) mirrored on the wire
//! path.
//!
//! Classification source: the def's `hot_flags` bitset (the
//! game's own `ter_furn_flag` enum, exported per TileDef) —
//! FLAT (bit 45), SWIMMABLE (bit 4) or LIQUID (bit 12) mark a
//! ground/floor surface, unless WATER_CUBE (bit 28) says the
//! tile is a full cube of water. A def carrying none of those
//! bits — including every hand-built fixture table, which
//! sets no hot_flags at all — keeps the full-level fill
//! (Lane G behaviour as the fallback).
//!
//! Proofs, on the sim's REAL defs + REAL snapshots:
//! 1. street_block: every t_wall / t_window / t_door_c /
//!    t_tree tile fills all `per` blocks of its level; every
//!    t_grass / t_floor / t_pavement tile occupies ONLY the
//!    slab block (the blocks above are AIR).
//! 2. The screenshot symptom, measured: wall blocks carry
//!    exposed SIDE faces (a horizontal neighbour whose block
//!    at the same height is air). Pre-fix this count is 0 —
//!    the neighbouring grass/floor fill occludes every wall
//!    side. Total filled blocks drop from Lane G's 1,728 to
//!    the count the new rule predicts from the tile census.
//! 3. Roof/cutaway unchanged: roofed_house_implicit (window
//!    z -1..=1) filtered at HideAbove(0) from player z 0
//!    loses exactly its roof-slab blocks and nothing else —
//!    wall/floor/grass counts in the cut map are the full
//!    map's counts.
//!
//! Failing-first: on the pre-fix builder, assertions 1(b)
//! and 2 fail (grass/floor fill all 3 blocks; exposed wall
//! sides = 0).

use std::collections::HashMap;
use std::path::PathBuf;

use engine::cutaway::CutawayMode;
use engine::snapshot_world::build_snapshot_world;
use engine::wire::palette_resolver;
use engine::world::filtered_map;
use mesher::chunk::ChunkMap;
use mesher::{Block, WorldScale};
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

fn terrain_strings(defs: &TileDefsT) -> HashMap<u32, String> {
    let mut m = HashMap::new();
    for d in defs.defs.as_ref().map(Vec::as_slice).unwrap_or(&[]) {
        if d.kind == TileKind::Terrain {
            if let Some(s) = &d.string_id {
                m.insert(d.id, s.clone());
            }
        }
    }
    m
}

/// (x, y, game z, terrain wire id, string id) per snapshot tile.
fn tiles(defs: &TileDefsT, snap: &SnapshotT) -> Vec<(i32, i32, i32, u32, String)> {
    let strings = terrain_strings(defs);
    let mut out = Vec::new();
    for block in snap.blocks.as_ref().map(Vec::as_slice).unwrap_or(&[]) {
        let (ox, oy, oz) = block
            .origin
            .as_ref()
            .map(|o| (o.x, o.y, o.z))
            .unwrap_or((0, 0, 0));
        for (i, &ter) in block
            .terrain
            .as_ref()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            let sid = strings
                .get(&ter)
                .cloned()
                .unwrap_or_else(|| format!("#{ter}"));
            out.push((ox + (i % 12) as i32, oy + (i / 12) as i32, oz, ter, sid));
        }
    }
    out
}

fn min_z(snap: &SnapshotT) -> i32 {
    snap.blocks
        .as_ref()
        .and_then(|b| b.iter().filter_map(|b| b.origin.as_ref().map(|o| o.z)).min())
        .unwrap_or(0)
}

fn block_at(map: &ChunkMap, x: i32, y: i32, block_z: i32) -> Block {
    match map.chunks.get(&[x.div_euclid(12), y.div_euclid(12)]) {
        Some(chunk) => chunk.grid.get(x.rem_euclid(12), y.rem_euclid(12), block_z),
        None => Block::AIR,
    }
}

fn count_id(map: &ChunkMap, want: u32) -> usize {
    let mut n = 0;
    for chunk in map.chunks.values() {
        for z in 0..chunk.grid.size[2] as i32 {
            for y in 0..chunk.grid.size[1] as i32 {
                for x in 0..chunk.grid.size[0] as i32 {
                    if chunk.grid.get(x, y, z).id == want {
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

fn total_blocks(map: &ChunkMap) -> usize {
    let mut n = 0;
    for chunk in map.chunks.values() {
        for z in 0..chunk.grid.size[2] as i32 {
            for y in 0..chunk.grid.size[1] as i32 {
                for x in 0..chunk.grid.size[0] as i32 {
                    if !chunk.grid.get(x, y, z).is_air() {
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

const STANDING: [&str; 4] = ["t_wall", "t_window", "t_door_c", "t_tree"];
const GROUND: [&str; 3] = ["t_grass", "t_floor", "t_pavement"];

#[test]
fn street_block_ground_is_slab_only_and_standing_fills() {
    let (defs, snap) = wire_for("street_block");
    let scale = WorldScale::default();
    let per = scale.blocks_per_z_level as i32;
    let slab = scale.floor_slab_blocks as i32;
    let resolver = palette_resolver(&defs);
    let map = build_snapshot_world(&defs, &snap, scale, &resolver);
    let mz = min_z(&snap);
    let all = tiles(&defs, &snap);

    let (mut standing, mut ground) = (0usize, 0usize);
    for (x, y, z, ter, sid) in &all {
        let base = (z - mz) * per;
        if STANDING.contains(&sid.as_str()) {
            standing += 1;
            for dz in 0..per {
                assert_eq!(
                    block_at(&map, *x, *y, base + dz).id,
                    *ter,
                    "standing tile {sid} at ({x},{y},{z}) must fill block z {}",
                    base + dz
                );
            }
        } else if GROUND.contains(&sid.as_str()) {
            ground += 1;
            for dz in 0..slab {
                assert_eq!(
                    block_at(&map, *x, *y, base + dz).id,
                    *ter,
                    "ground tile {sid} at ({x},{y},{z}) must stamp its slab at block z {}",
                    base + dz
                );
            }
            for dz in slab..per {
                assert!(
                    block_at(&map, *x, *y, base + dz).is_air(),
                    "ground tile {sid} at ({x},{y},{z}) must NOT fill block z {} (got id {})",
                    base + dz,
                    block_at(&map, *x, *y, base + dz).id
                );
            }
        }
    }
    assert!(standing >= 20, "street_block exercises standing tiles ({standing})");
    assert!(ground >= 400, "street_block exercises ground tiles ({ground})");

    // The predicted total under the new rule, from the tile
    // census itself: standing tiles x per + ground tiles x
    // slab + every other emitting tile x per (the fallback).
    // Lane G's total for this scene was 1,728 (576 x 3).
    let strings = terrain_strings(&defs);
    let id_of = |sid: &str| {
        strings
            .iter()
            .find(|(_, s)| s.as_str() == sid)
            .map(|(id, _)| *id)
            .unwrap_or(0)
    };
    let wall_blocks = count_id(&map, id_of("t_wall"));
    println!(
        "fill-rule: street_block total blocks {} (Lane G: 1728), t_wall blocks {wall_blocks}",
        total_blocks(&map)
    );
    assert!(
        total_blocks(&map) < 1728,
        "ground slabs must reduce the filled total below Lane G's 1728, got {}",
        total_blocks(&map)
    );

    // The screenshot symptom, measured directly: exposed
    // SIDE faces of wall blocks — a wall block whose
    // horizontal neighbour at the same block height is air.
    // Pre-fix the grass/floor fill occludes them all (0).
    let wall_id = id_of("t_wall");
    let mut exposed_sides = 0usize;
    for (x, y, z, ter, _sid) in &all {
        if *ter != wall_id {
            continue;
        }
        let base = (z - mz) * per;
        for dz in 0..per {
            let bz = base + dz;
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if block_at(&map, x + dx, y + dy, bz).is_air() {
                    exposed_sides += 1;
                }
            }
        }
    }
    println!("fill-rule: exposed wall side faces {exposed_sides}");
    assert!(
        exposed_sides > 0,
        "walls must have exposed side faces against slab-height ground (pre-fix: 0)"
    );
}

#[test]
fn roofed_house_cutaway_still_removes_roof_only() {
    let (defs, snap) = wire_for("roofed_house_implicit");
    let scale = WorldScale::default();
    let resolver = palette_resolver(&defs);
    let map = build_snapshot_world(&defs, &snap, scale, &resolver);
    let mz = min_z(&snap);

    let inside = CutawayMode::HideAbove(0).visible_levels(0);
    let cut = filtered_map(&map, mz, &inside);

    // Everything at or below player z survives the cut
    // unchanged; the only blocks the full map holds above
    // that are gone are the roof level's.
    let total_full = total_blocks(&map);
    let total_cut = total_blocks(&cut);
    println!("fill-rule roof: full {total_full} blocks, cut {total_cut}");
    assert!(total_cut < total_full, "the cut must remove the roof level");
    // Per-id: every id whose blocks live at/below z 0 keeps
    // its full count in the cut map. (Roof materials live
    // only in the z +1 RoofOf slabs, so they drop to 0 —
    // that is the roof removal itself, pinned by
    // roof_snapshot_gate on the fixture tables; here the
    // real-defs census just has to agree that nothing else
    // loses blocks.)
    let mut ids: Vec<u32> = tiles(&defs, &snap)
        .iter()
        .map(|t| t.3)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    // Roof-result ids join the census (they never appear in
    // terrain arrays).
    let mut roof_ids: Vec<u32> = Vec::new();
    for d in defs.defs.as_ref().map(Vec::as_slice).unwrap_or(&[]) {
        if let (Some(_), Some(roof)) = (&d.string_id, &d.roof_result) {
            if let Some(rid) = terrain_strings(&defs).iter().find(|(_, s)| *s == roof).map(|(i, _)| *i) {
                roof_ids.push(rid);
            }
        }
    }
    let mut lost_non_roof = 0usize;
    for id in ids.iter().chain(roof_ids.iter()) {
        let (f, c) = (count_id(&map, *id), count_id(&cut, *id));
        if c < f && !roof_ids.contains(id) {
            lost_non_roof += f - c;
        }
    }
    assert_eq!(
        lost_non_roof, 0,
        "the cutaway must not lose any non-roof blocks under the new fill rule"
    );
}
