//! Conditional (per-building) cutaway gate — Joey's rule,
//! 2026-11-30, decisions D1–D5 all A:
//!
//! > Only do cut away if the player can see inside the building
//! > or are inside the building. Otherwise do not cut away.
//!
//! The pre-change cutaway is a global z-level filter: the level
//! above the player is kept or dropped for every building at
//! once. This gate pins the per-building form two ways:
//!
//! A. On wire-shaped fake data (two roofed houses side by side,
//!    built like `proto::samples::sample_roofed_house_snapshot`
//!    but with the Phase 10 `outside[]` arrays those fixtures
//!    predate, and with HONEST transparency flags — the proto
//!    samples mark every def TRANSPARENT, which would make
//!    walls see-through; `honest_defs` corrects the flags by
//!    string_id so the sight path sees the same world the
//!    geometry describes):
//!
//! 1. Player outside with no sight line into either house:
//!    BOTH roofs stay — even though the fixture's lit/seen
//!    marks both interiors Visible. Sight is computed by
//!    line-of-sight over the defs' transparency (option A,
//!    Joey 2026-11-30), never from the seen grid: the sim's
//!    seen follows its lightmap/flood and marks a windowed
//!    house's interior seen from anywhere nearby (measured),
//!    so it cannot carry the distinction.
//! 2. Player inside house 1: house 1's roof is cut, house 2's
//!    stays, and BOTH houses' walls stay (the 2026-11-25
//!    roof-only rule is unchanged).
//! 3. Player outside a window with a sight line through it
//!    into the room: that house's roof is cut, the other's
//!    stays. MEMORIZED marks change nothing either way —
//!    the sight set is computed from the player's current
//!    position only, so remembered is structurally not
//!    "can see inside" (D1=A).
//! 4. No `outside[]` data at all (fail closed): a player
//!    outside cuts nothing; a player standing under house 1's
//!    roof cuts that roof's connected component only (the
//!    position fallback).
//! 5. RT parity: `world_from_wire` (the RT path's world
//!    builder) agrees with the raster filtered map on every
//!    scenario — roof cell present/absent over each house.
//!
//! B. On a REAL sim snapshot (the registry defs + the sim's
//!    own snapshot of the roofed-house scene, three player
//!    postures): the same verdicts — 0 / 36 / 36 roof-cut
//!    columns for outside-blind / outside-at-window / inside.
//!    This is the regression test for the defect the sign-off
//!    captures exposed (2026-11-30): on real def-id data the
//!    first build's visibility trigger never fired at all.
//!
//! The visible-level set used throughout is the live posture:
//! the level filter KEEPS the roof level (`HideAbove(0)` at
//! player z + 1, the windowed app's default `HideAbove(1)`
//! sync), so any roof missing from the filtered map is missing
//! because the conditional rule cut it, not because the level
//! filter dropped the whole level. Explicit capture cutaways
//! (`--cutaway z` at the player's own z) keep their global
//! meaning (D5=A) and are not exercised here —
//! `roof_snapshot_gate` pins those.

use engine::cutaway::CutawayMode;
use engine::wire::{palette_resolver, WireScene};
use mesher::chunk::ChunkMap;
use proto::samples::*;
use proto::{LitLevel, SnapshotT, SubmapBlockT};

/// The sample roofed tiledefs with honest transparency flags.
/// The proto samples give EVERY def `flags = ["TRANSPARENT"]`
/// (a fixture shortcut for other gates); under the sight rule
/// that would make walls see-through, so this gate corrects
/// the flags by string_id to what the real data carries:
/// walls, the closed door, and roof materials are opaque;
/// grass, floor, windows, and the open door are transparent.
/// Boundary flags are restored too (real t_wall/t_window
/// carry WALL/WINDOW): without them the window never
/// derives as wall boundary and the window-chop rule
/// (Joey 2026-12-24) goes unexercised at wire level.
fn honest_defs() -> proto::TileDefsT {
    let mut defs = sample_roofed_tiledefs();
    for d in defs.defs.as_mut().unwrap().iter_mut() {
        let sid = d.string_id.as_deref().unwrap_or("");
        let transparent = matches!(
            sid,
            "t_open_air" | "t_grass" | "t_floor" | "t_window" | "t_door_o"
        );
        let mut flags: Vec<String> = if transparent {
            vec!["TRANSPARENT".to_string()]
        } else {
            Vec::new()
        };
        match sid {
            "t_wall" => flags.push("WALL".to_string()),
            "t_window" => flags.push("WINDOW".to_string()),
            "t_door_c" | "t_door_o" => flags.push("DOOR".to_string()),
            _ => {}
        }
        d.flags = Some(flags);
    }
    defs
}

