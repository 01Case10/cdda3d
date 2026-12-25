//! Wall cutaway gate — Joey's decisions 2026-12-24, D1–D7 all A:
//! camera-relative foreground walls stub to 1 block, room
//! segmentation (PZ shape), inside-or-adjacent-peek, own floor,
//! toggle default on. Pure derivation cases plus wire-level
//! integration and the slice-0 masking classes.

use std::collections::HashSet;

use engine::cutaway::{eye_dir_for_yaw, eye_dir_hysteresis, wall_cut_columns, WallCutInputs};
use engine::wire::{billboard_entities, palette_resolver, WireScene};
use proto::samples::*;

/// Build inputs from ASCII rows: `#` opaque boundary wall,
/// `D` opaque boundary door, `W` transparent boundary window,
/// `d` transparent boundary open door, `.` enclosed floor,
/// ` ` outside. Player/seen supplied separately.
fn inputs(rows: &[&str], player: [i32; 3], seen: &[[i32; 2]]) -> WallCutInputs {
    let mut enclosed = HashSet::new();
    let mut boundary = HashSet::new();
    let mut opaque = HashSet::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            let xy = [x as i32, y as i32];
            match c {
                '#' | 'D' => {
                    enclosed.insert(xy);
                    boundary.insert(xy);
                    opaque.insert(xy);
                }
                'W' | 'd' => {
                    enclosed.insert(xy);
                    boundary.insert(xy);
                }
                '.' => {
                    enclosed.insert(xy);
                }
                _ => {}
            }
        }
    }
    WallCutInputs {
        enclosed,
        boundary,
        opaque,
        seen_interior: seen.iter().copied().collect(),
        player,
    }
}

const ROOM: &[&str] = &[
    "       ",
    " ##### ",
    " #...# ",
    " #...# ",
    " #...# ",
    " ##D## ",
    "       ",
];

#[test]
fn single_room_cuts_camera_runs_only() {
    // Eye NE (yaw 45 default): north + east runs cut, south +
    // west stand. No corner posts (Joey 2026-12-24, reversed
    // same day): junction corners (1,1) NW and (5,5) SE stub
    // with the run — posts read as leftover pieces of chopped
    // wall. The chopped band runs clean corner to corner.
    let inp = inputs(ROOM, [3, 3, 0], &[]);
    let cuts = wall_cut_columns(&inp, [1, -1]);
    let want: HashSet<[i32; 2]> = [
        [1, 1], [2, 1], [3, 1], [4, 1], [5, 1], // north run incl NW junction
        [5, 2], [5, 3], [5, 4], [5, 5], // east run incl SE junction
    ]
    .into_iter()
    .collect();
    assert_eq!(cuts, want);
    // Orbit 180: eye SW cuts south + west (Joey's example).
    let cuts = wall_cut_columns(&inp, [-1, 1]);
    assert!(cuts.contains(&[1, 5]) && cuts.contains(&[4, 5]));
    assert!(cuts.contains(&[1, 2]) && cuts.contains(&[1, 4]));
    assert!(!cuts.contains(&[3, 1]) && !cuts.contains(&[5, 3]));
    // Closed door and window in a cut run both cut (Joey
    // 2026-12-24: windows chop with the wall, else the run
    // looks broken); a window in a standing run stands.
    let rows = [
        "       ",
        " ##W## ",
        " #...# ",
        " #...D ",
        " W...# ",
        " ##W## ",
        "       ",
    ];
    let inp = inputs(&rows, [3, 3, 0], &[]);
    let cuts = wall_cut_columns(&inp, [1, -1]);
    assert!(cuts.contains(&[3, 1]), "window in cut run cuts: {cuts:?}");
    assert!(cuts.contains(&[5, 3]), "closed door in east run cuts");
    assert!(!cuts.contains(&[1, 4]), "west window stands (standing run)");
    assert!(!cuts.contains(&[3, 5]), "south window stands (standing run)");
}

