//! City scene gate (city-scene plan 2026-11-30, P1).
//!
//! Contract under test:
//! - the checked-in `city.toml` is exactly the generator's output
//!   for seed 1, and generation is deterministic (twice,
//!   byte-identical);
//! - layout invariants: dims are multiples of the 12-tile submap;
//!   every id in the scene resolves in the 0.I-1 registry; the
//!   road network is connected corner-to-corner; every building
//!   doorstep is reachable from the spawn over passable terrain
//!   with doors closed, and every ground-floor interior tile is
//!   reachable when doors count as passable (no sealed lots);
//! - the D4 object-count contract: >= 40 distinct terrain ids,
//!   >= 60 distinct furniture ids, >= 25 vehicles, >= 30
//!   creatures, >= 500 item stacks, >= 20 lights.
//!
//! `street_block_does_not_meet_city_contract` is the
//! failing-first evidence: the same contract evaluated against
//! the old one-house scene fails on every count, proving the
//! assertions have teeth.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use sim::defs::Kind;
use sim::{DefRegistry, Scene};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

fn load(name: &str) -> (DefRegistry, Scene) {
    let reg = DefRegistry::load(&defs_path()).expect("defs load");
    let scene = Scene::load_file(&scene_path(name)).expect("scene load");
    (reg, scene)
}

/// Id grids for z0: (terrain, furniture) string ids per tile.
fn z0_grids(scene: &Scene) -> (Vec<Vec<String>>, Vec<Vec<String>>, usize, usize) {
    let sec = scene
        .zsections
        .iter()
        .find(|s| s.z == 0)
        .expect("scene has a z0 section");
    let (w, h) = (sec.width, sec.height);
    let decode = |rows: &Vec<String>| -> Vec<Vec<String>> {
        rows.iter()
            .map(|row| {
                row.chars()
                    .map(|c| sec.legend.get(&c).cloned().unwrap_or_default())
                    .collect()
            })
            .collect()
    };
    let ter = decode(&sec.map);
    let furn = sec
        .furn
        .as_ref()
        .map(|rows| decode(rows))
        .unwrap_or_else(|| vec![vec![String::new(); w]; h]);
    (ter, furn, w, h)
}

#[derive(Debug, Default)]
struct Report {
    terrain_ids: usize,
    furniture_ids: usize,
    vehicles: usize,
    creatures: usize,
    item_stacks: usize,
    lights: usize,
}

fn report(scene: &Scene) -> Report {
    let mut ter = HashSet::new();
    let mut furn = HashSet::new();
    for sec in &scene.zsections {
        for row in &sec.map {
            for c in row.chars() {
                if let Some(id) = sec.legend.get(&c) {
                    ter.insert(id.clone());
                }
            }
        }
        if let Some(rows) = &sec.furn {
            for row in rows {
                for c in row.chars() {
                    if c != '.' {
                        if let Some(id) = sec.legend.get(&c) {
                            furn.insert(id.clone());
                        }
                    }
                }
            }
        }
    }
    Report {
        terrain_ids: ter.len(),
        furniture_ids: furn.len(),
        vehicles: scene.vehicles.len(),
        creatures: scene.spawns.iter().filter(|s| s.type_id != "player").count(),
        item_stacks: scene.items.len(),
        lights: scene.lights.len(),
    }
}

fn contract_failures(r: &Report) -> Vec<String> {
    let mut f = Vec::new();
    if r.terrain_ids < 40 {
        f.push(format!("terrain ids {} < 40", r.terrain_ids));
    }
    if r.furniture_ids < 60 {
        f.push(format!("furniture ids {} < 60", r.furniture_ids));
    }
    if r.vehicles < 25 {
        f.push(format!("vehicles {} < 25", r.vehicles));
    }
    if r.creatures < 30 {
        f.push(format!("creatures {} < 30", r.creatures));
    }
    if r.item_stacks < 500 {
        f.push(format!("item stacks {} < 500", r.item_stacks));
    }
    if r.lights < 20 {
        f.push(format!("lights {} < 20", r.lights));
    }
    f
}

#[test]
fn street_block_does_not_meet_city_contract() {
    let (_reg, scene) = load("street_block");
    let r = report(&scene);
    let failures = contract_failures(&r);
    println!("street_block contract report: {r:?}; failures: {failures:?}");
    assert!(
        failures.len() >= 5,
        "street_block should fail the city contract on nearly every count, got {failures:?}"
    );
}

#[test]
fn city_determinism_and_fixture_freshness() {
    let a = sim::citygen::generate_city_toml(1);
    let b = sim::citygen::generate_city_toml(1);
    assert_eq!(a, b, "same seed must generate byte-identical TOML");
    let checked_in = std::fs::read_to_string(scene_path("city")).expect("city.toml exists");
    assert_eq!(
        a, checked_in,
        "checked-in city.toml must equal the generator output (regenerate: cargo run -p sim --example gen_city)"
    );
}

#[test]
fn city_object_count_contract() {
    let (_reg, scene) = load("city");
    let r = report(&scene);
    println!("city contract report: {r:?}");
    let failures = contract_failures(&r);
    assert!(failures.is_empty(), "city contract failures: {failures:?}");
}

