//! PROBE (2026-12-01, Joey's request): census the city scene's
//! tree tiles vs the models that actually seat, naming species
//! and skip reason at every stage of the wire seating pipeline.
//! Also censuses furniture props the same way, since "some of
//! the models were not rendering" was not tree-specific.
//!
//! Stages, per snapshot variant (spawn view + centre view):
//!   1. snapshot terrain/furniture cells per string id
//!   2. instrumented replica of tree_scene_for_wire /
//!      prop_scene_for_wire: every silent `continue` in those
//!      functions becomes a named skip reason here (the
//!      replica mirrors the seaters' looks_like fallback,
//!      added by the 2026-12-01 fix this probe verifies)
//!   3. cross-check: replica placement total must equal the
//!      real functions' placement total
//! Run: cargo run -p engine --example tree_census

use std::collections::BTreeMap;
use std::path::PathBuf;

use sim::{DefRegistry, Scene, World};

/// Mirror of the seaters' looks_like resolution (wire.rs
/// `resolve_modelled_sid`, added by the fix this probe
/// verifies): own entry carrying a model wins, else the
/// first chain entry carrying one; cycle-safe, depth-capped.
fn resolve_modelled(
    table: &engine::materials::MaterialTable,
    start: &str,
    looks: &std::collections::HashMap<String, String>,
) -> Option<String> {
    if table.get(start).is_some_and(|m| m.model.is_some()) {
        return Some(start.to_string());
    }
    let mut visited: std::collections::HashSet<&str> = std::collections::HashSet::new();
    visited.insert(start);
    let mut cur = start;
    for _ in 0..8 {
        let next = looks.get(cur)?;
        if !visited.insert(next.as_str()) {
            return None;
        }
        if table.get(next).is_some_and(|m| m.model.is_some()) {
            return Some(next.clone());
        }
        cur = next;
    }
    None
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn census(label: &str, text: &str) {
    let root = root();
    let textures = root.join("assets/ultica_run1");
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let scene = Scene::parse(text).expect("scene parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = engine::materials::MaterialTable::load_cached(&textures).expect("table loads");

    // (kind, def id) -> (string id, has TREE flag). NOTE: def ids
    // are PER-KIND in TileDefs (terrain 862 and an item 862 are
    // different defs) — keying by id alone overwrites terrain
    // entries with item entries. The real seaters build their
    // maps filtered to one kind; this replica must too.
    let defs_vec = defs.defs.as_ref().map(Vec::as_slice).unwrap_or(&[]);
    let mut info: BTreeMap<(u8, u32), (String, bool)> = BTreeMap::new();
    for d in defs_vec {
        if let Some(s) = &d.string_id {
            let tree = d
                .flags
                .as_ref()
                .is_some_and(|fs| fs.iter().any(|f| f == "TREE"));
            let kind_key = match d.kind {
                proto::TileKind::Terrain => 0u8,
                proto::TileKind::Furniture => 1u8,
                _ => 9u8,
            };
            info.insert((kind_key, d.id), (s.clone(), tree));
        }
    }

    // string id -> looks_like string id, ALL kinds (donors can
    // be terrain), for the replica's chain resolution.
    let mut looks: std::collections::HashMap<String, String> = Default::default();
    for d in defs_vec {
        if let (Some(s), Some(l)) = (&d.string_id, &d.looks_like) {
            if !l.is_empty() {
                looks.insert(s.clone(), l.clone());
            }
        }
    }
    // Resolved sids of seated cells (the real modelled maps are
    // keyed by resolved sid; stage 2 labels by these).
    let mut seated_tree_resolved: std::collections::BTreeSet<String> = Default::default();
    let mut seated_furn_resolved: std::collections::BTreeSet<String> = Default::default();

    let blocks = snap.blocks.as_ref().map(Vec::as_slice).unwrap_or(&[]);
    let mut tiles_seen: std::collections::BTreeSet<(i32, i32)> = Default::default();
    // per species: [snapshot cells, seated, no-flag, no-material, wrong-kind, no-model]
    let mut trees: BTreeMap<String, [usize; 6]> = BTreeMap::new();
    // per furniture id: [snapshot cells, seated, no-material, no-model]
    let mut furn: BTreeMap<String, [usize; 4]> = BTreeMap::new();
    let mut unknown_terrain = 0usize;
    let mut unknown_furn = 0usize;

    for block in blocks {
        let (ox, oy) = block
            .origin
            .as_ref()
            .map(|o| (o.x, o.y))
            .unwrap_or((0, 0));
        for (i, &t) in block
            .terrain
            .as_ref()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            tiles_seen.insert((ox + (i % 12) as i32, oy + (i / 12) as i32));
            if t == 0 {
                continue;
            }
            let Some((sid, is_tree)) = info.get(&(0, t)) else {
                unknown_terrain += 1;
                continue;
            };
            let is_tree = *is_tree;
            // Only census defs that are trees or tree-like by name;
            // the flag test below separates the two.
            if !is_tree && !sid.starts_with("t_tree") {
                continue;
            }
            let e = trees.entry(sid.clone()).or_default();
            e[0] += 1;
            if !is_tree {
                e[2] += 1; // no TREE flag -> tree_strings excludes it
                continue;
            }
            // Replica of the fixed seater: resolve through
            // looks_like when the own entry carries no model;
            // the Standing check applies to the resolved entry.
            match resolve_modelled(&table, sid, &looks) {
                None => {
                    if table.get(sid).is_none() {
                        e[3] += 1; // no material entry, chain dead
                    } else {
                        e[5] += 1; // entry exists but no model on the chain
                    }
                }
                Some(r) => {
                    let mat = table.get(&r).expect("resolved entry exists");
                    if mat.model_kind != engine::materials::ModelKind::Standing {
                        e[4] += 1; // resolved model_kind != Standing
                    } else {
                        e[1] += 1; // seated
                        seated_tree_resolved.insert(r);
                    }
                }
            }
        }
        for &f in block
            .furniture
            .as_ref()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
        {
            if f == 0 {
                continue;
            }
            let Some((sid, _)) = info.get(&(1, f)) else {
                unknown_furn += 1;
                continue;
            };
            let e = furn.entry(sid.clone()).or_default();
            e[0] += 1;
            // Replica of the fixed seater: own model, else the
            // looks_like chain's first modelled entry.
            match resolve_modelled(&table, sid, &looks) {
                Some(r) => {
                    e[1] += 1; // seated (own entry or via chain)
                    seated_furn_resolved.insert(r);
                }
                None => {
                    if table.get(sid).is_none() {
                        e[2] += 1; // no entry, chain dead
                    } else {
                        e[3] += 1; // entry exists but no model on the chain
                    }
                }
            }
        }
    }

    // Cross-check against the real seaters.
    let real_trees = engine::wire::tree_scene_for_wire(&defs, &snap, &table);
    let real_props = engine::wire::prop_scene_for_wire(&defs, &snap, &table);
    let real_tree_n = real_trees
        .as_ref()
        .map(|s| s.placements.len())
        .unwrap_or(0);
    let real_prop_n = real_props
        .as_ref()
        .map(|s| s.placements.len())
        .unwrap_or(0);
    let my_tree_n: usize = trees.values().map(|v| v[1]).sum();
    let my_prop_n: usize = furn.values().map(|v| v[1]).sum();

    println!("\n===== VARIANT: {label} =====");
    println!(
        "snapshot blocks: {} | distinct (x,y) tiles in snapshot: {} | unknown terrain ids: {} | unknown furniture ids: {}",
        blocks.len(),
        tiles_seen.len(),
        unknown_terrain,
        unknown_furn
    );
    println!("\n-- TREES (snapshot cells / seated / skipped by reason) --");
    println!(
        "{:<18} {:>6} {:>6} {:>8} {:>9} {:>10} {:>8}",
        "species", "cells", "seated", "no-flag", "no-mat", "wrong-kind", "no-model"
    );
    let mut tot = [0usize; 6];
    for (sid, v) in &trees {
        for (i, t) in tot.iter_mut().enumerate() {
            *t += v[i];
        }
        println!(
            "{:<18} {:>6} {:>6} {:>8} {:>9} {:>10} {:>8}",
            sid, v[0], v[1], v[2], v[3], v[4], v[5]
        );
    }
    println!(
        "{:<18} {:>6} {:>6} {:>8} {:>9} {:>10} {:>8}",
        "TOTAL", tot[0], tot[1], tot[2], tot[3], tot[4], tot[5]
    );
    println!(
        "cross-check tree placements: replica={my_tree_n} real tree_scene_for_wire={real_tree_n} {}",
        if my_tree_n == real_tree_n { "MATCH" } else { "MISMATCH!" }
    );
    // Model voxel counts for seated species (a 0-voxel model would seat but render nothing)
    if let Some(s) = &real_trees {
        println!("seated tree models (scene-local, sorted species order):");
        for (id, m) in &s.models {
            let filled = m
                .voxels
                .iter()
                .filter(|v| **v != engine::materials::PropModelData::EMPTY)
                .count();
            println!(
                "  model id {id}: size {:?}, palette {} colours, filled voxels {filled}/{}",
                m.size,
                m.palette.len(),
                m.voxels.len()
            );
        }
    }

    println!("\n-- FURNITURE (snapshot cells / seated / skipped) --");
    let (mut ft, mut fs, mut fm, mut fmo) = (0usize, 0usize, 0usize, 0usize);
    let mut skipped_furn: Vec<(&String, &[usize; 4])> = Vec::new();
    for (sid, v) in &furn {
        ft += v[0];
        fs += v[1];
        fm += v[2];
        fmo += v[3];
        if v[1] < v[0] {
            skipped_furn.push((sid, v));
        }
    }
    println!("furniture cells total={ft} seated={fs} no-material={fm} no-model={fmo}");
    println!(
        "cross-check prop placements: replica={my_prop_n} real prop_scene_for_wire={real_prop_n} {}",
        if my_prop_n == real_prop_n { "MATCH" } else { "MISMATCH!" }
    );
    if skipped_furn.is_empty() {
        println!("every furniture id present seated at least where modelled; unseated ids: none");
    } else {
        println!("furniture ids with ANY unseated cell:");
        for (sid, v) in skipped_furn {
            println!(
                "  {:<28} cells={} seated={} no-material={} no-model={}",
                sid, v[0], v[1], v[2], v[3]
            );
        }
    }
    // All furniture ids present, for the full census record
    let all: Vec<String> = furn
        .iter()
        .map(|(s, v)| format!("{s}={}/{}", v[1], v[0]))
        .collect();
    println!("all furniture (seated/cells): {}", all.join(", "));

    // ---- STAGE 2: the stamp stage, lit path (what city_capture runs) ----
    // Both wire render paths apply the visibility mask to the
    // filtered map first, then stamp. The tree stamper
    // (stamp_slab_top_standing) silently skips a placement
    // whose tile's level-base block is air at stamp time; the
    // furniture lit path applies the same test as its `kept`
    // filter. So: per placement, base-block air or not, before
    // and after the mask — that is the exact stamp-stage census.
    {
        use mesher::VoxelSampler as _;
        let wire = engine::wire::WireScene::from_wire(
            &defs,
            &snap,
            &engine::wire::palette_resolver(&defs),
            Some(&*table),
        );
        let lit = engine::frame::LightingScene::from_snapshot(&snap, wire.min_game_z);
        let levels = engine::rt::capture_visible_levels(0);
        let mut filtered = wire.filtered_wire_map(&levels);
        let scale = mesher::scale::WorldScale::default();
        // species by scene-local model id: the modelled maps
        // are keyed by RESOLVED sid, sorted — the replica's
        // seated-resolved sets are exactly those key sets.
        let tree_species: Vec<String> = seated_tree_resolved.iter().cloned().collect();
        let furn_species: Vec<String> = seated_furn_resolved.iter().cloned().collect();
        let base_air = |map: &mesher::chunk::ChunkMap,
                        p: &engine::snapshot_world::FurniturePlacement|
         -> bool {
            let base = scale.level_base_block(p.level) as i32;
            map.block_at(p.x, p.y, base).is_air()
        };
        let (mut t_pre, mut f_pre) = (0usize, 0usize);
        if let Some(t) = &wire.trees {
            t_pre = t.placements.iter().filter(|p| base_air(&filtered, p)).count();
        }
        if let Some(pr) = &wire.props {
            f_pre = pr.placements.iter().filter(|p| base_air(&filtered, p)).count();
            let mut per: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for p in pr.placements.iter().filter(|p| base_air(&filtered, p)) {
                let sid = furn_species
                    .get((p.furn_id - 1) as usize)
                    .cloned()
                    .unwrap_or_else(|| format!("model#{}", p.furn_id));
                per.entry(sid)
                    .or_default()
                    .push(format!("({},{},lvl{})", p.x, p.y, p.level));
            }
            for (sid, at) in &per {
                println!("pre-mask base-air furniture {sid}: {} [{}]", at.len(), at.join(", "));
            }
        }
        engine::scene_prep::apply_visibility_mask(&mut filtered, &lit);
        println!("\n-- STAGE 2 (lit stamp stage, cutaway levels {levels:?}) --");
        println!(
            "placements whose level-base block is ALREADY air before the visibility mask: trees {t_pre}, furniture {f_pre}"
        );
        if let Some(t) = &wire.trees {
            // per species: [placements, base-air after mask, visibility Visible, Memorized, Hidden]
            let mut per: BTreeMap<String, [usize; 5]> = BTreeMap::new();
            for p in &t.placements {
                let sid = tree_species
                    .get((p.furn_id - 1) as usize)
                    .cloned()
                    .unwrap_or_else(|| format!("model#{}", p.furn_id));
                let e = per.entry(sid).or_default();
                e[0] += 1;
                if base_air(&filtered, p) {
                    e[1] += 1;
                }
                use lighting::LightSampler as _;
                let gz = p.level as i32 + wire.min_game_z;
                match lit.grid.visibility_at(p.x, p.y, gz) {
                    lighting::Visibility::Visible => e[2] += 1,
                    lighting::Visibility::Memorized => e[3] += 1,
                    lighting::Visibility::Hidden => e[4] += 1,
                }
            }
            println!(
                "{:<18} {:>10} {:>12} {:>8} {:>10} {:>7}",
                "tree species", "placements", "stamp-skip", "Visible", "Memorized", "Hidden"
            );
            for (sid, v) in &per {
                println!(
                    "{:<18} {:>10} {:>12} {:>8} {:>10} {:>7}",
                    sid, v[0], v[1], v[2], v[3], v[4]
                );
            }
            // coordinates of every stamp-skipped tree, for the report
            let skipped: Vec<String> = t
                .placements
                .iter()
                .filter(|p| base_air(&filtered, p))
                .map(|p| {
                    let sid = tree_species
                        .get((p.furn_id - 1) as usize)
                        .cloned()
                        .unwrap_or_default();
                    format!("{sid}@({},{})", p.x, p.y)
                })
                .collect();
            println!("stamp-skipped trees: [{}]", skipped.join(", "));
        }
        if let Some(pr) = &wire.props {
            let mut per: BTreeMap<String, usize> = BTreeMap::new();
            let mut skip = 0usize;
            for p in &pr.placements {
                if base_air(&filtered, p) {
                    skip += 1;
                    let sid = furn_species
                        .get((p.furn_id - 1) as usize)
                        .cloned()
                        .unwrap_or_else(|| format!("model#{}", p.furn_id));
                    *per.entry(sid).or_default() += 1;
                }
            }
            println!(
                "furniture placements dropped by the lit kept-filter (base air after mask): {skip} of {}",
                pr.placements.len()
            );
            for (sid, n) in &per {
                println!("  {sid}: {n}");
            }
        }
    }
}

mod proto_kind {
    #[derive(Clone, Copy, PartialEq)]
    pub enum K {
        Terrain,
        Furniture,
        Other,
    }
    impl From<proto::TileKind> for K {
        fn from(k: proto::TileKind) -> Self {
            match k {
                proto::TileKind::Terrain => K::Terrain,
                proto::TileKind::Furniture => K::Furniture,
                _ => K::Other,
            }
        }
    }
}

fn main() {
    let root = root();
    let text = std::fs::read_to_string(root.join("crates/sim/scenes/city.toml"))
        .expect("city scene read");
    census("spawn view (player [2,141,0], radius 60) — the vista/grazing captures", &text);
    let centre = text.replace("[2, 141, 0]", "[72, 72, 0]");
    census("centre view (player [72,72,0], radius 60) — the oblique captures", &centre);
}