#[test]
fn off_centre_player_still_cuts_whole_runs_corner_to_corner() {
    // Joey 2026-12-24: PZ-style whole runs. The old
    // player-diagonal plane truncated the north run's west
    // end when the player stood off-centre (tall chunk at
    // the left/back of the single-inside capture). Room-side
    // classification is player-position independent: the
    // exact cut set is the full north+east runs wherever
    // the player stands in the room.
    let rows = [
        "             ",
        " ########### ",
        " #.........# ",
        " #.........# ",
        " #.........# ",
        " ########### ",
        "             ",
    ];
    let mut want: HashSet<[i32; 2]> = (1..=11).map(|x| [x, 1]).collect();
    want.extend((2..=5).map(|y| [11, y]));
    for player in [[9, 4, 0], [3, 2, 0], [10, 4, 0], [2, 4, 0]] {
        let inp = inputs(&rows, player, &[]);
        assert_eq!(
            wall_cut_columns(&inp, [1, -1]),
            want,
            "player {player:?}: whole N+E runs, S+W stand"
        );
    }
    // South wall's exposed north (inner) face must not make
    // it cut via the depth path; same for the west wall.
    let inp = inputs(&rows, [6, 3, 0], &[]);
    let cuts = wall_cut_columns(&inp, [1, -1]);
    assert!(!cuts.contains(&[6, 5]), "south wall stands: {cuts:?}");
    assert!(!cuts.contains(&[1, 3]), "west wall stands: {cuts:?}");
}

#[test]
fn l_shaped_room_cuts_camera_sides_of_both_legs() {
    // L: wide north leg + east leg down. Eye NE: north run
    // and east runs of both legs cut; the notch's south-
    // facing segment (row 4, x1..5: wall south of the north
    // leg) and west/south standing sides stand.
    let rows = [
        "           ",
        " ######### ",
        " #.......# ",
        " #.......# ",
        " #####...# ",
        "     #...# ",
        "     ##### ",
        "           ",
    ];
    let inp = inputs(&rows, [3, 2, 0], &[]);
    let cuts = wall_cut_columns(&inp, [1, -1]);
    for xy in [[1, 1], [5, 1], [9, 1], [9, 3], [9, 5], [9, 6]] {
        assert!(cuts.contains(&xy), "camera side {xy:?} cuts: {cuts:?}");
    }
    for xy in [[3, 4], [1, 3], [7, 6], [5, 5]] {
        assert!(!cuts.contains(&xy), "standing side {xy:?} stands: {cuts:?}");
    }
}

#[test]
fn partition_between_marked_rooms_cuts_south_exterior_stands() {
    // Player in north room, LOS into south room: both
    // marked. Eye NE: partition is the south room's north
    // side, cuts; south exterior is a standing side of a
    // marked room and must not cut via depth.
    let rows = [
        "         ",
        " ####### ",
        " #.....# ",
        " #.....# ",
        " ###d### ",
        " #.....# ",
        " #.....# ",
        " ####### ",
        "         ",
    ];
    let inp = inputs(&rows, [4, 2, 0], &[[4, 6]]);
    let cuts = wall_cut_columns(&inp, [1, -1]);
    assert!(cuts.contains(&[3, 4]), "partition cuts: {cuts:?}");
    assert!(cuts.contains(&[7, 6]), "south room east side cuts: {cuts:?}");
    assert!(!cuts.contains(&[4, 7]), "south exterior stands: {cuts:?}");
    assert!(!cuts.contains(&[1, 6]), "west side stands: {cuts:?}");
}

#[test]
fn multi_room_depth_rule_cuts_through_shallow_room_only() {
    // Two rooms stacked N-S, partition at y=5 with open door.
    // Player in north room; eye from south (cardinal [0,1]):
    // partition + south exterior wall cut (marked room within
    // 3 behind the exterior wall: partition y5, floor y4..).
    let rows = [
        "         ",
        " ####### ",
        " #.....# ",
        " #.....# ",
        " #.....# ",
        " ###d### ",
        " #.....# ",
        " #.....# ",
        " ####### ",
        "         ",
    ];
    let inp = inputs(&rows, [4, 3, 0], &[]);
    let cuts = wall_cut_columns(&inp, [0, 1]);
    assert!(cuts.contains(&[2, 5]) && cuts.contains(&[6, 5]), "partition cuts: {cuts:?}");
    // Partition end tiles (1,5)/(7,5) are side-wall tiles:
    // their camera-side neighbour is opaque side wall, so
    // they have no camera-exposed face and stand by the
    // exposed-face rule — not a corner-post exemption (the
    // south exterior corners (1,8)/(7,8) DO stub).
    assert!(!cuts.contains(&[1, 5]) && !cuts.contains(&[7, 5]),
        "partition ends are side-wall tiles, no exposed face: {cuts:?}");
    assert!(cuts.contains(&[1, 8]) && cuts.contains(&[7, 8]),
        "exterior junction corners stub, no posts: {cuts:?}");
    assert!(cuts.contains(&[4, 5]), "open door in cut partition stubs with the run: {cuts:?}");
    assert!(cuts.contains(&[4, 8]), "south exterior cuts through shallow room");
    assert!(!cuts.contains(&[4, 1]), "north wall stands");
    // Deep intervening room (>3 tiles): exterior wall stands.
    let deep = [
        "         ",
        " ####### ",
        " #.....# ",
        " #.....# ",
        " ###d### ",
        " #.....# ",
        " #.....# ",
        " #.....# ",
        " #.....# ",
        " #.....# ",
        " ###W### ",
        "         ",
    ];
    let inp = inputs(&deep, [4, 3, 0], &[]);
    let cuts = wall_cut_columns(&inp, [0, 1]);
    assert!(cuts.contains(&[2, 4]), "partition still cuts");
    assert!(!cuts.contains(&[4, 10]), "deep exterior stands (PZ depth)");
    assert!(!cuts.contains(&[4, 10]) && !cuts.contains(&[3, 10]),
        "window in deep/unmarked room exterior stands: {cuts:?}");
}

