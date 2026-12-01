//! ASCII-fallback generated-assets gate (generation plan
//! 2026-12-01, decisions D1=A / D2=A / D3=A).
//!
//! The defect class: 282 Terrain/Furniture defs have no tileset
//! art and no `looks_like` chain to a modelled def, so the game
//! itself would draw them as ASCII glyphs — and the wire seaters
//! seated NOTHING for them (no model, no coarse fallback). The
//! programme generates real models/textures for every one of
//! them, baked OFFLINE into a generated asset set
//! (`assets/ultica_run1_generated`, produced by
//! `tools/fallback-assets/generate.py` from the entity table in
//! `tools/fallback-assets/entities.md`) whose entries are marked
//! `"generated": true` in materials.json. The seaters then
//! resolve these defs as OWN entries — no engine change.
//!
//! This gate is the programme's FINAL spec, written before the
//! generator existed (failing-first record in
//! ~/workspace/your_files/fallback-assets-gate-before-2026-12-01.txt):
//!   * `city_fallback_furniture_seats_generated` — the city
//!     seats 382/382 furniture cells, unseated == ∅, and the two
//!     batch-1 chairs seat the GENERATED models. Pre-programme
//!     numbers: 379 placements, chairs unseated.
//!   * `every_terrain_furniture_def_resolves` — defs-wide: the
//!     fallback set computed against the BASE run equals the
//!     pinned 282-id list exactly; against the ACTIVE set every
//!     Terrain/Furniture def resolves (own model, chain model,
//!     or marked generated entry) and the generated-resolved set
//!     equals the pinned list. This test stays RED by design
//!     until the last QA batch lands; its failure messages carry
//!     the live counts (unresolved N, generated M of 282).
//!
//! The ACTIVE set is the generated dir when it exists, else the
//! base run — so the pre-programme run exercises the identical
//! assertions against base assets and fails on counts, not on
//! missing files.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use engine::materials::{MaterialTable, PropModelData};
use engine::wire::prop_scene_for_wire;
use proto::TileKind;
use sim::{DefRegistry, Scene, World};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn base_dir() -> PathBuf {
    root().join("assets/ultica_run1")
}

fn gen_dir() -> PathBuf {
    root().join("assets/ultica_run1_generated")
}

/// The asset set the programme targets: the generated set once
/// the generator has produced it, the base run before that.
fn active_dir() -> PathBuf {
    let g = gen_dir();
    if g.join("materials.json").exists() {
        g
    } else {
        base_dir()
    }
}

fn have_base() -> bool {
    base_dir().join("materials.json").exists()
}

/// Ids whose materials.json entry carries the generated marker,
/// parsed once per test process from the ACTIVE set's raw JSON
/// (the engine loader ignores the marker field by design; the
/// marker is programme bookkeeping for gates and tooling).
fn generated_ids() -> &'static BTreeSet<String> {
    static IDS: OnceLock<BTreeSet<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        let mut out = BTreeSet::new();
        let path = active_dir().join("materials.json");
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(mats) = v["materials"].as_array() {
                    for m in mats {
                        if m["generated"].as_bool() == Some(true) {
                            if let Some(id) = m["id"].as_str() {
                                out.insert(id.to_string());
                            }
                        }
                    }
                }
            }
        }
        out
    })
}

/// The pinned census list (282 ids) — the programme's contract,
/// committed beside the generator that fulfils it.
fn pinned_fallback_ids() -> BTreeSet<String> {
    let path = root().join("tools/fallback-assets/fallback_ids.txt");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("pinned fallback id list readable: {e}"));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// Chain resolution with census semantics (the semantics that
