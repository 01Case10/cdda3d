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
//!      functions becomes a named skip reason here
//!   3. cross-check: replica placement total must equal the
//!      real functions' placement total
//! Run: cargo run -p engine --example tree_census

use std::collections::BTreeMap;
use std::path::PathBuf;

use sim::{DefRegistry, Scene, World};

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

    // def id -> (string id, kind, has TREE flag)
    let defs_vec = defs.defs.as_ref().map(Vec::as_slice).unwrap_or(&[]);
    let mut info: BTreeMap<u32, (String, proto_kind::K, bool)> = BTreeMap::new();
    for d in defs_vec {
        if let Some(s) = &d.string_id {
            let tree = d
                .flags
                .as_ref()
                .is_some_and(|fs| fs.iter().any(|f| f == "TREE"));
            info.insert(d.id, (s.clone(), proto_kind::K::from(d.kind), tree));
        }
    }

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
            let Some((sid, _kind, is_tree)) = info.get(&t) else {
                unknown_terrain += 1;
                continue;
            };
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
            match table.get(sid) {
                None => e[3] += 1, // no material entry in the table
                Some(mat) => {
                    if mat.model_kind != engine::materials::ModelKind::Standing {
                        e[4] += 1; // model_kind != Standing
                    } else if mat.model.is_none() {
                        e[5] += 1; // Standing kind but no model data
                    } else {
                        e[1] += 1; // seated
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
            let Some((sid, _, _)) = info.get(&f) else {
                unknown_furn += 1;
                continue;
            };
            let e = furn.entry(sid.clone()).or_default();
            e[0] += 1;
            match table.get(sid) {
                None => e[2] += 1,
                Some(mat) => {
                    if mat.model.is_none() {
                        e[3] += 1;
                    } else {
                        e[1] += 1;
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