#[test]
fn peek_adjacent_only_not_distance() {
    // Player south of the door, adjacent, LOS into room (seen
    // floor tile): peek qualifies.
    let inp = inputs(ROOM, [3, 6, 0], &[[3, 4]]);
    let cuts = wall_cut_columns(&inp, [1, -1]);
    assert!(cuts.contains(&[3, 1]), "adjacent peek cuts: {cuts:?}");
    // Peek stubs the peeked room's whole camera sides,
    // corner to corner, same set as standing inside.
    let want: HashSet<[i32; 2]> = [
        [1, 1], [2, 1], [3, 1], [4, 1], [5, 1],
        [5, 2], [5, 3], [5, 4], [5, 5],
    ]
    .into_iter()
    .collect();
    assert_eq!(cuts, want, "peek whole-run set");
    // Same sight set from far away: no wall cut (D3).
    let inp = inputs(ROOM, [3, 12, 0], &[[3, 4]]);
    assert!(wall_cut_columns(&inp, [1, -1]).is_empty());
    // Adjacent but no sight into the room: no cut.
    let inp = inputs(ROOM, [3, 6, 0], &[]);
    assert!(wall_cut_columns(&inp, [1, -1]).is_empty());
    // Player inside a different building: this one stands.
    let inp = inputs(ROOM, [20, 20, 0], &[]);
    assert!(wall_cut_columns(&inp, [1, -1]).is_empty());
}

#[test]
fn eye_dir_quadrants_and_hysteresis() {
    assert_eq!(eye_dir_for_yaw(45.0), [1, -1], "yaw45 eye NE");
    assert_eq!(eye_dir_for_yaw(225.0), [-1, 1], "yaw225 eye SW");
    assert_eq!(eye_dir_for_yaw(0.0), [0, -1], "yaw0 eye north");
    assert_eq!(eye_dir_for_yaw(90.0), [1, 0], "yaw90 eye east");
    // Hysteresis: prev NE, yaw just past 90 boundary keeps
    // north component until 5 degrees past.
    assert_eq!(eye_dir_hysteresis(92.0, [1, -1]), [1, -1]);
    assert_eq!(eye_dir_hysteresis(96.0, [1, -1]), [1, 1]);
    assert_eq!(eye_dir_hysteresis(88.0, [1, 1]), [1, 1]);
    assert_eq!(eye_dir_hysteresis(84.0, [1, 1]), [1, -1]);
}

/// Wire integration + masking: two-house fixture shape from
/// the conditional gate, honest flags, player inside house 1.
fn honest_defs() -> proto::TileDefsT {
    let mut defs = sample_roofed_tiledefs();
    for d in defs.defs.as_mut().unwrap().iter_mut() {
        let sid = d.string_id.as_deref().unwrap_or("");
        let transparent = matches!(
            sid,
            "t_open_air" | "t_grass" | "t_floor" | "t_window" | "t_door_o"
        );
        d.flags = Some(if transparent {
            vec!["TRANSPARENT".to_string()]
        } else {
            Vec::new()
        });
    }
    defs
}