/// produced the 282): a def resolves when any entry on its
/// looks_like chain (itself first) has a material WITH a model
/// in `table`. The chain map spans all kinds (targets can be
/// terrain), first def record per string id wins.
fn resolves(
    table: &MaterialTable,
    chain: &HashMap<String, Option<String>>,
    sid: &str,
) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut cur: Option<&str> = Some(sid);
    while let Some(s) = cur {
        if !seen.insert(s) {
            return false; // cycle with no model on it
        }
        if let Some(mat) = table.get(s) {
            if mat.model.is_some() {
                return true;
            }
        }
        cur = chain.get(s).and_then(|ll| ll.as_deref());
    }
    false
}

fn registry() -> DefRegistry {
    DefRegistry::load(&root().join("tools/sim-defs/generated/defs.json")).expect("defs load")
}

/// (string ids of all Terrain/Furniture defs, looks_like chain map)
fn tf_universe(reg: &DefRegistry) -> (BTreeSet<String>, HashMap<String, Option<String>>) {
    let defs = reg.tiledefs();
    let mut tf: BTreeSet<String> = BTreeSet::new();
    let mut chain: HashMap<String, Option<String>> = HashMap::new();
    for d in defs.defs.as_ref().map(Vec::as_slice).unwrap_or(&[]) {
        let Some(sid) = d.string_id.clone() else {
            continue;
        };
        if d.kind == TileKind::Terrain || d.kind == TileKind::Furniture {
            tf.insert(sid.clone());
        }
        chain.entry(sid).or_insert_with(|| {
            d.looks_like.clone().filter(|s| !s.is_empty())
        });
    }
    (tf, chain)
}

// ---------------------------------------------------------- defs-wide spec

