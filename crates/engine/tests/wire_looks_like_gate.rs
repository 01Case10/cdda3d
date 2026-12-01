//! looks_like seating gate (fix plan 2026-12-01, decisions
//! D1=B / D2=A / D3=A).
//!
//! The defect: `prop_scene_for_wire` / `tree_scene_for_wire`
//! resolved a def's model by its OWN string id only, so a def
//! that exists in the game data purely as a `looks_like` alias
//! (fg_ref −1 — the game draws it with another def's art) had
//! no material entry and its cells silently seated NOTHING on
//! the wire path: no model, no coarse fallback. The city census
//! (tree_census probe, 2026-12-01) counted 104 of 382 city
//! furniture cells unseated across 25 ids; 101 of them resolve
//! through looks_like chains to a modelled def. The fix follows
//! the chain in the seaters (one shared helper, both seaters).
//!
//! Failing-first record: on the pre-fix code,
//! `city_looks_like_furniture_seats` fails 278 != 379
//! placements, and the two synthetic tests fail with only the
//! own-entry control cells seated. The two allowlisted ids
//! (D3=A) — f_barber_chair (looks_like is itself, still no
//! entry) and f_exam_chair (no looks_like, no fg) — stay
//! unseated by design; if the export ever gains their art this
//! gate trips and the allowlist must be revisited.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use engine::materials::MaterialTable;
use engine::wire::{prop_scene_for_wire, tree_scene_for_wire};
use proto::{SnapshotT, SubmapBlockT, TileDefT, TileDefsT, TileKind, Vec3iT};
use sim::{DefRegistry, Scene, World};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn have_table() -> bool {
    root().join("assets/ultica_run1/materials.json").exists()
}

// ---------------------------------------------------------- city defect test

/// The D3=A allowlist: present in the city, unseatable until
/// the export carries their art.
const ALLOWLIST_UNSEATED: [&str; 2] = ["f_barber_chair", "f_exam_chair"];

/// Headline looks_like-only ids and their city cell counts
/// (census 2026-12-01): every one of these cells must seat.
const HEADLINE: [(&str, usize); 5] = [
    ("f_bench_park", 33),
    ("f_gas_oven", 10),
    ("f_bunkbed", 5),
    ("f_bench_wooden", 5),
    ("f_atm", 4),
];

#[test]
fn city_looks_like_furniture_seats() {
    if !have_table() {
        eprintln!("SKIP city_looks_like_furniture_seats: model table absent (assets/ultica_run1)");
        return;
    }
    let root = root();
    let reg =
        DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json")).expect("defs load");
    let scene =
        Scene::load_file(&root.join("crates/sim/scenes/city.toml")).expect("city scene loads");
    let mut world = World::from_scene(&reg, &scene).expect("city world builds");
    let snap = world.snapshot(&reg);
    let defs = reg.tiledefs().clone();
    let table = MaterialTable::load_cached(&root.join("assets/ultica_run1")).expect("table loads");

    // Furniture cells per string id, straight from the snapshot
    // (def ids are per-kind: key the def map by Furniture defs).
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
    // sid -> cell positions (x, y, level)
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
    assert_eq!(
        placed.len(),
        props.placements.len(),
        "placements are per-cell (no duplicate positions)"
    );

    // The headline number: 278 own-entry seats + 101 looks_like
    // recoveries = 379. Pre-fix this reads 278.
    assert_eq!(
        props.placements.len(),
        379,
        "city furniture placements: own-entry seats + looks_like recoveries"
    );

    // Per-id: the headline alias ids seat EVERY cell.
    for (sid, want) in HEADLINE {
        let cell_list = cells.get(sid).unwrap_or_else(|| panic!("{sid} present in city"));
        assert_eq!(cell_list.len(), want, "{sid} city cell count (census)");
        let seated = cell_list.iter().filter(|c| placed.contains(c)).count();
        assert_eq!(seated, want, "{sid}: every cell seats via its looks_like chain");
    }

    // The unseated set is EXACTLY the D3 allowlist.
    let unseated: BTreeSet<&str> = cells
        .iter()
        .filter(|(_, list)| list.iter().any(|c| !placed.contains(c)))
        .map(|(sid, _)| sid.as_str())
        .collect();
    let allow: BTreeSet<&str> = ALLOWLIST_UNSEATED.into_iter().collect();
    assert_eq!(
        unseated, allow,
        "unseated furniture ids must be exactly the D3 allowlist"
    );
    // And the allowlisted ids seat nothing at all (no partial art).
    for sid in ALLOWLIST_UNSEATED {
        let cell_list = cells.get(sid).unwrap_or_else(|| panic!("{sid} present in city"));
        let seated = cell_list.iter().filter(|c| placed.contains(c)).count();
        assert_eq!(seated, 0, "{sid} is allowlisted unseated (D3=A)");
    }
}