#[test]
fn wire_scene_stubs_foreground_walls_and_toggle_disables() {
    let defs = honest_defs();
    let mut snap = sample_roofed_house_snapshot();
    // Player inside the sample house (footprint 3..=8).
    let mut player = sample_player_entity();
    player.pos = Some(v3(5, 5, 0));
    snap.entities = Some(vec![player]);
    // Ensure outside[] present on z0 blocks.
    if let Some(blocks) = snap.blocks.as_mut() {
        for b in blocks.iter_mut() {
            if b.outside.is_none() {
                let z = b.origin.as_ref().map(|o| o.z).unwrap_or(0);
                let mut o = vec![true; 144];
                if z == 0 {
                    for y in 3..=8usize {
                        for x in 3..=8usize {
                            o[y * 12 + x] = false;
                        }
                    }
                }
                b.outside = Some(o);
            }
        }
    }
    let wire = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), None);
    let cuts = wire.wall_cuts([1, -1], true);
    assert!(!cuts.is_empty(), "foreground walls derived");
    assert!(wire.wall_cuts([1, -1], false).is_empty(), "toggle off = no cuts");
    let visible = engine::cutaway::CutawayMode::HideAbove(0).visible_levels(1);
    let on = wire.filtered_wire_map_eye(&visible, [1, -1], true);
    let off = wire.filtered_wire_map_eye(&visible, [1, -1], false);
    let count = |m: &mesher::chunk::ChunkMap| -> usize {
        m.chunks
            .values()
            .map(|c| c.grid.count_non_air())
            .sum()
    };
    assert!(count(&on) < count(&off), "stub removes upper wall blocks");
    // Stub keeps exactly the bottom block of a cut column:
    // north wall tile (4,3) at game z0; window min z from snap.
    let min_z = wire.min_game_z;
    let base = (0 - min_z) * 3;
    let col = |m: &mesher::chunk::ChunkMap, x: i32, y: i32| -> Vec<bool> {
        (0..3)
            .map(|i| {
                m.chunks.values().any(|c| {
                    let lx = x - c.coord[0] * 12;
                    let ly = y - c.coord[1] * 12;
                    lx >= 0 && ly >= 0 && lx < 12 && ly < 12
                        && !c.grid.get(lx, ly, base + i).is_air()
                })
            })
            .collect()
    };
    if cuts.contains(&[4, 3]) {
        assert_eq!(col(&on, 4, 3), vec![true, false, false], "1-block stub");
        assert_eq!(col(&off, 4, 3), vec![true, true, true], "toggle off full wall");
    }
}

#[test]
fn masking_unseen_entity_culled_by_seen_grid() {
    // Slice 0: a creature on an unseen tile never reaches
    // billboards when the snapshot carries seen data.
    let mut snap = sample_roofed_house_snapshot();
    let mut player = sample_player_entity();
    player.pos = Some(v3(5, 5, 0));
    let mut zombie = sample_player_entity();
    zombie.id = 99;
    zombie.sprite_id = Some("mon_zombie".to_string());
    zombie.pos = Some(v3(6, 6, 0));
    snap.entities = Some(vec![player, zombie]);
    if let Some(blocks) = snap.blocks.as_mut() {
        for b in blocks.iter_mut() {
            let z = b.origin.as_ref().map(|o| o.z).unwrap_or(0);
            if z == 0 {
                let mut seen = vec![0u8; 144];
                seen[5 * 12 + 5] = 255;
                b.seen = Some(seen);
            }
        }
    }
    let ents = billboard_entities(&snap);
    assert_eq!(ents.len(), 1, "only the seen player survives: {ents:?}");
    assert_eq!(ents[0].sprite_id, "player_male");
}

#[test]
fn masking_blank_terrain_dropped_by_bake() {
    // Slice 0: geometry on a BLANK (never-seen) tile does
    // not survive the lighting bake both renderers seat —
    // cutting a wall in front of an unseen room reveals
    // nothing of its terrain/furniture.
    let scale = mesher::scale::WorldScale::default();
    let mut map = mesher::chunk::ChunkMap::new(scale);
    map.add_chunk([0, 0], 1);
    let block = mesher::block::block_for_tile(1);
    map.set_global_block(5, 5, 0, block);
    map.set_global_block(6, 5, 0, block);
    let mut grid = lighting::LightGrid::filled(
        [0, 0, 0],
        [12, 12, 1],
        lighting::TileLight::new(proto::LitLevel::LIT, 255),
    );
    grid.set(
        5,
        5,
        0,
        lighting::TileLight::new(proto::LitLevel::BLANK, 0),
    );
    let baked = lighting::bake_chunk_map(&map, &grid, lighting::Environment::neutral());
    let chunk = &baked.chunks[&[0, 0]];
    assert!(chunk.grid.get(5, 5, 0).is_air(), "BLANK tile dropped");
    assert!(!chunk.grid.get(6, 5, 0).is_air(), "seen tile kept");
}