#[test]
fn every_terrain_furniture_def_resolves() {
    if !have_base() {
        eprintln!("SKIP every_terrain_furniture_def_resolves: base table absent");
        return;
    }
    let reg = registry();
    let (tf, chain) = tf_universe(&reg);
    let pinned = pinned_fallback_ids();
    assert_eq!(pinned.len(), 282, "pinned census list size");

    // The census itself, recomputed against the BASE run: the
    // fallback set (T+F defs that do not resolve there) must be
    // exactly the pinned list. This half is tileset-pin stable
    // and must hold before, during, and after the programme.
    let base = MaterialTable::load_cached(&base_dir()).expect("base table loads");
    let fallback_under_base: BTreeSet<String> = tf
        .iter()
        .filter(|sid| !resolves(&base, &chain, sid))
        .cloned()
        .collect();
    assert_eq!(
        fallback_under_base, pinned,
        "fallback set under the base run must equal the pinned 282-id census"
    );

    // The programme spec against the ACTIVE set.
    let active_path = active_dir();
    let active = MaterialTable::load_cached(&active_path).expect("active table loads");
    let unresolved: Vec<&String> = tf
        .iter()
        .filter(|sid| !resolves(&active, &chain, sid))
        .collect();
    let gen = generated_ids();
    let generated_resolved: BTreeSet<&String> = pinned
        .iter()
        .filter(|sid| {
            gen.contains(*sid)
                && active
                    .get(sid)
                    .map(|m| m.model.is_some())
                    .unwrap_or(false)
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "every Terrain/Furniture def must resolve under the active set ({}): \
         {} unresolved, {} of 282 fallback defs carry a generated model; \
         first unresolved: {:?}",
        active_path.display(),
        unresolved.len(),
        generated_resolved.len(),
        unresolved.first(),
    );
    assert_eq!(
        generated_resolved.len(),
        pinned.len(),
        "every pinned fallback def must resolve via its OWN marked generated \
         entry: {} of {} do",
        generated_resolved.len(),
        pinned.len(),
    );
}

// ---------------------------------------------------------- city spec

/// The batch-1 chairs and their city cell counts (census
/// 2026-12-01): every cell must seat the generated model.
const GENERATED_CHAIRS: [(&str, usize); 2] = [("f_barber_chair", 2), ("f_exam_chair", 1)];

#[test]
fn city_fallback_furniture_seats_generated() {
    if !have_base() {
        eprintln!("SKIP city_fallback_furniture_seats_generated: base table absent");
        return;
    }
    let root = root();
    let reg = registry();
    let scene =
        Scene::load_file(&root.join("crates/sim/scenes/city.toml")).expect("city scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("city world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let active_path = active_dir();
    let table = MaterialTable::load_cached(&active_path).expect("active table loads");

    // Furniture cells per string id, straight from the snapshot
    // (same extraction as the looks_like gate).
    let furn_strings: HashMap<u32, String> = defs
        .defs
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter(|d| d.kind == TileKind::Furniture)
        .filter_map(|d| d.string_id.clone().map(|s| (d.id, s)))
        .collect();
    let blocks = snap.blocks.as_ref().map(Vec::as_slice).unwrap_or(&[]);
    let min_z = blocks
        .iter()
        .map(|b| b.origin.as_ref().map(|o| o.z).unwrap_or(0))
        .min()
        .unwrap_or(0);
    let mut cells: BTreeMap<String, Vec<(i32, i32, u32)>> = BTreeMap::new();
    for block in blocks {
        let (ox, oy, oz) = block
            .origin
            .as_ref()
            .map(|o| (o.x, o.y, o.z))
            .unwrap_or((0, 0, 0));
        for (i, &f) in block
            .furniture
            .as_ref()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            if f == 0 {
                continue;
            }
            let Some(sid) = furn_strings.get(&f) else {
                continue;
            };
            cells.entry(sid.clone()).or_default().push((
                ox + (i % 12) as i32,
                oy + (i / 12) as i32,
                (oz - min_z) as u32,
            ));
        }
    }
    let total_cells: usize = cells.values().map(Vec::len).sum();
    assert_eq!(total_cells, 382, "city furniture census changed");

    let props = prop_scene_for_wire(&defs, &snap, &table)
        .expect("the city seats a furniture prop scene");
    let placed: BTreeSet<(i32, i32, u32)> = props
        .placements
        .iter()
        .map(|p| (p.x, p.y, p.level))
        .collect();

    // The headline spec: EVERY city furniture cell seats.
    // Pre-programme this reads 379 (the two chairs seat nothing).
    let unseated: Vec<&str> = cells
        .iter()
        .filter(|(_, list)| list.iter().any(|c| !placed.contains(c)))
        .map(|(sid, _)| sid.as_str())
        .collect();
    assert_eq!(
        props.placements.len(),
        382,
        "city furniture placements under the active set ({}): \
         unseated ids: {unseated:?}",
        active_path.display(),
    );
    assert!(
        unseated.is_empty(),
        "no city furniture id may be unseated under the active set: {unseated:?}"
    );

    // The chairs seat the GENERATED models specifically: the
    // model data stamped at each chair cell equals the active
    // table's own (marked generated) model for that id.
    let gen = generated_ids();
    let model_by_furn: HashMap<u32, &PropModelData> =
        props.models.iter().map(|(id, m)| (*id, m)).collect();
    for (sid, want) in GENERATED_CHAIRS {
        assert!(
            gen.contains(sid),
            "{sid} must carry a marked generated entry in the active set"
        );
        let want_model = table
            .get(sid)
            .and_then(|m| m.model.as_ref())
            .unwrap_or_else(|| panic!("{sid} carries a model in the active set"));
        let cell_list = cells.get(sid).unwrap_or_else(|| panic!("{sid} present in city"));
        assert_eq!(cell_list.len(), want, "{sid} city cell count (census)");
        for c in cell_list {
            let p = props
                .placements
                .iter()
                .find(|p| (p.x, p.y, p.level) == *c)
                .unwrap_or_else(|| panic!("{sid} cell {c:?} seats"));
            let seated = model_by_furn
                .get(&p.furn_id)
                .unwrap_or_else(|| panic!("{sid} placement references a scene model"));
            assert_eq!(
                *seated, want_model,
                "{sid} cell {c:?} seats the generated model, not a substitute"
            );
        }
    }
}