/// House footprints in world tiles: house 1 occupies the
/// 6x6 at (3..=8, 3..=8) of submap (0,0); house 2 the same
/// local footprint of submap (12,0) — world x 15..=20.
const HOUSE1: std::ops::RangeInclusive<i32> = 3..=8;
const HOUSE2: std::ops::RangeInclusive<i32> = 15..=20;
const HOUSE_Y: std::ops::RangeInclusive<i32> = 3..=8;
/// Interior floor tiles of a house (inside the wall ring).
fn interior(house_x: &std::ops::RangeInclusive<i32>) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for y in 4..=7 {
        for x in (*house_x.start() + 1)..=(*house_x.end() - 1) {
            out.push((x, y));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum InteriorVis {
    Visible,
    Hidden,
    Memorized,
}

struct Scenario {
    player: [i32; 3],
    house1_vis: InteriorVis,
    house2_vis: InteriorVis,
    with_outside: bool,
}

fn idx(x: usize, y: usize) -> usize {
    y * 12 + x
}

/// One submap block of the two-house scene. `house` is the
/// world-x footprint of the house in THIS submap, or None for
/// a plain-grass submap (not used — both submaps carry one).
fn block(origin_x: i32, z: i32, house_local: std::ops::RangeInclusive<i32>, vis: InteriorVis, with_outside: bool) -> SubmapBlockT {
    let mut terrain = vec![TER_GRASS; 144];
    let (mut lit, mut seen) = (vec![LitLevel::LIT; 144], vec![255u8; 144]);
    if z < 0 {
        terrain = vec![TER_OPEN_AIR; 144];
        lit = vec![LitLevel::DARK; 144];
        seen = vec![0u8; 144];
    } else if z == 0 {
        for y in 3..=8usize {
            for x in 3..=8usize {
                let edge = x == 3 || x == 8 || y == 3 || y == 8;
                terrain[idx(x, y)] = if edge { TER_WALL } else { TER_FLOOR };
            }
        }
        terrain[idx(6, 8)] = TER_DOOR;
        terrain[idx(5, 3)] = TER_WINDOW;
        terrain[idx(3, 6)] = TER_WINDOW;
        // Interior visibility is the scenario's variable.
        for y in 4..=7usize {
            for x in 4..=7usize {
                match vis {
                    InteriorVis::Visible => {
                        lit[idx(x, y)] = LitLevel::LIT;
                        seen[idx(x, y)] = 255;
                    }
                    InteriorVis::Hidden => {
                        lit[idx(x, y)] = LitLevel::BLANK;
                        seen[idx(x, y)] = 0;
                    }
                    InteriorVis::Memorized => {
                        lit[idx(x, y)] = LitLevel::MEMORIZED;
                        seen[idx(x, y)] = 64;
                    }
                }
            }
        }
        let _ = house_local;
    } else {
        terrain = vec![TER_OPEN_AIR; 144];
        for y in 3..=8usize {
            for x in 3..=8usize {
                terrain[idx(x, y)] = TER_ROOF_SHINGLE;
            }
        }
        lit = vec![LitLevel::BRIGHT; 144];
    }
    // The game's outside verdict (is_outside && !is_roofed):
    // the footprint (walls + floor) is not outside; the yard is.
    let outside = if with_outside {
        let mut o = vec![true; 144];
        if z == 0 {
            for y in 3..=8usize {
                for x in 3..=8usize {
                    o[idx(x, y)] = false;
                }
            }
        }
        Some(o)
    } else {
        None
    };
    // Generated table types are #[non_exhaustive] outside the
    // proto crate, so the block is a mutated clone of a sample
    // block, exactly as the other wire gates build theirs.
    let mut b = sample_roofed_house_snapshot()
        .blocks
        .as_ref()
        .unwrap()[0]
        .clone();
    b.origin = Some(v3(origin_x, 0, z));
    b.terrain = Some(terrain);
    b.furniture = Some(vec![0; 144]);
    b.top_item = Some(vec![0; 144]);
    b.item_count = Some(vec![0; 144]);
    b.lit = Some(lit);
    b.seen = Some(seen);
    b.outside = outside;
    b
}

fn snapshot(sc: &Scenario) -> SnapshotT {
    let mut blocks = Vec::new();
    for z in [-1, 0, 1] {
        blocks.push(block(0, z, HOUSE1.clone(), sc.house1_vis, sc.with_outside));
        blocks.push(block(12, z, HOUSE2.clone(), sc.house2_vis, sc.with_outside));
    }
    let mut player = sample_player_entity();
    player.pos = Some(v3(sc.player[0], sc.player[1], sc.player[2]));
    let mut snap = sample_roofed_house_snapshot();
    snap.view_origin = Some(v3(sc.player[0], sc.player[1], sc.player[2]));
    snap.view_radius = 24;
    snap.blocks = Some(blocks);
    snap.memory_blocks = None;
    snap.entities = Some(vec![player]);
    snap.vehicles = None;
    snap.environment = None;
    snap
}

fn count_id_in(map: &ChunkMap, want: u32, xs: &std::ops::RangeInclusive<i32>, ys: &std::ops::RangeInclusive<i32>) -> usize {
    let mut n = 0;
    for chunk in map.chunks.values() {
        for z in 0..chunk.grid.size[2] as i32 {
            for y in 0..chunk.grid.size[1] as i32 {
                for x in 0..chunk.grid.size[0] as i32 {
                    let wx = chunk.coord[0] * 12 + x;
                    let wy = chunk.coord[1] * 12 + y;
                    if xs.contains(&wx) && ys.contains(&wy) && chunk.grid.get(x, y, z).id == want {
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

/// Run one scenario through the wire build + the shared
/// filtered map at the live posture (roof level kept by the
/// level filter). Returns (roof blocks over house 1, roof
/// blocks over house 2, wall blocks over house 1, wall blocks
/// over house 2) in the filtered map.
fn run(sc: &Scenario) -> (usize, usize, usize, usize) {
    let defs = honest_defs();
    let snap = snapshot(sc);
    let wire = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), None);
    let pz = sc.player[2];
    let visible = CutawayMode::HideAbove(0).visible_levels(pz + 1);
    let filtered = wire.filtered_wire_map(&visible);
    // "Walls" = the whole standing ring: wall + door + window
    // tiles (17 + 1 + 2 per house in this fixture).
    let ring = |xs: &std::ops::RangeInclusive<i32>| {
        count_id_in(&filtered, TER_WALL, xs, &HOUSE_Y)
            + count_id_in(&filtered, TER_DOOR, xs, &HOUSE_Y)
            + count_id_in(&filtered, TER_WINDOW, xs, &HOUSE_Y)
    };
    (
        count_id_in(&filtered, TER_ROOF_SHINGLE, &HOUSE1, &HOUSE_Y),
        count_id_in(&filtered, TER_ROOF_SHINGLE, &HOUSE2, &HOUSE_Y),
        ring(&HOUSE1),
        ring(&HOUSE2),
    )
}

/// Full roof over one house: 36 footprint columns, one slab
/// block each (the fill rule: roof materials stamp slab-only).
const FULL_ROOF: usize = 36;
/// Full wall ring of one house: 20 perimeter tiles (17 wall
/// + 1 door + 2 window) at full height (3 blocks per level
/// under the fill rule).
const FULL_WALLS: usize = 20 * 3;

#[test]
fn closed_unseen_buildings_keep_their_roofs() {
    // The fixture marks both interiors Visible in the seen
    // grid — and it changes nothing: sight is LOS from the
    // player's position, and from (0, 0) every line into
    // either room crosses a wall.
    let sc = Scenario {
        player: [0, 0, 0],
        house1_vis: InteriorVis::Visible,
        house2_vis: InteriorVis::Visible,
        with_outside: true,
    };
    let (r1, r2, w1, w2) = run(&sc);
    assert_eq!(r1, FULL_ROOF, "house 1: no sight line in, roof keeps");
    assert_eq!(r2, FULL_ROOF, "house 2: no sight line in, roof keeps");
    assert_eq!((w1, w2), (FULL_WALLS, FULL_WALLS), "walls untouched");
    println!("conditional cutaway gate: outside + no sight line = no cut");
}

#[test]
fn player_inside_cuts_only_his_building() {
    let sc = Scenario {
        player: [5, 5, 0],
        house1_vis: InteriorVis::Visible,
        house2_vis: InteriorVis::Hidden,
        with_outside: true,
    };
    let (r1, r2, w1, w2) = run(&sc);
    assert_eq!(r1, 0, "house 1: the building the player is inside is cut");
    assert_eq!(r2, FULL_ROOF, "house 2: the neighbouring building is NOT cut");
    // Wall cutaway (Joey, 2026-12-24, supersedes the
    // 2026-11-25 roof-only rule): house 1's camera-facing
    // (north+east at the default eye) boundary walls stub to
    // 1 block — north run 6 tiles (x3..=8 at y3, window
    // included: windows chop with the wall) + east run 6
    // tiles (y3..=8 at x8) minus the shared foreground
    // corner (8,3) = 11 stub tiles; no corner-post
    // exemption at the NW/SE junctions (Joey reversed the
    // posts same day — they read as leftover wall). Each
    // stub loses 2 blocks: 60 - 22 = 38. House 2 untouched.
    assert_eq!(
        (w1, w2),
        (FULL_WALLS - 22, FULL_WALLS),
        "foreground walls stub in the player's house only"
    );
    println!("conditional cutaway gate: inside cuts only his building, foreground walls stub");
}

#[test]
fn los_through_the_window_cuts_only_that_house() {
    // Player directly north of house 1's north window (5, 3):
    // the sight line through the window reaches the room's
    // floor — house 1 is cut, house 2 (no sight line) is not.
    let at_window = Scenario {
        player: [5, 2, 0],
        house1_vis: InteriorVis::Hidden,
        house2_vis: InteriorVis::Hidden,
        with_outside: true,
    };
    let (r1, r2, _, _) = run(&at_window);
    assert_eq!(r1, 0, "house 1: sight line through the window cuts it");
    assert_eq!(r2, FULL_ROOF, "house 2: no sight line, roof stays");

    // The mirror posture at house 2's window (17, 3).
    let at_window2 = Scenario {
        player: [17, 2, 0],
        house1_vis: InteriorVis::Hidden,
        house2_vis: InteriorVis::Hidden,
        with_outside: true,
    };
    let (r1, r2, _, _) = run(&at_window2);
    assert_eq!(r1, FULL_ROOF, "house 1: no sight line, roof stays");
    assert_eq!(r2, 0, "house 2: sight line through the window cuts it");

    // MEMORIZED is not sight: the fixture marks house 1's
    // interior MEMORIZED, but the player stands where no
    // sight line reaches it — no cut. The sight set is
    // computed from the current position only, so memory
    // cannot leak in.
    let memorized = Scenario {
        player: [0, 0, 0],
        house1_vis: InteriorVis::Memorized,
        house2_vis: InteriorVis::Hidden,
        with_outside: true,
    };
    let (r1, r2, _, _) = run(&memorized);
    assert_eq!(r1, FULL_ROOF, "house 1: MEMORIZED is not 'can see inside' — no cut");
    assert_eq!(r2, FULL_ROOF);
    println!("conditional cutaway gate: LOS through a window cuts only that house");
}

#[test]
fn no_outside_data_fails_closed_with_position_fallback() {
    // Outside, interiors lit Visible, but the snapshot carries
    // no outside[] arrays at all: visibility cannot be judged
    // per building, so nothing is cut.
    let outside = Scenario {
        player: [0, 0, 0],
        house1_vis: InteriorVis::Visible,
        house2_vis: InteriorVis::Visible,
        with_outside: false,
    };
    let (r1, r2, _, _) = run(&outside);
    assert_eq!(r1, FULL_ROOF, "no outside data: fail closed (house 1)");
    assert_eq!(r2, FULL_ROOF, "no outside data: fail closed (house 2)");

    // Inside house 1 with no outside data: the position
    // fallback cuts the roof component over the player's own
    // column — and only that component.
    let inside = Scenario {
        player: [5, 5, 0],
        house1_vis: InteriorVis::Visible,
        house2_vis: InteriorVis::Visible,
        with_outside: false,
    };
    let (r1, r2, _, _) = run(&inside);
    assert_eq!(r1, 0, "no outside data: player under house 1's roof cuts that roof");
    assert_eq!(r2, FULL_ROOF, "no outside data: house 2's separate roof component stays");
    println!("conditional cutaway gate: no-data fail-closed + position fallback");
}

#[test]
fn rt_world_agrees_with_the_raster_filtered_map() {
    // The RT path builds its world from the same WireScene
    // through `world_from_wire`; its roof cells must match the
    // raster filtered map's roof blocks house by house.
    for sc in [
        Scenario { player: [0, 0, 0], house1_vis: InteriorVis::Hidden, house2_vis: InteriorVis::Hidden, with_outside: true },
        Scenario { player: [5, 5, 0], house1_vis: InteriorVis::Visible, house2_vis: InteriorVis::Hidden, with_outside: true },
        Scenario { player: [5, 2, 0], house1_vis: InteriorVis::Hidden, house2_vis: InteriorVis::Hidden, with_outside: true },
        Scenario { player: [0, 0, 0], house1_vis: InteriorVis::Memorized, house2_vis: InteriorVis::Hidden, with_outside: true },
    ] {
        let defs = honest_defs();
        let snap = snapshot(&sc);
        let wire = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), None);
        let visible = CutawayMode::HideAbove(0).visible_levels(sc.player[2] + 1);
        let (r1, r2, _, _) = run(&sc);
        let world = engine::rt::world_from_wire(&visible, &wire, None);
        // Roof slab block-z: game z +1 with window min z -1 is
        // level index 2, base block 2 * 3 = 6 (WorldScale
        // default, 3 blocks per level); the roof stamps its
        // level's bottom slab there.
        let h1 = world.get([5, 5, 6]).map(|c| c.material_id);
        let h2 = world.get([17, 5, 6]).map(|c| c.material_id);
        assert_eq!(
            h1.is_some(),
            r1 == FULL_ROOF,
            "RT house 1 roof presence must match the raster map (raster {r1})"
        );
        assert_eq!(
            h2.is_some(),
            r2 == FULL_ROOF,
            "RT house 2 roof presence must match the raster map (raster {r2})"
        );
        if r1 == FULL_ROOF {
            assert_eq!(h1, Some(TER_ROOF_SHINGLE), "RT house 1 roof material");
        }
        if r2 == FULL_ROOF {
            assert_eq!(h2, Some(TER_ROOF_SHINGLE), "RT house 2 roof material");
        }
    }
    println!("conditional cutaway gate: RT world agrees with raster map");
}

#[test]
fn interior_helper_covers_the_floor_ring() {
    // Guard the gate's own fixture maths: 4x4 floor per house.
    assert_eq!(interior(&HOUSE1).len(), 16);
    assert_eq!(interior(&HOUSE2).len(), 16);
}

/// Part B: the same three verdicts on a REAL sim snapshot —
/// the registry defs and the sim's own snapshot of the
/// roofed-house scene. This is the regression test for the
/// defect the 2026-11-30 sign-off captures exposed: on real
/// def-id data the first build's grid-visibility trigger
/// never fired (its `occluding` flag is a fake-id predicate,
/// and the sim's seen grid is posture-invariant), so the
/// window scenario kept its roof. Sight here is LOS over the
/// real defs' transparency flags.
#[test]
fn sim_snapshot_three_postures() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let registry = sim::DefRegistry::load(&root.join("tools/sim-defs/generated/defs.json"))
        .expect("registry loads (run tools/sim-defs/gen_defs.py)");
    let defs = registry.tiledefs();
    let roof_id = defs
        .defs
        .as_ref()
        .unwrap()
        .iter()
        .find(|d| d.string_id.as_deref() == Some("t_shingle_flat_roof"))
        .map(|d| d.id)
        .expect("roof def exists");
    for (player, want_cuts) in [
        ([11, 11, 0], 0usize), // outside, no sight line in
        ([5, 2, 0], 36usize),  // outside, at the north window
        ([5, 5, 0], 36usize),  // inside
    ] {
        let scene = sim::Scene::parse(&scene_text(player)).expect("scene parses");
        let mut world = sim::World::from_scene(&registry, &scene).expect("world builds");
        let snapshot = world.snapshot(&registry);
        let wire = WireScene::from_wire(&defs, &snapshot, &palette_resolver(&defs), None);
        assert_eq!(
            wire.roof_cuts.len(),
            want_cuts,
            "player at {player:?}: derived roof-cut columns"
        );
        let visible = CutawayMode::HideAbove(0).visible_levels(1);
        let map = wire.filtered_wire_map(&visible);
        let roof_left = count_id_in(&map, roof_id, &HOUSE1, &HOUSE_Y);
        assert_eq!(
            roof_left,
            FULL_ROOF - want_cuts,
            "player at {player:?}: roof blocks left after the filtered map"
        );
    }
    println!("conditional cutaway gate: real sim snapshot, three postures 0/36/36");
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