// ---------------------------------------------------------- synthetic fixtures

fn mat_entry(id: &str, index: usize) -> String {
    format!(
        r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{index},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
    )
}

fn model_entry(index: usize, kind: Option<&str>) -> String {
    match kind {
        Some(k) => format!(
            r#"{{"material_index":{index},"size":[1,1,1],"palette":[[9,9,9]],"voxels":"0000","kind":"{k}"}}"#
        ),
        None => format!(
            r#"{{"material_index":{index},"size":[1,1,1],"palette":[[9,9,9]],"voxels":"0000"}}"#
        ),
    }
}

/// A temp-dir v2 table from (id, model) pairs: `model` is
/// `Some(kind)` for a modelled entry (`None` kind = the entry
/// carries no kind field, which loads as Standing), or `None`
/// for a material with NO model entry at all.
fn fixture_table(tag: &str, entries: &[(&str, Option<Option<&str>>)]) -> MaterialTable {
    let dir = std::env::temp_dir().join(format!("engine_looks_like_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("blocks.json"),
        r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
    )
    .unwrap();
    let mats: Vec<String> = entries
        .iter()
        .enumerate()
        .map(|(i, (id, _))| mat_entry(id, i))
        .collect();
    let models: Vec<String> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, (_, m))| m.map(|kind| model_entry(i, kind)))
        .collect();
    let json = format!(
        r#"{{"version":2,"materials":[{}],"macros":[],"models":[{}]}}"#,
        mats.join(","),
        models.join(",")
    );
    std::fs::write(dir.join("materials.json"), json).unwrap();
    MaterialTable::load(&dir).expect("fixture table loads")
}

fn tile_def(
    id: u32,
    sid: &str,
    kind: TileKind,
    flags: Option<Vec<&str>>,
    looks_like: Option<&str>,
) -> TileDefT {
    // Generated table types are #[non_exhaustive] outside the
    // proto crate: build via Default + field assignment.
    let mut d = TileDefT::default();
    d.id = id;
    d.string_id = Some(sid.into());
    d.kind = kind;
    d.flags = flags.map(|fs| fs.into_iter().map(str::to_string).collect());
    d.looks_like = looks_like.map(str::to_string);
    d
}

fn one_block_snapshot(terrain: Vec<u32>, furniture: Vec<u32>) -> SnapshotT {
    let mut origin = Vec3iT::default();
    origin.x = 0;
    origin.y = 0;
    origin.z = 0;
    let mut block = SubmapBlockT::default();
    block.origin = Some(origin);
    block.terrain = Some(terrain);
    block.furniture = Some(furniture);
    let mut snap = SnapshotT::default();
    snap.blocks = Some(vec![block]);
    snap
}

fn grid(cells: &[(usize, usize, u32)]) -> Vec<u32> {
    let mut v = vec![0u32; 144];
    for &(x, y, id) in cells {
        v[y * 12 + x] = id;
    }
    v
}

// ---------------------------------------------------------- mechanism test