#[test]
fn city_ids_resolve_and_dims() {
    let (reg, scene) = load("city");
    for sec in &scene.zsections {
        assert_eq!(sec.width % 12, 0, "width multiple of submap");
        assert_eq!(sec.height % 12, 0, "height multiple of submap");
        assert_eq!(sec.width, 144);
        assert_eq!(sec.height, 144);
        for id in sec.legend.values() {
            let kind = if id.starts_with("t_") {
                Kind::Terrain
            } else if id.starts_with("f_") {
                Kind::Furniture
            } else {
                panic!("unexpected legend id {id}");
            };
            assert!(
                reg.def_by_string(kind, id).is_some(),
                "legend id {id} must resolve in the registry"
            );
        }
    }
    // The world must build (validates spawns/items/vehicles/etc).
    let _world = sim::World::from_scene(&reg, &scene).expect("city world builds");
}

fn bfs(start: (usize, usize), pass: &dyn Fn(usize, usize) -> bool, w: usize, h: usize) -> HashSet<(usize, usize)> {
    let mut seen = HashSet::new();
    let mut q = VecDeque::new();
    if pass(start.0, start.1) {
        seen.insert(start);
        q.push_back(start);
    }
    while let Some((x, y)) = q.pop_front() {
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < w && ny < h && !seen.contains(&(nx, ny)) && pass(nx, ny) {
                seen.insert((nx, ny));
                q.push_back((nx, ny));
            }
        }
    }
    seen
}

#[test]
fn city_road_network_connected() {
    let (_reg, scene) = load("city");
    let (ter, _f, w, h) = z0_grids(&scene);
    let is_road = |x: usize, y: usize| {
        matches!(
            ter[y][x].as_str(),
            "t_pavement" | "t_sidewalk" | "t_pavement_y" | "t_manhole"
        )
    };
    let total_roads = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| is_road(x, y))
        .count();
    let seen = bfs((1, 1), &is_road, w, h);
    println!("roads: {} tiles, {} reached from the SW corner", total_roads, seen.len());
    assert_eq!(
        seen.len(),
        total_roads,
        "road network must be one connected component, corner to corner"
    );
    assert!(seen.contains(&(122, 122)), "far intersection reached");
    assert!(seen.contains(&(122, 2)), "far corner road reached");
}

#[test]
fn city_no_sealed_lots() {
    let (reg, scene) = load("city");
    let (ter, furn, w, h) = z0_grids(&scene);
    let cost = |id: &str, kind: Kind| -> Option<i32> {
        reg.def_by_string(kind, id).and_then(|d| d.move_cost)
    };
    // Passability mirroring rules.rs move_cost_ter_furn: terrain
    // cost 0 blocks; furniture modifier < 0 blocks; sum > 0 walks.
    let passable = |x: usize, y: usize, doors_open: bool| -> bool {
        let t = &ter[y][x];
        if doors_open && t == "t_door_c" {
            return true;
        }
        let tc = cost(t, Kind::Terrain).unwrap_or(0);
        if tc == 0 {
            return false;
        }
        let f = &furn[y][x];
        let fc = if f.is_empty() {
            0
        } else {
            cost(f, Kind::Furniture).unwrap_or(0)
        };
        if fc < 0 {
            return false;
        }
        tc + fc > 0
    };
    let spawn = (2usize, 141usize);
    let closed = bfs(spawn, &|x, y| passable(x, y, false), w, h);
    let open = bfs(spawn, &|x, y| passable(x, y, true), w, h);

    // Every door: a neighbour reachable with doors closed (the
    // doorstep), and the door itself crossed when doors open.
    let mut doors = 0;
    for y in 0..h {
        for x in 0..w {
            if ter[y][x] == "t_door_c" {
                doors += 1;
                let neighbours = [
                    (x.wrapping_sub(1), y),
                    (x + 1, y),
                    (x, y.wrapping_sub(1)),
                    (x, y + 1),
                ];
                assert!(
                    neighbours.iter().any(|&n| closed.contains(&n)),
                    "door at ({x},{y}) has no reachable doorstep"
                );
                assert!(open.contains(&(x, y)), "door at ({x},{y}) not crossed in doors-open fill");
            }
        }
    }
    assert!(doors >= 20, "expected at least 20 building doors, got {doors}");

    // Every ground-floor interior floor tile reachable doors-open.
    let floor_ids: HashSet<&str> = [
        "t_floor", "t_carpet_red", "t_carpet_green", "t_carpet_yellow",
        "t_floor_red", "t_floor_blue", "t_linoleum_white",
        "t_linoleum_gray", "t_concrete", "t_brick_floor",
        "t_marble_floor", "t_metal_floor", "t_floor_burnt",
    ]
    .into_iter()
    .collect();
    // A floor tile counts as sealed only if it is itself standable
    // (terrain passable, no blocking furniture on it) yet the
    // doors-open fill never reaches it. Floor under a fridge is
    // occupied, not sealed.
    let mut unreachable = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if floor_ids.contains(ter[y][x].as_str())
                && passable(x, y, true)
                && !open.contains(&(x, y))
            {
                unreachable.push((x, y));
            }
        }
    }
    println!(
        "doors: {doors}; doors-open fill: {} tiles; unreachable interior floors: {}",
        open.len(),
        unreachable.len()
    );
    assert!(
        unreachable.is_empty(),
        "sealed interior floor tiles (first 10): {:?}",
        &unreachable[..unreachable.len().min(10)]
    );
    // Sanity: the fills are not trivially everything.
    let _ = HashMap::<i32, i32>::new();
    assert!(closed.len() > 5_000, "outdoor fill should cover streets+yards");
}