#[test]
fn looks_like_chain_cycle_and_cross_kind() {
    // Furniture def ids (per-kind): 1 f_chair (own model),
    // 2 f_stool -> f_chair, 3 f_barstool -> f_stool -> f_chair
    // (2-step), 4 f_selfy -> f_selfy (self-cycle), 5 f_ghost ->
    // f_nonexistent (missing target), 6 f_wallterm -> t_terminal
    // (cross-kind: the target is a TERRAIN def).
    let mut defs = TileDefsT::default();
    defs.defs = Some(vec![
            tile_def(1, "f_chair", TileKind::Furniture, None, None),
            tile_def(2, "f_stool", TileKind::Furniture, None, Some("f_chair")),
            tile_def(3, "f_barstool", TileKind::Furniture, None, Some("f_stool")),
            tile_def(4, "f_selfy", TileKind::Furniture, None, Some("f_selfy")),
            tile_def(5, "f_ghost", TileKind::Furniture, None, Some("f_nonexistent")),
            tile_def(6, "f_wallterm", TileKind::Furniture, None, Some("t_terminal")),
            tile_def(1, "t_terminal", TileKind::Terrain, None, None),
            tile_def(2, "t_floor", TileKind::Terrain, None, None),
        ]);
    // Only f_chair and t_terminal carry models; every alias id
    // is absent from the table entirely (the census shape).
    let table = fixture_table(
        "chain",
        &[
            ("f_chair", Some(None)),
            ("t_terminal", Some(None)),
        ],
    );
    let furniture = grid(&[
        (0, 0, 3), // f_barstool: 2-step chain
        (1, 0, 4), // f_selfy: self-cycle
        (2, 0, 5), // f_ghost: missing target
        (3, 0, 6), // f_wallterm: cross-kind target
        (4, 0, 1), // f_chair: own-entry control
        (5, 0, 2), // f_stool: 1-step chain
    ]);
    let snap = one_block_snapshot(grid(&[]), furniture);

    let props = prop_scene_for_wire(&defs, &snap, &table)
        .expect("the control + resolved cells seat a prop scene");
    let placed: BTreeSet<(i32, i32)> = props.placements.iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(
        placed,
        BTreeSet::from([(0, 0), (3, 0), (4, 0), (5, 0)]),
        "chain, cross-kind and control cells seat; cycle and missing-target cells do not"
    );
    // Resolved keying: f_barstool / f_stool placements carry
    // f_chair's scene-local model id (one shared model entry),
    // f_wallterm carries t_terminal's.
    assert_eq!(props.models.len(), 2, "models keyed by RESOLVED sid");
    let id_at = |x: i32| props.placements.iter().find(|p| p.x == x).unwrap().furn_id;
    assert_eq!(id_at(0), id_at(4), "f_barstool resolves to f_chair's model");
    assert_eq!(id_at(5), id_at(4), "f_stool resolves to f_chair's model");
    assert_ne!(id_at(3), id_at(4), "f_wallterm resolves to t_terminal's model");
}

// ---------------------------------------------------------- tree seater test

#[test]
fn tree_seater_resolves_looks_like() {
    // Terrain def ids: 1 t_tree_oak (own Standing model),
    // 2 t_tree_fake (NO table entry, looks_like t_tree_oak),
    // 3 t_tree_modeless (table entry WITHOUT a model,
    // looks_like t_tree_oak), 4 t_tree_groundy (own model of
    // kind Ground, looks_like t_tree_oak — an own model is
    // never overridden, and a Ground model is not a tree seat).
    let mut defs = TileDefsT::default();
    defs.defs = Some(vec![
            tile_def(1, "t_tree_oak", TileKind::Terrain, Some(vec!["TREE"]), None),
            tile_def(
                2,
                "t_tree_fake",
                TileKind::Terrain,
                Some(vec!["TREE"]),
                Some("t_tree_oak"),
            ),
            tile_def(
                3,
                "t_tree_modeless",
                TileKind::Terrain,
                Some(vec!["TREE"]),
                Some("t_tree_oak"),
            ),
            tile_def(
                4,
                "t_tree_groundy",
                TileKind::Terrain,
                Some(vec!["TREE"]),
                Some("t_tree_oak"),
            ),
        ]);
    let table = fixture_table(
        "tree",
        &[
            ("t_tree_oak", Some(Some("standing"))),
            ("t_tree_modeless", None),
            ("t_tree_groundy", Some(Some("ground"))),
        ],
    );
    let terrain = grid(&[
        (0, 0, 1), // oak: control
        (1, 0, 2), // fake: no own entry
        (2, 0, 4), // groundy: own Ground model, never overridden
        (3, 0, 3), // modeless: own entry, no model
    ]);
    let snap = one_block_snapshot(terrain, grid(&[]));

    let trees = tree_scene_for_wire(&defs, &snap, &table)
        .expect("the control + resolved trees seat a tree scene");
    let placed: BTreeSet<(i32, i32)> = trees.placements.iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(
        placed,
        BTreeSet::from([(0, 0), (1, 0), (3, 0)]),
        "oak + both looks_like-resolved trees seat; the Ground-model tree does not"
    );
    assert_eq!(
        trees.models.len(),
        1,
        "all seated trees share t_tree_oak's resolved model entry"
    );
}
