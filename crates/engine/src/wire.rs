//! Wire-fed scene source (Phase 11 follow-up, Lane A): a world
//! built from the two messages a game server sends at connect
//! — `TileDefs` + `Snapshot` — carried as a renderable scene
//! source for `frame::render_frame` / `capture::run_capture`.
//!
//! Before this module, every public capture/render entry took
//! `CaptureArgs::snapshot` as a fixture *name* ("stub-house" /
//! "sample-scene"), so a world that arrived over the wire could
//! be ingested (`snapshot_world::build_snapshot_world`, the
//! client session's world build) but never seated into the
//! frame loop: no pixel captures of wire data, and no windowed
//! session against a live server. `WireScene` is that seating:
//! the caller builds the block world once (choosing the block
//! resolver — the gates use a canonical palette, the client
//! session the production resolver (the defs' CDDA semantic
//! colours, Lane J; Lane G's hash palette as fallback), a
//! real desktop run the voxelizer materials) and hands the
//! built map to the frame;
//! both renderer paths consume it through the same filtered-map
//! preparation the fixtures use.
//!
//! Live state: a session folds each accepted `Delta` into its
//! stored `Snapshot` with [`apply_delta_to_snapshot`] and
//! rebuilds the `WireScene`, so the seated world is the
//! delta-fed state, not just the connect-time snapshot.
//!
//! GI companions (Lane H): a scene built by the live session
//! (`client::LiveWorld::wire_scene`) also carries the wire
//! environment sample and the lighting scene derived from the
//! same snapshot, so a consumer (the windowed app, a live
//! capture) seats Phase 10 sky + GI from the wire data itself.
//! [`WireScene::from_wire`] leaves both `None` — it stays the
//! pure world build the parity gates pin.

use std::sync::Arc;

use billboard::instance::FakeEntity;
use mesher::block::{Block, Pass};
use mesher::chunk::ChunkMap;
use mesher::scale::WorldScale;

use crate::snapshot_world::build_snapshot_world;

/// Convert one wire `Entity` to the billboard mirror type,
/// field for field — the ONE conversion every entity takes,
/// the player included. The avatar is not special-cased: the
/// real adapter emits it first with sprite_id `"player_male"`
/// (or `"player_female"`), and
/// it renders as a sprite on a billboard exactly like an enemy
/// (base sprite + overlays in game order, facing flip, blob
/// shadow). Before this conversion lived here, it existed only
/// as a copy inside the sim-creature gate, so the live loop
/// never seated ANY wire entity — and the player, whose sprite
/// the fixture atlas also lacked, could not have rendered even
/// through the fixture crowds.
pub fn wire_entity_to_billboard(e: &proto::EntityT) -> FakeEntity {
    let p = e.pos.as_ref();
    FakeEntity {
        id: e.id,
        sprite_id: e.sprite_id.clone().unwrap_or_default(),
        pos: [p.map_or(0, |p| p.x), p.map_or(0, |p| p.y), p.map_or(0, |p| p.z)],
        facing: match e.facing {
            proto::Facing::LEFT => billboard::composite::Facing::Left,
            proto::Facing::RIGHT => billboard::composite::Facing::Right,
            _ => billboard::composite::Facing::None,
        },
        overlays: e.overlays.clone().unwrap_or_default(),
        hp_frac: e.hp_frac,
        flags: e.flags,
        under_roof: false,
        bob_phase: e.id as f32 * 0.7,
        last_hit_s: -100.0,
        lift: 0.0,
        held_glow: None,
    }
}

/// Every entity of a snapshot as billboard mirrors, in wire
/// order (the avatar first, per the adapter's convention).
///
/// Slice 4 (E1): culled before compositing — an entity the
/// game cannot see, or beyond the 60-tile view distance
/// (Euclidean, the sim's `MAX_VIEW_DISTANCE` rule), never
/// reaches the pack/upload path. Both are render no-ops in the
/// other direction: an unseen entity is depth-occluded or
/// out of range in the render either way, so the cull changes
/// cost, not pixels. A snapshot carrying no `seen` data at all
/// (fixtures, pre-visibility exports) keeps everything — the
/// cull fails open, never fails closed. Entities without a
/// position cannot be judged and are kept.
pub fn billboard_entities(snapshot: &proto::SnapshotT) -> Vec<FakeEntity> {
    let entities = match &snapshot.entities {
        Some(es) => es,
        None => return Vec::new(),
    };
    let seen = seen_tiles(snapshot);
    let player = entities.iter().find_map(|e| {
        let sprite = e.sprite_id.as_deref()?;
        if !matches!(sprite, "player_male" | "player_female") {
            return None;
        }
        let p = e.pos.as_ref()?;
        Some([p.x, p.y, p.z])
    });
    entities
        .iter()
        .filter(|e| {
            let Some(p) = &e.pos else {
                return true;
            };
            let pos = [p.x, p.y, p.z];
            if let Some(seen) = &seen {
                if !seen.contains(&pos) {
                    return false;
                }
            }
            if let Some(pp) = player {
                let d = ((pos[0] - pp[0]) as f64).powi(2)
                    + ((pos[1] - pp[1]) as f64).powi(2)
                    + ((pos[2] - pp[2]) as f64).powi(2);
                if d.sqrt() > 60.0 {
                    return false;
                }
            }
            true
        })
        .map(wire_entity_to_billboard)
        .collect()
}

/// The snapshot's currently-seen tiles, from the LIVE blocks'
/// `seen` arrays (12x12 per block; 0 = never seen). `None`
/// when no live block carries a `seen` array at all — the
/// fail-open case. Memory blocks are excluded: a memorized
/// tile is not currently visible, and CDDA does not draw
/// creatures on memorized-only tiles.
///
/// Black-unseen audit (2026-12-24): `seen > 0` alone is not
/// visibility. A tile whose lit level is BLANK (Hidden) or
/// MEMORIZED must not carry an entity even if a stale seen
/// byte survives — the entity would leak over the black /
/// memorized tile. When a block carries a `lit` array, only
/// Visible lit levels count as seen here.
fn seen_tiles(snapshot: &proto::SnapshotT) -> Option<std::collections::HashSet<[i32; 3]>> {
    let blocks = snapshot.blocks.as_ref()?;
    let mut any_seen_array = false;
    let mut seen = std::collections::HashSet::new();
    for b in blocks {
        let Some(flags) = &b.seen else {
            continue;
        };
        any_seen_array = true;
        let o = b
            .origin
            .as_ref()
            .map(|v| [v.x, v.y, v.z])
            .unwrap_or([0, 0, 0]);
        for ly in 0..12i32 {
            for lx in 0..12i32 {
                let i = (ly * 12 + lx) as usize;
                if flags.get(i).copied().unwrap_or(0) == 0 {
                    continue;
                }
                if let Some(lit) = &b.lit {
                    let level = lit.get(i).copied().unwrap_or(proto::LitLevel::BLANK);
                    if lighting::visibility_of(level, 1) != lighting::Visibility::Visible {
                        continue;
                    }
                }
                seen.insert([o[0] + lx, o[1] + ly, o[2]]);
            }
        }
    }
    if any_seen_array {
        Some(seen)
    } else {
        None
    }
}

/// Derive the conditional cutaway for one snapshot (Joey's
/// rule, 2026-11-30): which buildings' roofs are cut, and the
/// player z they were judged at.
///
/// With `outside[]` data on any live block (the sim always
/// emits it; pre-10.1 fixture snapshots may not), the judgment
/// is the game's own data, in two parts: buildings and
/// player-inside from the snapshot's lit/seen/outside grid
/// ([`crate::cutaway::roof_cut_columns`], D4=A), and the
/// sight set by player line-of-sight over the defs'
/// transparency flags (option A, Joey 2026-11-30 — the
/// grid's own `seen` cannot carry the distinction on real
/// snapshots; see `roof_cut_columns`' doc). `defs == None`
/// (the from_map-only stub scenes) skips the sight set:
/// membership and the fallback still apply.
///
/// Without `outside[]` data the per-building judgment cannot
/// be made, so the derivation FAILS CLOSED — no sight cuts at
/// all — with one position fallback: if the player's own
/// column carries geometry at the roof level (they are
/// standing under a roof), the 4-connected component of
/// roof-level columns containing their column is cut. That
/// component is the roof they are under, nothing more.
fn derive_roof_cuts(
    map: &ChunkMap,
    min_game_z: i32,
    snapshot: &proto::SnapshotT,
    entities: &[FakeEntity],
    defs: Option<&proto::TileDefsT>,
) -> (std::collections::HashSet<[i32; 2]>, Option<i32>) {
    use std::collections::{HashSet, VecDeque};
    let Some(player) = entities
        .iter()
        .find(|e| e.sprite_id == "player_male" || e.sprite_id == "player_female")
    else {
        return (HashSet::new(), None);
    };
    let player_pos = player.pos;
    let pz = player_pos[2];
    let outside_present = snapshot
        .blocks
        .as_ref()
        .map(|bs| bs.iter().any(|b| b.outside.is_some()))
        .unwrap_or(false);
    if outside_present {
        let grid = lighting::proto_adapter::grid_from_snapshot(snapshot);
        let seen = match defs {
            Some(defs) => los_seen_interior(snapshot, defs, &grid, player_pos),
            None => HashSet::new(),
        };
        return (
            crate::cutaway::roof_cut_columns(&grid, player_pos, &seen),
            Some(pz),
        );
    }
    // Fail-closed fallback: the connected roof-level component
    // over the player's own column, if they stand under one.
    let scale = WorldScale::default();
    let per = scale.blocks_per_z_level as i32;
    let base = (pz + 1 - min_game_z) * per;
    let mut roofed: HashSet<[i32; 2]> = HashSet::new();
    for chunk in map.chunks.values() {
        for y in 0..chunk.grid.size[1] as i32 {
            for x in 0..chunk.grid.size[0] as i32 {
                let occupied = (base..base + per).any(|bz| !chunk.grid.get(x, y, bz).is_air());
                if occupied {
                    roofed.insert([
                        chunk.coord[0] * mesher::chunk::CHUNK_W as i32 + x,
                        chunk.coord[1] * mesher::chunk::CHUNK_H as i32 + y,
                    ]);
                }
            }
        }
    }
    let start = [player_pos[0], player_pos[1]];
    if !roofed.contains(&start) {
        return (HashSet::new(), Some(pz));
    }
    let mut comp = HashSet::new();
    let mut queue = VecDeque::from([start]);
    comp.insert(start);
    while let Some(xy) = queue.pop_front() {
        for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            let n = [xy[0] + d[0], xy[1] + d[1]];
            if roofed.contains(&n) && comp.insert(n) {
                queue.push_back(n);
            }
        }
    }
    (comp, Some(pz))
}

/// One terrain def's wall-boundary verdict (wall cutaway,
/// 2026-12-24): wall/door/window terrain — flags
/// WALL/DOOR/WINDOW, an `open_result` (closed door), or the
/// WALL connect group (door frames, bars, glass walls;
/// verified against the real registry defs: t_wall/t_door_c/
/// t_door_o/t_window/t_door_frame all carry it). Furniture
/// is never boundary (D5), so this reads terrain defs only.
fn def_wall_boundary(defs: &proto::TileDefsT, id: u32) -> bool {
    if id == 0 {
        return false;
    }
    let Some(d) = defs
        .defs
        .as_ref()
        .and_then(|v| v.iter().find(|d| d.id == id))
    else {
        return false;
    };
    if d.open_result.is_some() {
        return true;
    }
    if d.flags.as_ref().is_some_and(|f| {
        f.iter()
            .any(|x| matches!(x.as_str(), "WALL" | "DOOR" | "WINDOW"))
    }) {
        return true;
    }
    let names = defs.connect_groups.as_ref();
    d.connect_groups.as_ref().is_some_and(|gs| {
        gs.iter().any(|g| {
            names
                .and_then(|n| n.get(*g as usize))
                .is_some_and(|n| n.eq_ignore_ascii_case("wall"))
        })
    })
}

/// Derive the wall-cutaway inputs for one snapshot (Joey,
/// 2026-12-24): enclosed/boundary/opaque/seen sets at the
/// player's z. `None` — fail closed, no wall cut — when
/// there is no player, no `outside[]` data, or no defs
/// (from_map-only scenes: boundary cannot be judged).
fn derive_wall_inputs(
    snapshot: &proto::SnapshotT,
    entities: &[FakeEntity],
    defs: Option<&proto::TileDefsT>,
) -> Option<crate::cutaway::WallCutInputs> {
    use std::collections::HashSet;
    let defs = defs?;
    let player = entities
        .iter()
        .find(|e| e.sprite_id == "player_male" || e.sprite_id == "player_female")?;
    let player_pos = player.pos;
    let pz = player_pos[2];
    let outside_present = snapshot
        .blocks
        .as_ref()
        .map(|bs| bs.iter().any(|b| b.outside.is_some()))
        .unwrap_or(false);
    if !outside_present {
        return None;
    }
    let grid = lighting::proto_adapter::grid_from_snapshot(snapshot);
    let mut enclosed = HashSet::new();
    for (pos, t) in grid.iter_tiles() {
        if pos[2] == pz && !t.outside {
            enclosed.insert([pos[0], pos[1]]);
        }
    }
    let mut boundary = HashSet::new();
    let mut opaque = HashSet::new();
    if let Some(blocks) = snapshot.blocks.as_ref() {
        for b in blocks.iter() {
            let Some(origin) = b.origin.as_ref() else {
                continue;
            };
            if origin.z != pz {
                continue;
            }
            let Some(terrain) = b.terrain.as_ref() else {
                continue;
            };
            for y in 0..proto::samples::SUBMAP {
                for x in 0..proto::samples::SUBMAP {
                    let xy = [origin.x + x as i32, origin.y + y as i32];
                    if !enclosed.contains(&xy) {
                        continue;
                    }
                    let id = terrain[proto::samples::idx(x, y)];
                    if def_wall_boundary(defs, id) {
                        boundary.insert(xy);
                        if !def_transparent(defs, id) {
                            opaque.insert(xy);
                        }
                    }
                }
            }
        }
    }
    Some(crate::cutaway::WallCutInputs {
        enclosed,
        boundary,
        opaque,
        seen_interior: los_seen_interior(snapshot, defs, &grid, player_pos),
        player: player_pos,
    })
}

/// One def's sight transparency, by the game's own rule
/// (mapdata `set_flag`, mirrored from the sim's visibility):
/// transparent iff its flags carry TRANSPARENT or
/// TRANSLUCENT. Id 0 is "no layer" and transparent; an
/// unknown def or one without flag data is opaque (fail
/// closed).
fn def_transparent(defs: &proto::TileDefsT, id: u32) -> bool {
    if id == 0 {
        return true;
    }
    match defs
        .defs
        .as_ref()
        .and_then(|v| v.iter().find(|d| d.id == id))
    {
        Some(d) => d
            .flags
            .as_ref()
            .map(|f| f.iter().any(|x| x == "TRANSPARENT" || x == "TRANSLUCENT"))
            .unwrap_or(false),
        None => false,
    }
}

/// The sight set for the conditional cutaway (option A):
/// every enclosed tile at the player's z that a straight
/// line from the player's tile reaches without crossing an
/// opaque tile — i.e. the player can see that tile, through
/// windows, open doors, or missing wall sections. Per-tile
/// transparency is terrain && furniture by
/// [`def_transparent`], read from the snapshot's own blocks
/// at the player's z; a tile the snapshot does not cover is
/// opaque (fail closed).
fn los_seen_interior(
    snapshot: &proto::SnapshotT,
    defs: &proto::TileDefsT,
    grid: &lighting::LightGrid,
    player: [i32; 3],
) -> std::collections::HashSet<[i32; 2]> {
    use std::collections::{HashMap, HashSet};
    let pz = player[2];
    let mut transparency: HashMap<[i32; 2], bool> = HashMap::new();
    if let Some(blocks) = snapshot.blocks.as_ref() {
        for b in blocks.iter() {
            let Some(origin) = b.origin.as_ref() else {
                continue;
            };
            if origin.z != pz {
                continue;
            }
            let (Some(terrain), Some(furniture)) = (b.terrain.as_ref(), b.furniture.as_ref())
            else {
                continue;
            };
            for y in 0..proto::samples::SUBMAP {
                for x in 0..proto::samples::SUBMAP {
                    let i = proto::samples::idx(x, y);
                    let t = def_transparent(defs, terrain[i])
                        && def_transparent(defs, furniture[i]);
                    transparency.insert([origin.x + x as i32, origin.y + y as i32], t);
                }
            }
        }
    }
    let from = [player[0], player[1]];
    let mut seen = HashSet::new();
    for (pos, t) in grid.iter_tiles() {
        if pos[2] != pz || t.outside {
            continue;
        }
        let xy = [pos[0], pos[1]];
        if xy != from && los_clear(&transparency, from, xy) {
            seen.insert(xy);
        }
    }
    seen
}

/// Straight-line sight between tile centres (2D, one z):
/// every tile the segment crosses strictly between `from`
/// and `to` must be transparent in `transparency` (a missing
/// tile is opaque). Grid DDA (Amanatides–Woo); when the
/// segment passes exactly through a tile corner, BOTH side
/// tiles count as crossed — a diagonal peek through a wall
/// corner does not leak.
fn los_clear(
    transparency: &std::collections::HashMap<[i32; 2], bool>,
    from: [i32; 2],
    to: [i32; 2],
) -> bool {
    if from == to {
        return true;
    }
    let transparent = |xy: [i32; 2]| transparency.get(&xy).copied().unwrap_or(false);
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let step_x = dx.signum();
    let step_y = dy.signum();
    let t_delta_x = if dx != 0 {
        1.0 / (dx as f64).abs()
    } else {
        f64::INFINITY
    };
    let t_delta_y = if dy != 0 {
        1.0 / (dy as f64).abs()
    } else {
        f64::INFINITY
    };
    // Centres: the first boundary on each axis is half a tile
    // along the segment.
    let mut t_max_x = t_delta_x * 0.5;
    let mut t_max_y = t_delta_y * 0.5;
    let mut cur = from;
    loop {
        if t_max_x.is_finite() && (t_max_x - t_max_y).abs() < 1e-9 {
            // Corner crossing: both side tiles are crossed.
            for tile in [
                [cur[0] + step_x, cur[1]],
                [cur[0], cur[1] + step_y],
            ] {
                if tile != to && !transparent(tile) {
                    return false;
                }
            }
            cur = [cur[0] + step_x, cur[1] + step_y];
            t_max_x += t_delta_x;
            t_max_y += t_delta_y;
        } else if t_max_x < t_max_y {
            cur = [cur[0] + step_x, cur[1]];
            t_max_x += t_delta_x;
        } else {
            cur = [cur[0], cur[1] + step_y];
            t_max_y += t_delta_y;
        }
        if cur == to {
            return true;
        }
        if !transparent(cur) {
            return false;
        }
    }
}

/// A built wire world: the block map derived from a
/// `TileDefs` + `Snapshot` pair (at the frame path's default
/// world scale — every scene source in the frame loop is), and
/// the snapshot window's minimum game z (chunk level 0's game
/// z, the offset the lighting bake and the cutaway key off).
///
/// The map is shared (`Arc`): `CaptureArgs` is cloned per
/// frame in the windowed loop, and rebuilding wire columns per
/// frame would be waste. Rebuild on state change instead —
/// a session publishes a fresh `WireScene` per applied flush.
/// One live field on one tile, derived from the snapshot's
/// sparse `fields` lists with the def string id resolved
/// (live fields, 2026-12-26): the frame's field-volume pass
/// seats these through `fxwire::placed_wire_fields`. Only
/// currently-visible tiles derive (the `seen_tiles` rule:
/// BLANK/MEMORIZED tiles carry no field volume, exactly as
/// they carry no entity); a snapshot with no seen data at
/// all fails open, as entities do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireField {
    /// Game tile (x east, y south, z-level).
    pub tile: [i32; 3],
    /// Field def string id (`fd_fire`, `fd_smoke`, ...).
    pub field_id: String,
    pub intensity: u8,
}

/// Derive the snapshot's live fields: every sparse
/// `FieldOnTile` entry on a visible tile, def id resolved
/// through `defs`. Entries whose type id has no def, or
/// intensity 0, are dropped. Order is block/entry order
/// (the frame sorts back-to-front for compositing).
pub fn wire_fields(defs: &proto::TileDefsT, snapshot: &proto::SnapshotT) -> Vec<WireField> {
    let Some(blocks) = &snapshot.blocks else {
        return Vec::new();
    };
    // Def ids are PER-KIND indices: field type 7 is the 7th
    // field def, not def id 7 overall (an unfiltered map
    // resolved fd_fire to a solar-panel terrain def in the
    // first connect capture). Filter to Field kind.
    let id_of: std::collections::HashMap<u32, &str> = defs
        .defs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|d| d.kind == proto::TileKind::Field)
        .filter_map(|d| d.string_id.as_deref().map(|sid| (d.id, sid)))
        .collect();
    let seen = seen_tiles(snapshot);
    let mut out = Vec::new();
    for b in blocks {
        let Some(fields) = &b.fields else { continue };
        let o = b
            .origin
            .as_ref()
            .map(|v| [v.x, v.y, v.z])
            .unwrap_or([0, 0, 0]);
        for f in fields {
            if f.intensity == 0 {
                continue;
            }
            let idx = f.tile_index as i32;
            if !(0..144).contains(&idx) {
                continue;
            }
            let tile = [o[0] + idx % 12, o[1] + idx / 12, o[2]];
            if let Some(seen) = &seen {
                if !seen.contains(&tile) {
                    continue;
                }
            }
            let Some(sid) = id_of.get(&f.type_) else {
                continue;
            };
            out.push(WireField {
                tile,
                field_id: sid.to_string(),
                intensity: f.intensity,
            });
        }
    }
    out
}

/// Derive the snapshot's ground-item piles (first-person plan
/// Phase 4 item 4): one [`billboard::instance::FakeItemTiles`]
/// per submap block that carries a visible uppermost item,
/// sprite id = the item def's string id (the atlas resolves it
/// through `tile_sprites`, exactly as creature ids resolve;
/// `flashlight_on` resolves via the atlas `_on` fallback).
/// Only currently-visible tiles derive (the `seen_tiles` rule:
/// BLANK/MEMORIZED tiles carry no pile, exactly as they carry
/// no entity or field volume — unseen loot must not leak);
/// a snapshot with no seen data at all fails open, as entities
/// do. Item def ids are PER-KIND indices, filtered to Item
/// kind like `wire_fields` filters to Field. A tile whose top
/// item has no def, or whose count is 0, is dropped; the pile
/// still draws the uppermost item only (the wire's
/// top_item/item_count pair is lossy by design, plan \u00a76).
pub fn ground_item_tiles(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
) -> Vec<billboard::instance::FakeItemTiles> {
    let Some(blocks) = &snapshot.blocks else {
        return Vec::new();
    };
    let id_of: std::collections::HashMap<u32, &str> = defs
        .defs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|d| d.kind == proto::TileKind::Item)
        .filter_map(|d| d.string_id.as_deref().map(|sid| (d.id, sid)))
        .collect();
    if id_of.is_empty() {
        return Vec::new();
    }
    let seen = seen_tiles(snapshot);
    let mut out = Vec::new();
    for b in blocks {
        let Some(top) = &b.top_item else { continue };
        let o = b
            .origin
            .as_ref()
            .map(|v| [v.x, v.y, v.z])
            .unwrap_or([0, 0, 0]);
        let mut tiles = billboard::instance::FakeItemTiles::empty(o);
        let mut any = false;
        for (i, &def_id) in top.iter().enumerate().take(144) {
            if def_id == 0 {
                continue;
            }
            let count = b
                .item_count
                .as_ref()
                .and_then(|c| c.get(i))
                .copied()
                .unwrap_or(1);
            if count == 0 {
                continue;
            }
            let tile = [o[0] + (i % 12) as i32, o[1] + (i / 12) as i32, o[2]];
            if let Some(seen) = &seen {
                if !seen.contains(&tile) {
                    continue;
                }
            }
            let Some(sid) = id_of.get(&def_id) else {
                continue;
            };
            tiles.set(i % 12, i / 12, sid, count);
            any = true;
        }
        if any {
            out.push(tiles);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct WireScene {
    pub map: Arc<ChunkMap>,
    pub min_game_z: i32,
    /// Furniture fine models for this world (Lane G),
    /// derived from the same snapshot by
    /// [`prop_scene_for_wire`] when the caller has the
    /// voxelizer model table. `None` = the coarse-only wire
    /// world (the pre-Lane-G seating). The frame paths stamp
    /// it through the same `stamp_props_into` pipeline the
    /// fixture prop scenes take.
    pub props: Option<crate::frame::PropScene>,
    /// The wire environment sample this world was built from
    /// (Lane H): the snapshot's piggybacked
    /// `EnvironmentUpdate`, converted by the lighting proto
    /// adapter. A consumer seats its sky scene from it
    /// (`SkyScene::new` / `SkyScene::push` on newer samples).
    /// `None` = the snapshot carried no environment (or the
    /// scene was built by [`WireScene::from_wire`] directly,
    /// which leaves the companions unseated by design).
    pub environment: Option<lighting::GameEnvironment>,
    /// The lighting scene derived from the same snapshot
    /// (Lane H): the game's lit/outside grids via
    /// `LightingScene::from_snapshot`, sky exposure included.
    /// Seated into `CaptureArgs::lighting` by the live
    /// consumers, so both renderers apply the Phase 7 ceiling
    /// rule + Phase 10 GI to the wire world. `None` as for
    /// [`WireScene::environment`].
    pub lighting: Option<crate::frame::LightingScene>,
    /// Terrain material resolution for this world (Lane H):
    /// wire terrain id -> def string id, for exactly the
    /// terrain defs this snapshot presents (its terrain
    /// arrays' ids, plus each presented def's `roof_result`
    /// target — the roof blocks the builder stamps carry the
    /// roof def's wire id). The frame paths join it with a
    /// seated voxelizer material table (`CaptureArgs::textures`)
    /// to build the texture spec keyed by the map's block ids
    /// — the wire form of the fixture paths' fake-id map.
    /// Derived from `defs` alone in [`WireScene::from_wire`]
    /// (no table is consulted at build time); `None` for
    /// scenes wrapped by [`WireScene::from_map`], which has
    /// no def table. A frame path with a textures dir but no
    /// material ids renders exactly the untextured world.
    pub material_ids: Option<std::collections::HashMap<u32, String>>,
    /// The snapshot's entities as billboard mirrors (the
    /// avatar first, then creatures — wire order), converted
    /// by [`billboard_entities`]. A consumer with a sprite
    /// atlas seats them through [`WireScene::billboard_scene`]
    /// so EVERY entity — the player character included —
    /// renders as a sprite on a billboard through the one
    /// billboard pass, exactly like an enemy. Empty when the
    /// snapshot carried no entities.
    pub entities: Vec<FakeEntity>,
    /// The conditional cutaway for this world (Joey's rule,
    /// 2026-11-30, D1–D5 all A): the tile columns whose roof —
    /// the level directly above the player's z — is cut
    /// because the player is inside that building or can
    /// currently see inside it
    /// ([`crate::cutaway::roof_cut_columns`]). Derived from
    /// the snapshot in [`WireScene::from_map`] — the one
    /// constructor every wire scene takes — so every frame
    /// path (live, raster, RT, lit or unlit, props or not)
    /// applies the same set through
    /// [`WireScene::filtered_wire_map`] and no path can forget
    /// it. Recomputed per scene build, i.e. per applied flush
    /// in a live session, so the roofs follow the player
    /// crossing a threshold with no extra plumbing.
    pub roof_cuts: std::collections::HashSet<[i32; 2]>,
    /// The player z [`WireScene::roof_cuts`] was derived at
    /// (the roof level cut is `roof_cut_player_z + 1`).
    /// `None` when the snapshot carried no player entity —
    /// then no conditional cut applies.
    pub roof_cut_player_z: Option<i32>,
    /// Wall-cutaway inputs derived from the same snapshot
    /// (Joey, 2026-12-24): enclosed/boundary/opaque/seen
    /// sets at the player's z, or `None` fail-closed (no
    /// outside data / no defs / no player). The cut set
    /// itself depends on camera eye direction, so it is
    /// derived per frame in [`WireScene::wall_cuts`] — pure
    /// set work over these inputs, no snapshot re-read.
    pub wall_inputs: Option<crate::cutaway::WallCutInputs>,
    /// Voxel tree models for this world, derived from the
    /// same snapshot by [`tree_scene_for_wire`] when the
    /// caller has the voxelizer model table: one placement
    /// per TREE-flagged terrain tile. `None` = no tree models
    /// (the coarse textured column remains — which renders
    /// as a small stump-like cutout, the tree symptom of the
    /// 2026-11-25 Launch-Sim screenshot). The scene-prep wire
    /// paths stamp these on their tiles' floor slab — the
    /// surface a tree stands on, exactly as in the fixture
    /// worlds (the fill rule, 2026-11-30, stamps wire ground
    /// tiles slab-only too) — through
    /// `snapshot_world::stamp_slab_top_standing`.
    pub trees: Option<crate::frame::PropScene>,
    /// Wire ids of the roof defs TREE terrain resolves to
    /// (`t_treetop`, `t_treetop_evergreen`, ...): the column
    /// builder stamps a one-block roof slab of that id at the
    /// base of the level above every tree, and the tree
    /// stamper clears exactly that slab when the tree's fine
    /// model seats — the model IS the canopy, and the slab
    /// has no material in the pack (Ultica defines no
    /// treetop sprite), so it otherwise renders as a flat
    /// palette-colour cube hiding the canopy top
    /// (2026-12-08). Derived from `defs` in
    /// [`WireScene::from_wire`]; empty for
    /// [`WireScene::from_map`] scenes, which have no def
    /// table (their slabs stay, as a model-less tree's do).
    pub tree_roof_ids: std::collections::HashSet<u32>,
    /// Voxel shrub models for this world, derived from the
    /// same snapshot by [`shrub_scene_for_wire`] when the
    /// caller has the voxelizer model table: one placement
    /// per SHRUB-flagged terrain tile. `None` = no shrub
    /// models (the coarse 1-voxel-high textured block
    /// remains — which renders as a flat rectangle with the
    /// sprite stretched across it, the shrub symptom of the
    /// 2026-12-07 city captures). Stamped exactly like the
    /// trees, on their tiles' floor slab through
    /// `snapshot_world::stamp_slab_top_standing`.
    pub shrubs: Option<crate::frame::PropScene>,
    /// Voxel stair models for this world, derived from the
    /// same snapshot by [`stairs_scene_for_wire`] when the
    /// caller has the voxelizer model table: one placement
    /// per GOES_UP / GOES_DOWN terrain tile. `None` = no
    /// stair models (the full-level coarse column remains —
    /// which renders as a solid monolith swallowing the
    /// creature standing on the flight, the 2026-12-23
    /// multistorey spawn symptom). Stamped through
    /// `snapshot_world::stamp_level_standing`: the stepped
    /// model spans its whole level, so it seats at the
    /// level base with the coarse fill above the slab
    /// aired, unlike the slab-top tree/shrub seating.
    pub stairs: Option<crate::frame::PropScene>,
    /// Vehicle models for this world (Lane V), derived
    /// from the snapshot's vehicle list by
    /// [`vehicle_scene_for_wire`]: one model per wire
    /// vehicle, parts at their exported absolute positions,
    /// with the TileDefs VehiclePart string ids for the
    /// textured path. `None` = the snapshot carried no
    /// vehicles. The frame paths stamp it through the same
    /// `stamp_vehicles_mapped` pipeline the fixture vehicle
    /// scenes take. Unlike props/trees this derivation is
    /// NOT gated on the fine-model table: it needs only the
    /// defs (for the vpart names), and gating it on the
    /// table would re-create the invisible-car bug in any
    /// table-less session — the table only decides whether
    /// the stamped parts resolve to textured materials or
    /// render flat.
    ///
    /// ROOF RULE (Joey, 2026-11-30): the vehicle the player
    /// is in has its roof parts dropped at derivation time
    /// (see [`vehicle_scene_for_wire`]); every other
    /// vehicle keeps its roof, and stepping out re-seats
    /// the full car on the next publish.
    pub vehicles: Option<crate::frame::VehicleScene>,
    /// Whether any live block carried `outside[]` data (the
    /// game's `is_outside && !is_roofed` verdicts). The
    /// black-unseen background policy fails closed to black
    /// without it: `TileLight.outside` defaults false, so
    /// data absence is indistinguishable from sheltered
    /// through the light grid alone — the presence fact has
    /// to travel with the scene.
    pub outside_present: bool,
    /// Live fields derived from the snapshot (see
    /// [`WireField`]); empty when no visible tile carries
    /// one. Derived in [`WireScene::from_wire`] (needs the
    /// def table); `from_map` scenes carry none.
    pub fields: Vec<WireField>,
    /// Declared local light emitters from the snapshot
    /// (Addendum 11 live wiring), converted to the lighting
    /// crate's game space (east/north/up — wire y is south,
    /// negated here). Empty when the peer declared none.
    /// Consumers seat it into `CaptureArgs::live_emitters`
    /// every publish; the toggle decides transport.
    pub emitters: Vec<lighting::Emitter>,
    /// Ground-item piles derived from the snapshot (see
    /// [`ground_item_tiles`], Phase 4): one entry per submap
    /// block with a visible uppermost item. Derived in
    /// [`WireScene::from_wire`] (needs the def table);
    /// `from_map` scenes carry none. Consumers seat it into
    /// the billboard scene (`billboard_scene` / the live
    /// sync) so loot renders in orbit and first person alike.
    pub items: Vec<billboard::instance::FakeItemTiles>,
}

impl WireScene {
    /// Build from the connect-time wire pair. `block_for`
    /// resolves a terrain def id (in `defs`' per-kind id space)
    /// to the block stamped for it — the same resolver argument
    /// [`build_snapshot_world`] takes.
    ///
    /// `table` is the fine-model table: when it is given, the
    /// furniture prop scene, the tree model scene and the
    /// shrub model scene are derived from the snapshot and
    /// seated HERE, in the one constructor every wire path
    /// funnels through (2026-11-30, Joey's structural fix).
    /// Seating used to be an opt-in per call site
    /// (`with_props` / `with_trees`), and every path that
    /// forgot — the live window in 2026-11-25, the city
    /// captures, the top-sun captures — silently rendered
    /// trees as coarse columns and furniture as blocks.
    /// Passing `None` is now the explicit,
    /// visible-at-the-call-site choice to build a coarse-only
    /// scene (fixture-style tests that contrast the two paths).
    pub fn from_wire(
        defs: &proto::TileDefsT,
        snapshot: &proto::SnapshotT,
        block_for: &dyn Fn(u32) -> Block,
        table: Option<&crate::materials::MaterialTable>,
    ) -> Self {
        let map = build_snapshot_world(defs, snapshot, WorldScale::default(), block_for);
        let mut scene = Self::from_map(map, snapshot);
        // The conditional cutaway's sight set needs the defs
        // (transparency flags), which from_map does not take:
        // recompute the derivation with them. from_map-only
        // scenes (test stubs in the bin) keep the
        // membership/fallback derivation.
        let (cuts, cut_pz) = derive_roof_cuts(
            &scene.map,
            scene.min_game_z,
            snapshot,
            &scene.entities,
            Some(defs),
        );
        scene.roof_cuts = cuts;
        scene.roof_cut_player_z = cut_pz;
        scene.wall_inputs = derive_wall_inputs(snapshot, &scene.entities, Some(defs));
        scene.material_ids = Some(material_ids_for(defs, snapshot));
        // With the pack table seated, a presented terrain def
        // whose own id has no material entry textures with its
        // looks_like donor's entry (resolve_material_sid) —
        // without this the lab doors/nanofab panel render as
        // flat hash-colour blocks. Table-less scenes keep the
        // own ids (coarse-only, as before).
        if let (Some(table), Some(ids)) = (table, scene.material_ids.as_mut()) {
            let looks = looks_like_map(defs);
            // Season for seasonal-variant material fallback:
            // the snapshot's piggybacked environment carries
            // it (season_type 0 spring .. 3 winter); scenes
            // without an environment resolve spring-first
            // (see resolve_material_sid).
            let season = snapshot.environment.as_ref().map(|env| env.season);
            for sid in ids.values_mut() {
                if let Some(resolved) = resolve_material_sid(table, sid, &looks, season) {
                    *sid = resolved;
                }
            }
        }
        scene.tree_roof_ids = tree_roof_ids_for(defs);
        scene.vehicles = vehicle_scene_for_wire(defs, snapshot);
        scene.fields = wire_fields(defs, snapshot);
        scene.items = ground_item_tiles(defs, snapshot);
        // Seated-player lift (Lane V, Joey's call 2026-11-30):
        // while the player entity's tile is one of a vehicle's
        // part tiles — boarded, by the same test the roof rule
        // uses — raise their billboard so head and torso clear
        // the car's solid body blocks; on foot the sprite would
        // otherwise be swallowed by the blocks around the seat
        // with only the top of the head visible in the roof
        // opening. The lift rides the entity, so every consumer
        // of `entities` (live sync, captures, picking) sees the
        // same raised sprite that is drawn.
        if let Some(vehicles) = &scene.vehicles {
            for e in &mut scene.entities {
                if matches!(e.sprite_id.as_str(), "player_male" | "player_female")
                    && vehicles
                        .models
                        .iter()
                        .any(|m| m.parts.iter().any(|p| p.abs_pos == e.pos))
                {
                    e.lift = SEATED_PLAYER_LIFT;
                }
            }
        }
        // Stairs stand lift (2026-12-23): an entity whose
        // tile is a stair flight stands mid-flight, not on
        // the floor slab — raise its billboard to the
        // mid-step height (STAIRS_STAND_LIFT) so the sprite
        // is not swallowed by the flight's solid steps.
        // Not gated on the model table: the lift is where
        // the creature physically is, and even the
        // coarse-only column then shows head and torso
        // above it instead of nothing. The lift rides the
        // entity, like the seated-player lift above.
        let stair_tiles = terrain_tiles_with_flags(defs, snapshot, &["GOES_UP", "GOES_DOWN"]);
        if !stair_tiles.is_empty() {
            for e in &mut scene.entities {
                if stair_tiles.contains(&e.pos) && e.lift == 0.0 {
                    e.lift = STAIRS_STAND_LIFT;
                }
            }
        }
        if let Some(table) = table {
            scene.props = prop_scene_for_wire(defs, snapshot, table);
            scene.trees = tree_scene_for_wire(defs, snapshot, table);
            scene.shrubs = shrub_scene_for_wire(defs, snapshot, table);
            scene.stairs = stairs_scene_for_wire(defs, snapshot, table);
        }
        scene
    }

    /// Wrap an already-built snapshot world (built by
    /// [`build_snapshot_world`] from `snapshot` at the default
    /// scale), deriving `min_game_z` from the snapshot's block
    /// origins.
    pub fn from_map(map: ChunkMap, snapshot: &proto::SnapshotT) -> Self {
        let min_game_z = snapshot
            .blocks
            .as_ref()
            .map(|bs| {
                bs.iter()
                    .map(|b| b.origin.as_ref().map(|o| o.z).unwrap_or(0))
                    .min()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let mut entities = billboard_entities(snapshot);
        // Held-item lens glow (2026-12-26): an entity whose
        // wielded overlay depicts a lit item — a kind-2
        // (held/worn) emitter declared at its tile — carries
        // the emitter colour for the compositor's lens
        // recolour. Seated here so every consumer of
        // `entities` (live sync, captures) agrees; the
        // frame's live-emitters toggle strips it at draw
        // time when off. A carried-but-not-wielded light
        // emits spill with no depiction, as before.
        {
            let emitters = emitters_from_snapshot(snapshot);
            for e in &mut entities {
                if !e.overlays.iter().any(|o| o.contains("_wielded_")) {
                    continue;
                }
                if let Some(em) = emitters.iter().find(|em| {
                    em.kind == 2
                        && em.position[0].floor() as i32 == e.pos[0]
                        && (-em.position[1]).floor() as i32 == e.pos[1]
                        && em.position[2].floor() as i32 == e.pos[2]
                }) {
                    e.held_glow = Some(em.color_rgb);
                }
            }
        }
        let outside_present = snapshot
            .blocks
            .as_ref()
            .map(|bs| bs.iter().any(|b| b.outside.is_some()))
            .unwrap_or(false);
        let (roof_cuts, roof_cut_player_z) =
            derive_roof_cuts(&map, min_game_z, snapshot, &entities, None);
        Self {
            map: Arc::new(map),
            min_game_z,
            props: None,
            environment: None,
            lighting: None,
            material_ids: None,
            entities,
            roof_cuts,
            roof_cut_player_z,
            wall_inputs: None,
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            outside_present,
            fields: Vec::new(),
            emitters: emitters_from_snapshot(snapshot),
            items: Vec::new(),
        }
    }

    /// The move-answer facts this scene carries
    /// (fp-review fix 2): the player entity's tile and
    /// the environment sample's turn. The WASD repeat
    /// gate (`wasd::MoveReplyGate`) releases a held
    /// repeat only when one of these changes between
    /// publishes — a UI frame or light-only delta
    /// republishes the same stamp and answers nothing.
    /// Turn is `None` until companions seat an
    /// environment sample (`with_companions`); position
    /// is `None` with no player entity.
    pub fn move_stamp(&self) -> crate::wasd::MoveStamp {
        crate::wasd::MoveStamp {
            player_pos: self
                .entities
                .iter()
                .find(|e| e.sprite_id == "player_male" || e.sprite_id == "player_female")
                .map(|e| e.pos),
            turn: self.environment.as_ref().map(|env| env.turn),
        }
    }

    /// The black-unseen background policy for this scene
    /// (Joey, 2026-12-24): `Auto` from the ACTUAL player
    /// tile — never the camera target, which pans — and the
    /// game's outside verdict at that tile. No player
    /// entity, no lighting scene, or no `outside[]` data
    /// fails closed to black (logged once for the data
    /// case: the sim always emits it, so its absence is a
    /// peer/fixture gap worth one line, not a flood).
    pub fn background_policy(&self) -> lighting::BackgroundPolicy {
        let player = self
            .entities
            .iter()
            .find(|e| e.sprite_id == "player_male" || e.sprite_id == "player_female")
            .map(|e| e.pos);
        let Some(player_tile) = player else {
            return lighting::BackgroundPolicy {
                mode: lighting::BackgroundMode::Auto,
                player_tile: None,
                player_outside: false,
            };
        };
        if !self.outside_present {
            static LOGGED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!(
                    "[background] live snapshot carries no outside[] data; \
                     background fails closed to black"
                );
            }
            return lighting::BackgroundPolicy::auto(player_tile, false);
        }
        let outside = self
            .lighting
            .as_ref()
            .map(|lit| {
                lit.grid
                    .get(player_tile[0], player_tile[1], player_tile[2])
                    .outside
            })
            .unwrap_or(false);
        lighting::BackgroundPolicy::auto(player_tile, outside)
    }

    /// This scene's world under a cutaway level selection:
    /// the shared level filter plus the conditional cutaway
    /// (the scene's [`WireScene::roof_cuts`] cleared at the
    /// roof level). Both renderers' wire paths build from
    /// this one map, so they cannot disagree about which
    /// roofs are cut (the gate 2c.6 parity shape). A level
    /// selection that excludes the roof level — an explicit
    /// capture cutaway at the player's own z — keeps its
    /// global meaning untouched (D5=A).
    pub fn filtered_wire_map(&self, visible_levels: &[i32]) -> ChunkMap {
        self.filtered_wire_map_eye(visible_levels, [1, -1], true)
    }

    /// The wall columns to stub for eye direction `eye`
    /// (cardinal signs toward the camera) — empty when the
    /// toggle is off or derivation failed closed.
    pub fn wall_cuts(
        &self,
        eye: [i32; 2],
        enabled: bool,
    ) -> std::collections::HashSet<[i32; 2]> {
        if !enabled {
            return std::collections::HashSet::new();
        }
        match &self.wall_inputs {
            Some(inputs) => crate::cutaway::wall_cut_columns(inputs, eye),
            None => std::collections::HashSet::new(),
        }
    }

    /// [`WireScene::filtered_wire_map`] for a camera eye
    /// direction and toggle state (wall cutaway, 2026-12-24).
    pub fn filtered_wire_map_eye(
        &self,
        visible_levels: &[i32],
        eye: [i32; 2],
        wall_enabled: bool,
    ) -> ChunkMap {
        self.filtered_wire_map_cuts(visible_levels, eye, wall_enabled, true)
    }

    /// [`WireScene::filtered_wire_map_eye`] with the
    /// conditional roof cut itself switchable (first-person
    /// Phase 1: no cutting in FP — real roofs occlude the
    /// eye-level camera, so both cuts are off and this is
    /// exactly the level filter). Orbit passes
    /// `roof_enabled = true`, the pre-Phase-1 map.
    pub fn filtered_wire_map_cuts(
        &self,
        visible_levels: &[i32],
        eye: [i32; 2],
        wall_enabled: bool,
        roof_enabled: bool,
    ) -> ChunkMap {
        if !roof_enabled && !wall_enabled {
            return crate::world::filtered_map(&self.map, self.min_game_z, visible_levels);
        }
        let no_cuts = std::collections::HashSet::new();
        match self.roof_cut_player_z {
            Some(pz) => crate::world::filtered_map_with_cuts(
                &self.map,
                self.min_game_z,
                visible_levels,
                if roof_enabled { &self.roof_cuts } else { &no_cuts },
                pz + 1,
                &self.wall_cuts(eye, wall_enabled),
                pz,
            ),
            None => crate::world::filtered_map(&self.map, self.min_game_z, visible_levels),
        }
    }

    /// Block-granular occupancy for the first-person centre
    /// pick (Phase 4): is the single world block at tile
    /// `(x, y)` and block row `block_row` (0 = the base block
    /// of game level `min_game_z`, 3 rows per level) non-air
    /// in the wire map? The LookAround pick's tile-granular
    /// predicate (any block of the level) would stop an
    /// eye-level ray on the first floor slab it crosses; the
    /// centre ray needs the block it actually passes through.
    pub fn block_occupied(&self, x: i32, y: i32, block_row: i32) -> bool {
        if block_row < 0 {
            return false;
        }
        let coord = [
            x.div_euclid(mesher::chunk::CHUNK_W as i32),
            y.div_euclid(mesher::chunk::CHUNK_H as i32),
        ];
        let Some(chunk) = self.map.chunks.get(&coord) else {
            return false;
        };
        let (lx, ly) = (
            x.rem_euclid(mesher::chunk::CHUNK_W as i32),
            y.rem_euclid(mesher::chunk::CHUNK_H as i32),
        );
        !chunk.grid.get(lx, ly, block_row).is_air()
    }

    /// The billboard anchor lift for this wire world: the
    /// surface a character stands on is the TOP of their
    /// tile's floor slab — since the fill rule (2026-11-30)
    /// a wire world's ground/floor tiles stamp slab-only,
    /// exactly like the fixture worlds, so the lift is the
    /// slab height above the level base of game z 0 in this
    /// snapshot's window (`min_game_z` maps to world level
    /// 0; the billboard crate anchors feet at `game_z *
    /// Z_LEVEL_HEIGHT`, so the window offset is the whole
    /// correction). Lane G's form lifted by a full level
    /// (its fill made the level top the surface); at that
    /// lift a billboard now floats two blocks over the slab.
    ///
    /// Limit (one scalar per scene): an entity whose tile is
    /// a full-height standing tile (a creature spawned on a
    /// wall/tree tile — not a standable tile in the game)
    /// would sink into that column by the same two blocks.
    /// The one standable exception, a stair flight, carries
    /// its own per-entity lift (STAIRS_STAND_LIFT, seated in
    /// [`WireScene::from_wire`]); every other standable tile
    /// is ground/floor, so the scalar follows the ground.
    pub fn billboard_base_lift(&self) -> f32 {
        let scale = mesher::scale::WorldScale::default();
        (-self.min_game_z) as f32 * scale.blocks_per_z_level as f32 * scale.block_size
            + scale.floor_slab_blocks as f32 * scale.block_size
    }

    /// The billboard scene for this wire world over `atlas`:
    /// every wire entity (player + creatures) as a billboard
    /// entity, drawn by the frame's one billboard pass.
    /// `None` when the snapshot carried no entities.
    pub fn billboard_scene(
        &self,
        atlas: billboard::atlas::SpriteAtlas,
    ) -> Option<crate::frame::BillboardScene> {
        if self.entities.is_empty() && self.items.is_empty() {
            return None;
        }
        Some(crate::frame::BillboardScene {
            atlas,
            entities: self.entities.clone(),
            items: self.items.clone(),
            time_s: 0.0,
            decorations: Vec::new(),
            decor_atlas: None,
            base_lift: self.billboard_base_lift(),
        })
    }

    /// Attach the furniture prop scene derived from this
    /// scene's own snapshot (see [`prop_scene_for_wire`]).
    pub fn with_props(mut self, props: Option<crate::frame::PropScene>) -> Self {
        self.props = props;
        self
    }

    /// Attach the tree model scene derived from this scene's
    /// own snapshot (see [`tree_scene_for_wire`]).
    pub fn with_trees(mut self, trees: Option<crate::frame::PropScene>) -> Self {
        self.trees = trees;
        self
    }

    /// Attach the shrub model scene derived from this scene's
    /// own snapshot (see [`shrub_scene_for_wire`]).
    pub fn with_shrubs(mut self, shrubs: Option<crate::frame::PropScene>) -> Self {
        self.shrubs = shrubs;
        self
    }

    /// Attach the stairs model scene derived from this
    /// scene's own snapshot (see [`stairs_scene_for_wire`]).
    pub fn with_stairs(mut self, stairs: Option<crate::frame::PropScene>) -> Self {
        self.stairs = stairs;
        self
    }

    /// Attach the vehicle scene derived from this scene's
    /// own snapshot (see [`vehicle_scene_for_wire`]).
    pub fn with_vehicles(
        mut self,
        vehicles: Option<crate::frame::VehicleScene>,
    ) -> Self {
        self.vehicles = vehicles;
        self
    }

    /// Attach the GI companions derived from this scene's
    /// own snapshot (Lane H — see the field docs): the wire
    /// environment sample and the snapshot's lighting scene.
    pub fn with_companions(
        mut self,
        environment: Option<lighting::GameEnvironment>,
        lighting: Option<crate::frame::LightingScene>,
    ) -> Self {
        self.environment = environment;
        self.lighting = lighting;
        self
    }
}

/// The longest `looks_like` chain [`resolve_modelled_sid`]
/// follows. The longest chain in the game data is 2
/// (f_warehouse_shelf -> f_utility_shelf -> f_rack); the cap
/// plus the visited set make a cyclic or pathological chain
/// terminate instead of looping.
const LOOKS_LIKE_MAX_DEPTH: usize = 8;

/// string id -> `looks_like` string id, over ALL defs (any
/// kind): a furniture def's art donor can be a terrain def
/// (f_atm -> t_atm, f_bike_rack -> t_metal_railing), so the
/// map is deliberately not kind-filtered. Defs with no
/// string id or no looks_like are absent.
fn looks_like_map(defs: &proto::TileDefsT) -> std::collections::HashMap<String, String> {
    defs.defs
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|d| match (&d.string_id, &d.looks_like) {
            (Some(s), Some(l)) if !l.is_empty() => Some((s.clone(), l.clone())),
            _ => None,
        })
        .collect()
}

/// The string id whose table model `start` seats with: its
/// own entry when that entry carries a model, else the first
/// entry along its `looks_like` chain that carries one —
/// the game's own display rule (a def with no art of its own
/// is drawn with its looks_like donor's art), which the
/// voxelizer export does not follow, leaving looks_like-only
/// defs (fg_ref -1) with no material entry at all. A def
/// whose own entry carries a model is NEVER overridden by
/// its chain. `None` when the chain ends, cycles, or exceeds
/// [`LOOKS_LIKE_MAX_DEPTH`] without reaching a modelled
/// entry. Shared by both wire seaters (fix plan 2026-12-01,
/// D1=B).
fn resolve_modelled_sid(
    table: &crate::materials::MaterialTable,
    start: &str,
    looks: &std::collections::HashMap<String, String>,
) -> Option<String> {
    resolve_chain_sid(start, looks, &|sid| {
        table.get(sid).is_some_and(|m| m.model.is_some())
    })
}

/// Same-object sibling donors for terrain ids the pack
/// carries no material for (flat-terrain census 2026-12-24,
/// category (b); Joey approved exactly these seven). Each
/// donor depicts the same object — the variant differs only
/// in roof/instance/state naming — so this is an explicit
/// table, not a suffix rule: a general rule would sweep in
/// category-(c) judgement calls (related-but-not-identical
/// art) that are Joey's to make one by one.
const SIBLING_MATERIAL_ALIASES: [(&str, &str); 7] = [
    // Identical name "elevator control panel"; _no_roof is
    // the same panel without a roof result.
    ("t_elevator_control_no_roof", "t_elevator_control"),
    ("t_elevator_control_off_no_roof", "t_elevator_control_off"),
    // Named instance of the same intercom.
    ("t_intercom_balthazar", "t_intercom"),
    // Identical name "reinforced glass".
    ("t_reinforced_glass_lab", "t_reinforced_glass"),
    // Identical name "fungus wall"; transformed is its
    // post-transformation state.
    ("t_fungus_wall_transformed", "t_fungus_wall"),
    // Identical name "paper".
    ("t_paper_brood", "t_paper"),
    // Same cube of water, salt variant.
    ("t_saltwater_cube", "t_water_cube"),
];

/// The string id whose MATERIAL entry `start` textures with.
/// Resolution order (2026-12-24 flat-terrain census fix):
/// 1. its own entry when the pack carries one — never
///    overridden;
/// 2. the first entry along its `looks_like` chain the pack
///    carries (the game's own display rule; lab-capture
///    fix for `t_reinforced_door_glass_lab_c`/`t_nanofab`);
/// 3. a seasonal variant of `start` itself
///    (`<id>_season_<season>`): the tileset carries fences/
///    gates only in seasonal forms and the game resolves
///    base -> seasonal (`find_tile_type_by_season`), so the
///    exact object's art exists under the variant id. The
///    snapshot environment's season is preferred; remaining
///    seasons follow in spring..winter order, and with no
///    environment the order is spring-first (assistant
///    default: a wrong-season fence texture beats a flat
///    brown block; Joey can flip the default). Seasonal
///    fallback applies to `start` only, never to chain
///    entries — `t_gate_metal_c`'s chain leads to the
///    wooden fencegate, and painting a metal gate as wood
///    is a category-(c) judgement call, not this fix;
/// 4. the explicit same-object sibling alias table above,
///    when its donor is in the pack.
/// `None` when nothing resolves: the caller keeps the own
/// id, so the flat fallback stays named instead of silently
/// borrowing art the game does not assign. No id of the 12
/// has both a seasonal form and an alias; seasonal precedes
/// alias because it is the exact object's own art.
fn resolve_material_sid(
    table: &crate::materials::MaterialTable,
    start: &str,
    looks: &std::collections::HashMap<String, String>,
    season: Option<u8>,
) -> Option<String> {
    if let Some(resolved) = resolve_chain_sid(start, looks, &|sid| table.get(sid).is_some()) {
        return Some(resolved);
    }
    const SEASON_SUFFIXES: [&str; 4] = [
        "_season_spring",
        "_season_summer",
        "_season_autumn",
        "_season_winter",
    ];
    // Environment season first, then the rest in fixed
    // spring..winter order; no environment = spring-first.
    let first = season.map(|s| (s.min(3)) as usize);
    let order = (0..4).filter(|&i| Some(i) != first);
    for i in first.into_iter().chain(order) {
        let candidate = format!("{start}{}", SEASON_SUFFIXES[i]);
        if table.get(&candidate).is_some() {
            return Some(candidate);
        }
    }
    if let Some((_, donor)) = SIBLING_MATERIAL_ALIASES
        .iter()
        .find(|(alias, _)| *alias == start)
    {
        if table.get(donor).is_some() {
            return Some(donor.to_string());
        }
    }
    None
}

/// Shared `looks_like` chain walk: `start` itself when it
/// satisfies `accept`, else the first chain entry that does;
/// `None` on chain end, cycle, or depth cap.
fn resolve_chain_sid(
    start: &str,
    looks: &std::collections::HashMap<String, String>,
    accept: &dyn Fn(&str) -> bool,
) -> Option<String> {
    if accept(start) {
        return Some(start.to_string());
    }
    let mut visited: std::collections::HashSet<&str> = std::collections::HashSet::new();
    visited.insert(start);
    let mut cur = start;
    for _ in 0..LOOKS_LIKE_MAX_DEPTH {
        let next = looks.get(cur)?;
        if !visited.insert(next.as_str()) {
            return None; // cycle (incl. the self-looks_like shape)
        }
        if accept(next) {
            return Some(next.clone());
        }
        cur = next;
    }
    None
}

/// Derive the furniture prop scene for a wire world from its
/// snapshot (Lane G): every non-zero furniture cell of every
/// `SubmapBlock` becomes a placement at its world tile
/// (block origins are tile coords of the submap's corner),
/// at level `block.z - snapshot min z`; the furniture def's
/// STRING id resolves the model in the one real voxelizer
/// table (`table`, 351 furniture models) — the Lane F
/// derivation, shared now by the live path instead of being
/// re-implemented per gate. A def whose own id has no model
/// in the table falls back through its `looks_like` chain
/// ([`resolve_modelled_sid`]); the modelled map is keyed by
/// the RESOLVED id, so an alias def and its donor share one
/// model entry while placements stay per-cell.
///
/// PropScene model ids are scene-local: the modelled defs'
/// string ids are sorted and numbered from 1, and placements
/// carry those ids. Furniture with no model in the table —
/// directly or through its chain — is NOT placed (it stays
/// coarse-suppressed per the 9.0 contract's other half — no
/// fabricated geometry; it is also not stamped as a coarse
/// cube). Returns `None` when no placement resolves to a
/// model.
pub fn prop_scene_for_wire(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    table: &crate::materials::MaterialTable,
) -> Option<crate::frame::PropScene> {
    use std::collections::BTreeMap;
    let strings: std::collections::HashMap<u32, String> = defs
        .defs
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter(|d| d.kind == proto::TileKind::Furniture)
        .filter_map(|d| d.string_id.clone().map(|s| (d.id, s)))
        .collect();
    let blocks = snapshot.blocks.as_ref().map(Vec::as_slice).unwrap_or(&[]);
    let min_z = blocks
        .iter()
        .map(|b| b.origin.as_ref().map(|o| o.z).unwrap_or(0))
        .min()
        .unwrap_or(0);
    let looks = looks_like_map(defs);
    // Per-def resolution cache: own sid -> resolved sid.
    let mut resolved_cache: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    // Modelled furniture defs present in the snapshot, keyed
    // by RESOLVED string id -> model (BTreeMap = sorted =
    // deterministic synthetic ids).
    let mut modelled: BTreeMap<String, crate::materials::PropModelData> = BTreeMap::new();
    let mut cells: Vec<(i32, i32, u32, String)> = Vec::new();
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
            let Some(sid) = strings.get(&f) else {
                continue;
            };
            let resolved = resolved_cache
                .entry(sid.clone())
                .or_insert_with(|| resolve_modelled_sid(table, sid, &looks));
            let Some(resolved) = resolved else {
                continue;
            };
            let Some(model) = table.get(resolved).and_then(|m| m.model.as_ref()) else {
                continue;
            };
            modelled
                .entry(resolved.clone())
                .or_insert_with(|| model.clone());
            cells.push((
                ox + (i % 12) as i32,
                oy + (i / 12) as i32,
                (oz - min_z) as u32,
                resolved.clone(),
            ));
        }
    }
    if cells.is_empty() {
        return None;
    }
    let ids: std::collections::HashMap<String, u32> = modelled
        .keys()
        .enumerate()
        .map(|(i, s)| (s.clone(), (i + 1) as u32))
        .collect();
    let models: Vec<(u32, crate::materials::PropModelData)> = modelled
        .into_iter()
        .enumerate()
        .map(|(i, (_s, m))| ((i + 1) as u32, m))
        .collect();
    let placements = cells
        .into_iter()
        .map(|(x, y, level, sid)| crate::snapshot_world::FurniturePlacement {
            x,
            y,
            level,
            furn_id: ids[&sid],
            quarter_turns: 0,
        })
        .collect();
    Some(crate::frame::PropScene { models, placements, ground_placements: Vec::new() })
}

/// Derive the tree model scene for a wire world from its
/// snapshot: every terrain cell whose def carries the game's
/// `TREE` flag and whose voxelizer material records a
/// `Standing` model becomes a placement at its world tile.
/// See [`flag_terrain_scene_for_wire`] for the shared
/// derivation contract.
pub fn tree_scene_for_wire(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    table: &crate::materials::MaterialTable,
) -> Option<crate::frame::PropScene> {
    flag_terrain_scene_for_wire(defs, snapshot, table, &["TREE"])
}

/// Derive the shrub model scene for a wire world from its
/// snapshot: every terrain cell whose def carries the game's
/// `SHRUB` flag and whose voxelizer material records a
/// `Standing` model becomes a placement at its world tile.
/// The filter is the flag, not the name: `t_grass_tall`
/// looks_like `t_shrub` but carries no `SHRUB` flag, so it
/// is never seated here. See [`flag_terrain_scene_for_wire`]
/// for the shared derivation contract.
pub fn shrub_scene_for_wire(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    table: &crate::materials::MaterialTable,
) -> Option<crate::frame::PropScene> {
    flag_terrain_scene_for_wire(defs, snapshot, table, &["SHRUB"])
}

/// Derive the stairs model scene for a wire world from its
/// snapshot (2026-12-23): every terrain cell whose def
/// carries the game's `GOES_UP` or `GOES_DOWN` flag — the
/// same flags the sim's z-move rule keys on — and whose
/// voxelizer material records a `Standing` model (the
/// stepped `terrain_stairs` model) becomes a placement at
/// its world tile. Before this derivation the wire path
/// seated no stair model: stair defs carry no FLAT flag,
/// so the fill rule gave them the full-level coarse fill
/// and the flight rendered as a solid column that
/// swallowed the creature standing on it (the multistorey
/// spawn). The frame paths seat this scene through
/// `snapshot_world::stamp_level_standing` (level-base
/// seating for the full-storey model, coarse fill above
/// the slab aired), NOT the slab-top tree/shrub stamper.
/// See [`flag_terrain_scene_for_wire`] for the shared
/// derivation contract.
pub fn stairs_scene_for_wire(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    table: &crate::materials::MaterialTable,
) -> Option<crate::frame::PropScene> {
    flag_terrain_scene_for_wire(defs, snapshot, table, &["GOES_UP", "GOES_DOWN"])
}

/// The shared flag-terrain derivation behind
/// [`tree_scene_for_wire`], [`shrub_scene_for_wire`] and
/// [`stairs_scene_for_wire`]: every terrain cell whose def
/// carries one of `flags` and whose voxelizer material
/// records a `Standing` model becomes a placement at its
/// world tile (same coordinate derivation as
/// [`prop_scene_for_wire`]). Furniture defs carrying the
/// flag (e.g. `f_dogbane`'s SHRUB) are excluded by the
/// Terrain-kind filter — they belong to the furniture
/// seater, and seating them here too would stamp the same
/// tile twice. A def whose own entry carries no model
/// resolves through its `looks_like` chain
/// ([`resolve_modelled_sid`], shared with the furniture
/// seater); the `Standing`-kind check applies to the
/// RESOLVED entry, and a def whose own entry carries a
/// model — of any kind — is never overridden by its chain.
/// Model ids are scene-local (sorted string ids numbered
/// from 1), exactly as in the furniture derivation, and
/// keyed by the resolved id. A def with no Standing model
/// in the table — directly or through its chain — is NOT
/// placed — its coarse column stays; nothing is
/// fabricated. Returns `None` when no placement resolves
/// to a model.
fn flag_terrain_scene_for_wire(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    table: &crate::materials::MaterialTable,
    flags: &[&str],
) -> Option<crate::frame::PropScene> {
    use std::collections::BTreeMap;
    let flag_strings: std::collections::HashMap<u32, String> = defs
        .defs
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter(|d| d.kind == proto::TileKind::Terrain)
        .filter(|d| {
            d.flags
                .as_ref()
                .is_some_and(|fs| fs.iter().any(|f| flags.contains(&f.as_str())))
        })
        .filter_map(|d| d.string_id.clone().map(|s| (d.id, s)))
        .collect();
    if flag_strings.is_empty() {
        return None;
    }
    let blocks = snapshot.blocks.as_ref().map(Vec::as_slice).unwrap_or(&[]);
    let min_z = blocks
        .iter()
        .map(|b| b.origin.as_ref().map(|o| o.z).unwrap_or(0))
        .min()
        .unwrap_or(0);
    let looks = looks_like_map(defs);
    // Per-def resolution cache: own sid -> resolved sid.
    let mut resolved_cache: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    let mut modelled: BTreeMap<String, crate::materials::PropModelData> = BTreeMap::new();
    let mut cells: Vec<(i32, i32, u32, String)> = Vec::new();
    for block in blocks {
        let (ox, oy, oz) = block
            .origin
            .as_ref()
            .map(|o| (o.x, o.y, o.z))
            .unwrap_or((0, 0, 0));
        for (i, &t) in block
            .terrain
            .as_ref()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            if t == 0 {
                continue;
            }
            let Some(sid) = flag_strings.get(&t) else {
                continue;
            };
            let resolved = resolved_cache
                .entry(sid.clone())
                .or_insert_with(|| resolve_modelled_sid(table, sid, &looks));
            let Some(resolved) = resolved else {
                continue;
            };
            let Some(mat) = table.get(resolved) else { continue };
            if mat.model_kind != crate::materials::ModelKind::Standing {
                continue;
            }
            let Some(model) = &mat.model else { continue };
            modelled
                .entry(resolved.clone())
                .or_insert_with(|| model.clone());
            cells.push((
                ox + (i % 12) as i32,
                oy + (i / 12) as i32,
                (oz - min_z) as u32,
                resolved.clone(),
            ));
        }
    }
    if cells.is_empty() {
        return None;
    }
    let ids: std::collections::HashMap<String, u32> = modelled
        .keys()
        .enumerate()
        .map(|(i, s)| (s.clone(), (i + 1) as u32))
        .collect();
    let models: Vec<(u32, crate::materials::PropModelData)> = modelled
        .into_iter()
        .enumerate()
        .map(|(i, (_s, m))| ((i + 1) as u32, m))
        .collect();
    let placements = cells
        .into_iter()
        .map(|(x, y, level, sid)| crate::snapshot_world::FurniturePlacement {
            x,
            y,
            level,
            furn_id: ids[&sid],
            quarter_turns: 0,
        })
        .collect();
    Some(crate::frame::PropScene { models, placements, ground_placements: Vec::new() })
}

/// World-space height an entity standing on a stair tile is
/// raised by (2026-12-23): one block above the
/// floor-slab-top anchor, putting its feet on the
/// upper-mid step of the stepped model (steps span the
/// level base to the level top). The tile-centre step
/// tops out only half a block above the slab, but the
/// creature sprite is ~1.3 blocks tall against a 3-block
/// storey, so a centre-step stance leaves its head below
/// the top step and the flight's back still swallows it
/// from the high side (verified in capture at yaw 45);
/// at one block the head clears the top step from both
/// sides. Without any lift the feet anchor sits inside
/// the flight's solid lower steps. Applied in
/// [`WireScene::from_wire`] to every entity whose tile
/// terrain carries `GOES_UP` / `GOES_DOWN` — creatures
/// stand on stairs too, unlike the seated-player vehicle
/// lift. Assistant-chosen default, Joey's to tune.
pub const STAIRS_STAND_LIFT: f32 = 1.0;

/// The game tiles whose terrain def carries one of
/// `flags`, as `(x, y, z)` in snapshot coordinates.
fn terrain_tiles_with_flags(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    flags: &[&str],
) -> std::collections::HashSet<[i32; 3]> {
    let flag_ids: std::collections::HashSet<u32> = defs
        .defs
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter(|d| d.kind == proto::TileKind::Terrain)
        .filter(|d| {
            d.flags
                .as_ref()
                .is_some_and(|fs| fs.iter().any(|f| flags.contains(&f.as_str())))
        })
        .map(|d| d.id)
        .collect();
    let mut tiles = std::collections::HashSet::new();
    if flag_ids.is_empty() {
        return tiles;
    }
    for block in snapshot.blocks.as_ref().map(Vec::as_slice).unwrap_or(&[]) {
        let (ox, oy, oz) = block
            .origin
            .as_ref()
            .map(|o| (o.x, o.y, o.z))
            .unwrap_or((0, 0, 0));
        for (i, &t) in block
            .terrain
            .as_ref()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            if flag_ids.contains(&t) {
                tiles.insert([ox + (i % 12) as i32, oy + (i / 12) as i32, oz]);
            }
        }
    }
    tiles
}

/// World-space height the seated player's billboard is
/// raised by (Lane V): half a block — enough for head and
/// torso to clear the car's body blocks while the legs stay
/// inside the car, as a seated figure reads. Applied in
/// [`WireScene::from_wire`] to the player entity alone,
/// only while their tile is a vehicle part tile.
pub const SEATED_PLAYER_LIFT: f32 = 0.5;

/// Derive the vehicle scene for a wire world from its
/// snapshot (Lane V): every wire vehicle becomes a
/// `vehicles::VehicleModel` (absolute part positions
/// verbatim, via `VehicleModel::from_proto`), and the
/// scene's `vpart_names` map is filled from the TileDefs
/// VehiclePart entries (wire vpart id -> string id), so
/// `scene_prep::vehicle_materials` can resolve each part to
/// its voxelizer material (`vp_<name>`, fallback `<name>`)
/// on the textured path. Returns `None` when the snapshot
/// carries no vehicles.
///
/// The roof rule (Joey's requirement, 2026-11-30; D3=A,
/// client-derived): when the player entity's tile is one of
/// a vehicle's part tiles, that vehicle is occupied — the
/// sim only lets the player stand on a vehicle's tiles by
/// boarding a BOARDABLE part and walking within it, so a
/// player position inside a vehicle's footprint *is*
/// boarded (creatures can never be on a vehicle tile; the
/// sim blocks them). An occupied vehicle's roof parts
/// (`PartModel::roof`, from the wire `FLAG_ROOF`) are
/// dropped here, at scene-build time, so both renderers
/// inherit the cut with no renderer changes; the next
/// publish after the player steps off re-derives the full
/// car, roof included. Only the player's vehicle loses its
/// roof — every other vehicle keeps its roof.
pub fn vehicle_scene_for_wire(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
) -> Option<crate::frame::VehicleScene> {
    let wire_vehicles = snapshot.vehicles.as_ref().map(Vec::as_slice).unwrap_or(&[]);
    if wire_vehicles.is_empty() {
        return None;
    }
    let vpart_names: std::collections::HashMap<u32, String> = defs
        .defs
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter(|d| d.kind == proto::TileKind::VehiclePart)
        .filter_map(|d| d.string_id.clone().map(|s| (d.id, s)))
        .collect();
    // The player entity's tile (the avatar is emitted first
    // with sprite_id player_male / player_female — the same
    // identification the live session's player tracking uses).
    let player_tile: Option<[i32; 3]> = snapshot
        .entities
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .find(|e| {
            matches!(
                e.sprite_id.as_deref(),
                Some("player_male") | Some("player_female")
            )
        })
        .and_then(|e| e.pos.as_ref())
        .map(|p| [p.x, p.y, p.z]);
    let models = wire_vehicles
        .iter()
        .map(|v| {
            let mut model = vehicles::VehicleModel::from_proto(v);
            if let Some(tile) = player_tile {
                if model.parts.iter().any(|p| p.abs_pos == tile) {
                    model.parts.retain(|p| !p.roof);
                }
            }
            model
        })
        .collect();
    Some(crate::frame::VehicleScene {
        models,
        vpart_names,
    })
}

/// The terrain material id map for a wire world (Lane H —
/// see [`WireScene::material_ids`]): the terrain defs the
/// snapshot presents, keyed wire id -> string id. Presentation
/// is read off the snapshot's terrain arrays; each presented
/// def's `roof_result` target joins too (the builder stamps
/// roof blocks under the roof def's own wire id, and that id
/// never appears in a terrain array). Defs without a string
/// id cannot resolve in any table and are omitted.
fn material_ids_for(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
) -> std::collections::HashMap<u32, String> {
    let mut by_id: std::collections::HashMap<u32, &proto::TileDefT> =
        std::collections::HashMap::new();
    let mut by_string: std::collections::HashMap<&str, u32> =
        std::collections::HashMap::new();
    if let Some(list) = &defs.defs {
        for d in list {
            if d.kind == proto::TileKind::Terrain {
                by_id.insert(d.id, d);
                if let Some(s) = &d.string_id {
                    by_string.insert(s.as_str(), d.id);
                }
            }
        }
    }
    let mut out: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
    let mut present: std::collections::HashSet<u32> = std::collections::HashSet::new();
    if let Some(blocks) = &snapshot.blocks {
        for b in blocks {
            if let Some(terrain) = &b.terrain {
                present.extend(terrain.iter().copied().filter(|&id| id != 0));
            }
        }
    }
    for id in present {
        let Some(def) = by_id.get(&id) else { continue };
        let Some(sid) = &def.string_id else { continue };
        out.insert(id, sid.clone());
        if let Some(roof) = &def.roof_result {
            if let Some(&roof_id) = by_string.get(roof.as_str()) {
                out.entry(roof_id).or_insert_with(|| roof.clone());
            }
        }
    }
    out
}

/// The roof-def wire ids of every TREE-flagged terrain def
/// (see [`WireScene::tree_roof_ids`]): a tree's `roof_result`
/// is its canopy tile (`t_treetop` and kin), which the column
/// builder stamps as a one-block slab above the tree.
fn tree_roof_ids_for(defs: &proto::TileDefsT) -> std::collections::HashSet<u32> {
    let list = defs.defs.as_deref().unwrap_or(&[]);
    let by_string: std::collections::HashMap<&str, u32> = list
        .iter()
        .filter(|d| d.kind == proto::TileKind::Terrain)
        .filter_map(|d| d.string_id.as_deref().map(|s| (s, d.id)))
        .collect();
    list.iter()
        .filter(|d| d.kind == proto::TileKind::Terrain)
        .filter(|d| {
            d.flags
                .as_ref()
                .is_some_and(|fs| fs.iter().any(|f| f == "TREE"))
        })
        .filter_map(|d| d.roof_result.as_deref())
        .filter_map(|roof| by_string.get(roof).copied())
        .collect()
}

/// CDDA colour NAME -> RGB (Phase 11 follow-up, Lane J),
/// through the game's own colour definitions in the pinned
/// 0.I-1 tree:
///
/// - the RGB values are `data/raw/colors.json`'s `colordef`
///   (identical values in
///   `data/raw/color_themes/base_colors-default.json`): the
///   16 base colours as RGB triplets, keyed BLACK / RED /
///   GREEN / BROWN / BLUE / MAGENTA / CYAN / GRAY / DGRAY /
///   LRED / LGREEN / YELLOW / LBLUE / LMAGENTA / LCYAN /
///   WHITE;
/// - which base colour a name denotes comes from
///   `src/color.cpp`: `color_from_string` prefixes a bare
///   name with `c_` (a name already carrying a prefix —
///   second char `_` — is used as-is), and the
///   add_color/init_colors table gives each `c_` name a
///   colour pair whose FOREGROUND is the base colour in the
///   table below (c_green = pair 3, GREEN fg; c_brown =
///   pair 7, BROWN fg; c_yellow = pair 7 bold, YELLOW fg;
///   c_pink = pair 6 bold, LMAGENTA fg; c_light_gray =
///   pair 1, GRAY fg; c_dark_gray = pair 72, DGRAY fg; the
///   remaining light_* names are the bold pairs: LRED /
///   LGREEN / LBLUE / LCYAN).
///
/// A composite name ("brown_green") is fg_bg — the
/// foreground component is the def's colour. An `i_` name
/// (an inverted pair in the game) is read by its named
/// component the same way: the hue it names is that
/// component. Every name in the 0.I-1 def data resolves
/// through this table (the importer's validate enforces
/// membership in color.cpp's add_color set); anything else
/// returns `None` and the caller falls back.
pub fn semantic_color(name: &str) -> Option<[f32; 4]> {
    // color_from_string's prefix rule. (Its lt/dk deprecated-
    // spelling rewrite is not reproduced: no 0.I-1 def uses
    // those spellings — the importer's name-set check would
    // still pass them, and they would land here unresolved
    // and fall back, never mis-colour.)
    let prefixed;
    let full = if name.len() < 2 || name.as_bytes()[1] != b'_' {
        prefixed = format!("c_{name}");
        &prefixed
    } else {
        name
    };
    let rest = full.split_once('_')?.1;
    // (name component, colordef key, RGB from data/raw/colors.json)
    const BASE: [(&str, [u8; 3]); 16] = [
        ("black", [0, 0, 0]),              // BLACK
        ("red", [255, 0, 0]),              // RED
        ("green", [0, 110, 0]),            // GREEN
        ("brown", [97, 56, 28]),           // BROWN
        ("blue", [10, 10, 220]),           // BLUE
        ("magenta", [139, 58, 98]),        // MAGENTA
        ("cyan", [0, 150, 180]),           // CYAN
        ("light_gray", [150, 150, 150]),   // GRAY
        ("dark_gray", [99, 99, 99]),       // DGRAY
        ("light_red", [255, 150, 150]),    // LRED
        ("light_green", [0, 255, 0]),      // LGREEN
        ("yellow", [255, 255, 0]),         // YELLOW
        ("light_blue", [100, 100, 255]),   // LBLUE
        ("pink", [254, 0, 254]),           // LMAGENTA
        ("light_cyan", [0, 240, 255]),     // LCYAN
        ("white", [255, 255, 255]),        // WHITE
    ];
    // The foreground component is the whole rest or a prefix
    // ending at an '_' boundary; longest match wins (only
    // light_*/dark_* are multi-word, and no shorter base name
    // prefixes them, but the rule stays explicit).
    let mut best: Option<&[u8; 3]> = None;
    let mut best_len = 0;
    for (base, rgb) in &BASE {
        if let Some(tail) = rest.strip_prefix(base) {
            if (tail.is_empty() || tail.starts_with('_')) && base.len() > best_len {
                best = Some(rgb);
                best_len = base.len();
            }
        }
    }
    let [r, g, b] = best?;
    Some([
        *r as f32 / 255.0,
        *g as f32 / 255.0,
        *b as f32 / 255.0,
        1.0,
    ])
}

/// The Lane G hash palette, DEMOTED by Lane J to fallback:
/// one deterministic colour per terrain def, keyed by the
/// def's STRING id — the only join key that means the same
/// thing on every side of the wire (wire ids are per-kind
/// and renumber between tables). The colour is an FNV-1a
/// hash of the string id mapped into a constrained HSL band
/// (saturation 0.38..0.68, lightness 0.36..0.60), so colours
/// are stable across runs and machines, distinct per def,
/// and never garish or near-black/near-white.
///
/// This is honest colour-CODING, not the game's colours.
/// Since Lane J it is used ONLY for defs that carry no CDDA
/// colour (or a name the game's table doesn't resolve):
/// [`semantic_color`] is the production resolver's primary
/// source, this is what keeps a colourless def readable
/// instead of a hole.
pub fn palette_color(string_id: &str) -> [f32; 4] {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in string_id.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let hue = (hash % 360) as f32;
    let sat = 0.38 + ((hash >> 9) % 100) as f32 / 100.0 * 0.30;
    let light = 0.36 + ((hash >> 17) % 100) as f32 / 100.0 * 0.24;
    let [r, g, b] = hsl_to_rgb(hue, sat, light);
    [r, g, b, 1.0]
}

fn hsl_to_rgb(hue: f32, sat: f32, light: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * light - 1.0).abs()) * sat;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let m = light - c / 2.0;
    let (r, g, b) = match hue {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// The production `block_for` resolver for a whole def
/// table: terrain wire id -> that def's block (the block
/// keeps the wire id; only the colour is derived). The
/// colour is the def's own CDDA colour, resolved by
/// [`semantic_color`] from the wire `TileDef.color` name
/// (Lane J); a def with no colour — or a name the game's
/// table doesn't resolve — falls back to the Lane G hash
/// [`palette_color`]. Id 0 ("none") resolves to AIR,
/// matching the gates' resolver convention; a terrain id
/// with no string id (a malformed table) hashes its
/// `#<id>` placeholder, so it still gets a stable colour
/// instead of a hole.
pub fn palette_resolver(defs: &proto::TileDefsT) -> impl Fn(u32) -> Block + '_ {
    let mut colors: std::collections::HashMap<u32, [f32; 4]> =
        std::collections::HashMap::new();
    if let Some(list) = &defs.defs {
        for d in list {
            if d.kind == proto::TileKind::Terrain {
                let key = d
                    .string_id
                    .clone()
                    .unwrap_or_else(|| format!("#{}", d.id));
                let color = d
                    .color
                    .as_deref()
                    .and_then(semantic_color)
                    .unwrap_or_else(|| palette_color(&key));
                colors.insert(d.id, color);
            }
        }
    }
    move |id: u32| {
        if id == 0 {
            return Block::AIR;
        }
        let color = colors
            .get(&id)
            .copied()
            .unwrap_or_else(|| palette_color(&format!("#{id}")));
        Block {
            id,
            color,
            pass: Pass::Opaque,
            tex_layers: None,
        }
    }
}

/// Fold one `Delta` into a stored `Snapshot`, producing the
/// live state the next [`WireScene::from_wire`] build renders.
/// This is the snapshot-level counterpart of the sim's mirror
/// (which keeps its own tile map): per-tile changes land in
/// their submap block's arrays, entity/vehicle updates replace
/// by id, removals drop, and a piggybacked environment replaces
/// the snapshot's.
///
/// Field entries are sparse (a block's `fields` list plus the
/// per-tile `field_index`): a tile change replaces that tile's
/// entries wholesale and `field_index` is rebuilt for the
/// block, so the stored snapshot stays in the exact shape
/// `columns_from_snapshot` / `grid_from_snapshot` consume.
///
/// Light-only changes fold separately, through
/// [`apply_light_update_to_snapshot`] (Phase 4); a Delta's own
/// per-tile lit/seen/frac/tint fold here with the tile.
/// Changes addressed outside every stored block (a submap the
/// snapshot window does not cover) are dropped, matching the
/// mirror's coverage rule.
pub fn apply_delta_to_snapshot(snapshot: &mut proto::SnapshotT, delta: &proto::DeltaT) {
    if let Some(changes) = &delta.tile_changes {
        if let Some(blocks) = snapshot.blocks.as_mut() {
            for tc in changes {
                let Some(pos) = &tc.pos else { continue };
                let Some(block) = blocks.iter_mut().find(|b| {
                    let o = b.origin.as_ref();
                    o.map(|o| o.z) == Some(pos.z)
                        && pos.x >= o.map(|o| o.x).unwrap_or(0)
                        && pos.x < o.map(|o| o.x).unwrap_or(0) + 12
                        && pos.y >= o.map(|o| o.y).unwrap_or(0)
                        && pos.y < o.map(|o| o.y).unwrap_or(0) + 12
                }) else {
                    continue;
                };
                let o = block.origin.as_ref().expect("block origin");
                let idx = ((pos.y - o.y) * 12 + (pos.x - o.x)) as usize;
                let set = |arr: &mut Option<Vec<u32>>, v: u32| {
                    if let Some(a) = arr {
                        if let Some(slot) = a.get_mut(idx) {
                            *slot = v;
                        }
                    }
                };
                set(&mut block.terrain, tc.terrain);
                set(&mut block.furniture, tc.furniture);
                set(&mut block.trap, tc.trap);
                set(&mut block.top_item, tc.top_item);
                if let Some(a) = &mut block.item_count {
                    if let Some(slot) = a.get_mut(idx) {
                        *slot = tc.item_count;
                    }
                }
                if let Some(a) = &mut block.lit {
                    if let Some(slot) = a.get_mut(idx) {
                        *slot = tc.lit;
                    }
                }
                if let Some(a) = &mut block.seen {
                    if let Some(slot) = a.get_mut(idx) {
                        *slot = tc.seen;
                    }
                }
                if let Some(a) = &mut block.has_graffiti {
                    if let Some(slot) = a.get_mut(idx) {
                        *slot = tc.has_graffiti;
                    }
                }
                if let Some(a) = &mut block.outside {
                    if let Some(slot) = a.get_mut(idx) {
                        *slot = tc.outside;
                    }
                }
                if let Some(a) = &mut block.light_frac {
                    if let Some(slot) = a.get_mut(idx) {
                        *slot = tc.light_frac;
                    }
                }
                if let Some(a) = &mut block.light_tint {
                    let base = idx * 3;
                    if a.len() >= base + 3 {
                        a[base] = tc.light_tint_r;
                        a[base + 1] = tc.light_tint_g;
                        a[base + 2] = tc.light_tint_b;
                    }
                }
                if let Some(a) = &mut block.displayed_field {
                    if let Some(slot) = a.get_mut(idx) {
                        *slot = tc.displayed_field.clone().unwrap_or_default();
                    }
                }
                // Fields: replace this tile's sparse entries,
                // then rebuild the block's field_index (first
                // entry per tile, -1 for none).
                {
                    let fields = block.fields.get_or_insert_with(Vec::new);
                    fields.retain(|f| f.tile_index as usize != idx);
                    if let Some(new_fields) = &tc.fields {
                        for mut f in new_fields.iter().cloned() {
                            f.tile_index = idx as u16;
                            fields.push(f);
                        }
                    }
                    let mut index = vec![-1i32; 144];
                    for (i, f) in fields.iter().enumerate() {
                        let t = f.tile_index as usize;
                        if t < 144 && index[t] < 0 {
                            index[t] = i as i32;
                        }
                    }
                    block.field_index = Some(index);
                }
            }
        }
    }
    if let Some(updates) = &delta.entity_updates {
        let entities = snapshot.entities.get_or_insert_with(Vec::new);
        for e in updates {
            if let Some(slot) = entities.iter_mut().find(|x| x.id == e.id) {
                *slot = e.clone();
            } else {
                entities.push(e.clone());
            }
        }
    }
    if let Some(removed) = &delta.entity_removed {
        if let Some(entities) = &mut snapshot.entities {
            entities.retain(|e| !removed.contains(&e.id));
        }
    }
    if let Some(updates) = &delta.vehicle_updates {
        let vehicles = snapshot.vehicles.get_or_insert_with(Vec::new);
        for v in updates {
            if let Some(slot) = vehicles.iter_mut().find(|x| x.id == v.id) {
                *slot = v.clone();
            } else {
                vehicles.push(v.clone());
            }
        }
    }
    if let Some(removed) = &delta.vehicle_removed {
        if let Some(vehicles) = &mut snapshot.vehicles {
            vehicles.retain(|v| !removed.contains(&v.id));
        }
    }
    if let Some(env) = &delta.environment {
        snapshot.environment = Some(env.clone());
    }
    // Live emitters: present = full-set replace (empty = all
    // off), absent = unchanged (old peers).
    if delta.emitters_set {
        snapshot.emitters = Some(delta.emitters.clone().unwrap_or_default());
    } else if let Some(emitters) = &delta.emitters {
        snapshot.emitters = Some(emitters.clone());
    }
}

/// Fold one `LightUpdate` into a stored `Snapshot`
/// (first-person plan Phase 4 item 2). Before this, the
/// client observed only the carrier's seq and threw the
/// contents away, so a light-only turn (a lamp toggled, time
/// passing in a lit room) never relit the live frame until
/// the next structural Delta/Snapshot. The update covers one
/// 12x12 submap block at `origin` (the sim's and the fork's
/// shape); its lit/seen/light_frac/light_tint arrays replace
/// the stored block's wholesale, so the next
/// [`WireScene::from_wire`] build and its `LightingScene`
/// derivation read the new light. An update addressed
/// outside every stored block is dropped, matching
/// [`apply_delta_to_snapshot`]'s coverage rule; absent arrays
/// leave the stored ones (old peers). Returns whether a
/// stored block matched (the caller republishes only then).
pub fn apply_light_update_to_snapshot(
    snapshot: &mut proto::SnapshotT,
    update: &proto::LightUpdateT,
) -> bool {
    let Some(origin) = &update.origin else {
        return false;
    };
    let Some(blocks) = snapshot.blocks.as_mut() else {
        return false;
    };
    let Some(block) = blocks.iter_mut().find(|b| {
        b.origin
            .as_ref()
            .is_some_and(|o| o.x == origin.x && o.y == origin.y && o.z == origin.z)
    }) else {
        return false;
    };
    if update.lit.is_some() {
        block.lit = update.lit.clone();
    }
    if update.seen.is_some() {
        block.seen = update.seen.clone();
    }
    if update.light_frac.is_some() {
        block.light_frac = update.light_frac.clone();
    }
    if update.light_tint.is_some() {
        block.light_tint = update.light_tint.clone();
    }
    true
}

/// Convert the snapshot's declared emitters to lighting game
/// space (east, NORTH, up): wire positions/directions carry
/// y south (tile-row direction), so y negates. Malformed
/// entries (missing pos/dir, non-positive range/intensity)
/// are dropped, never panicked on — a peer bug must not take
/// the frame down.
pub fn emitters_from_snapshot(snapshot: &proto::SnapshotT) -> Vec<lighting::Emitter> {
    let Some(list) = &snapshot.emitters else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|e| {
            let pos = e.pos.as_ref()?;
            let dir = e.dir.as_ref()?;
            if !(e.range > 0.0 && e.intensity > 0.0) {
                return None;
            }
            Some(lighting::Emitter::new(
                [pos.x, -pos.y, pos.z],
                [dir.x, -dir.y, dir.z],
                e.half_angle_deg,
                e.range,
                e.intensity,
                [e.color_r, e.color_g, e.color_b],
            )
            .with_kind(e.kind))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{palette_resolver, semantic_color, WireScene};

    /// Lab-capture regression (2026-12-24): a presented terrain
    /// def with NO pack material of its own but a `looks_like`
    /// donor WITH one (the lab finale's
    /// `t_reinforced_door_glass_lab_c` -> `t_reinforced_door_glass_c`,
    /// `t_nanofab` -> `f_console`) must resolve its material id
    /// through the chain — the game's own display rule, which
    /// the furniture seaters already follow. Before the fix the
    /// material map carried the own id, the spec builder found
    /// no entry, and the tile rendered as a flat hash-colour
    /// block (the magenta/salmon blocks in the lab capture).
    /// A def WITH its own material is never overridden by its
    /// chain (`t_wall_p` -> `t_wall` keeps its own), and a def
    /// with neither (`t_nanofab_body`, no donor) keeps its own
    /// id so the flat fallback stays honest and named.
    #[test]
    fn wire_material_ids_follow_looks_like_when_own_material_absent() {
        fn def(id: u32, sid: &str, looks: Option<&str>) -> proto::TileDefT {
            let mut d = proto::TileDefT::default();
            d.id = id;
            d.string_id = Some(sid.to_string());
            d.kind = proto::TileKind::Terrain;
            d.looks_like = looks.map(str::to_string);
            d
        }
        let mut defs = proto::TileDefsT::default();
        defs.defs = Some(vec![
            def(1, "t_reinforced_door_glass_lab_c", Some("t_reinforced_door_glass_c")),
            def(2, "t_reinforced_door_glass_c", None),
            def(3, "t_wall_p", Some("t_wall")),
            def(4, "t_wall", None),
            def(5, "t_nanofab_body", None),
            def(6, "t_nanofab", Some("f_console")),
        ]);
        let mut terrain = vec![0u32; 144];
        terrain[0] = 1;
        terrain[1] = 3;
        terrain[2] = 5;
        terrain[3] = 6;
        let mut block = proto::SubmapBlockT::default();
        let mut origin = proto::Vec3iT::default();
        origin.z = -4;
        block.origin = Some(origin);
        block.terrain = Some(terrain);
        let mut snap = proto::SnapshotT::default();
        snap.blocks = Some(vec![block]);
        // Pack membership as in ultica_run1: donors + t_wall_p
        // present, the lab aliases + nanofab body absent.
        let table = crate::materials::MaterialTable::test_table(&[
            "t_reinforced_door_glass_c",
            "t_wall_p",
            "t_wall",
            "f_console",
        ]);
        let scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), Some(&table));
        let ids = scene.material_ids.expect("material id map derived");
        assert_eq!(
            ids.get(&1).map(String::as_str),
            Some("t_reinforced_door_glass_c"),
            "lab door resolves through looks_like to its donor material"
        );
        assert_eq!(
            ids.get(&6).map(String::as_str),
            Some("f_console"),
            "nanofab panel resolves cross-kind through looks_like"
        );
        assert_eq!(
            ids.get(&3).map(String::as_str),
            Some("t_wall_p"),
            "own material is never overridden by the chain"
        );
        assert_eq!(
            ids.get(&5).map(String::as_str),
            Some("t_nanofab_body"),
            "no donor: own id stays, flat fallback remains named"
        );
    }

    /// Flat-terrain no-call fix (2026-12-24 census, Joey's
    /// pick): the 12 ids whose exact art exists under a
    /// seasonal variant id (fences/gates — the pack carries
    /// only `t_fence_season_*` forms, the game's tileset
    /// resolves base -> seasonal) or a same-object sibling
    /// donor must resolve to those materials instead of
    /// rendering flat. Seasonal resolution prefers the
    /// snapshot environment's season; with no environment it
    /// falls back spring-first. Gate state must not cross
    /// (`_c` closed art, `_o` open), an own material is never
    /// overridden, and the category-(c) metal gates — whose
    /// `looks_like` chain leads to the wooden fencegate —
    /// stay flat: seasonal fallback applies to the presented
    /// id itself, never to chain entries, so no judgement
    /// call is smuggled in.
    #[test]
    fn wire_material_ids_seasonal_and_sibling_alias_fallback() {
        fn def(id: u32, sid: &str, looks: Option<&str>) -> proto::TileDefT {
            let mut d = proto::TileDefT::default();
            d.id = id;
            d.string_id = Some(sid.to_string());
            d.kind = proto::TileKind::Terrain;
            d.looks_like = looks.map(str::to_string);
            d
        }
        let mut defs = proto::TileDefsT::default();
        defs.defs = Some(vec![
            def(1, "t_fence", None),
            def(2, "t_fencegate_c", None),
            def(3, "t_fencegate_o", None),
            def(4, "t_saltwater_cube", None),
            def(5, "t_elevator_control_no_roof", None),
            def(6, "t_wall_p", Some("t_wall")),
            def(7, "t_gate_metal_c", Some("t_fencegate_c")),
            def(8, "t_fence_barbed", None),
        ]);
        let mut terrain = vec![0u32; 144];
        for (i, id) in [1u32, 2, 3, 4, 5, 6, 7, 8].iter().enumerate() {
            terrain[i] = *id;
        }
        let mut block = proto::SubmapBlockT::default();
        block.terrain = Some(terrain);
        // Pack membership as in ultica_run1: seasonal fence
        // forms + sibling donors + t_wall_p present; the 12
        // base ids and the metal gate absent.
        let table = crate::materials::MaterialTable::test_table(&[
            "t_fence_season_spring",
            "t_fence_season_winter",
            "t_fencegate_c_season_spring",
            "t_fencegate_c_season_winter",
            "t_fencegate_o_season_spring",
            "t_fencegate_o_season_winter",
            "t_fence_barbed_season_spring",
            "t_water_cube",
            "t_elevator_control",
            "t_wall_p",
            "t_wall",
        ]);
        // Winter environment: seasonal picks follow it.
        let mut snap = proto::SnapshotT::default();
        snap.blocks = Some(vec![block.clone()]);
        let mut env = proto::EnvironmentUpdateT::default();
        env.season = 3; // winter
        snap.environment = Some(Box::new(env));
        let scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), Some(&table));
        let ids = scene.material_ids.expect("material id map derived");
        assert_eq!(
            ids.get(&1).map(String::as_str),
            Some("t_fence_season_winter"),
            "fence resolves to the environment season's variant"
        );
        assert_eq!(
            ids.get(&2).map(String::as_str),
            Some("t_fencegate_c_season_winter"),
            "closed gate resolves to closed seasonal art"
        );
        assert_eq!(
            ids.get(&3).map(String::as_str),
            Some("t_fencegate_o_season_winter"),
            "open gate resolves to open seasonal art, state does not cross"
        );
        assert_eq!(
            ids.get(&8).map(String::as_str),
            Some("t_fence_barbed_season_spring"),
            "missing winter form falls back in fixed season order, textured beats flat"
        );
        assert_eq!(
            ids.get(&4).map(String::as_str),
            Some("t_water_cube"),
            "sibling alias: saltwater cube textures as water cube"
        );
        assert_eq!(
            ids.get(&5).map(String::as_str),
            Some("t_elevator_control"),
            "sibling alias: no-roof elevator control textures as elevator control"
        );
        assert_eq!(
            ids.get(&6).map(String::as_str),
            Some("t_wall_p"),
            "own material is never overridden by seasonal/alias fallback"
        );
        assert_eq!(
            ids.get(&7).map(String::as_str),
            Some("t_gate_metal_c"),
            "metal gate stays flat: seasonal fallback never applies to looks_like chain entries"
        );
        // No environment: spring-first fixed order.
        let mut snap = proto::SnapshotT::default();
        snap.blocks = Some(vec![block]);
        let scene = WireScene::from_wire(&defs, &snap, &palette_resolver(&defs), Some(&table));
        let ids = scene.material_ids.expect("material id map derived");
        assert_eq!(
            ids.get(&1).map(String::as_str),
            Some("t_fence_season_spring"),
            "no environment: spring-first seasonal fallback"
        );
    }

    fn rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
        [
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            1.0,
        ]
    }

    /// The name forms the 0.I-1 def data actually uses, each
    /// pinned to its data/raw/colors.json value (Lane J).
    #[test]
    fn semantic_color_resolves_the_games_names() {
        // Bare names (color_from_string prefixes c_).
        assert_eq!(semantic_color("green"), Some(rgb(0, 110, 0)));
        assert_eq!(semantic_color("brown"), Some(rgb(97, 56, 28)));
        assert_eq!(semantic_color("light_gray"), Some(rgb(150, 150, 150)));
        assert_eq!(semantic_color("dark_gray"), Some(rgb(99, 99, 99)));
        assert_eq!(semantic_color("light_green"), Some(rgb(0, 255, 0)));
        assert_eq!(semantic_color("pink"), Some(rgb(254, 0, 254)));
        assert_eq!(semantic_color("yellow"), Some(rgb(255, 255, 0)));
        // Composites: the FOREGROUND component is the colour.
        assert_eq!(semantic_color("brown_green"), Some(rgb(97, 56, 28)));
        assert_eq!(semantic_color("light_gray_red"), Some(rgb(150, 150, 150)));
        assert_eq!(semantic_color("white_yellow"), Some(rgb(255, 255, 255)));
        // Pre-prefixed names are used as-is.
        assert_eq!(semantic_color("c_brown"), Some(rgb(97, 56, 28)));
        assert_eq!(semantic_color("i_brown"), Some(rgb(97, 56, 28)));
        // Unknown / unset names do not resolve.
        assert_eq!(semantic_color("unset"), None);
        assert_eq!(semantic_color("not_a_game_colour"), None);
        assert_eq!(semantic_color(""), None);
    }

    /// Live emitters: wire y-south converts to lighting
    /// north; delta present-but-empty clears the set, absent
    /// leaves it.
    #[test]
    fn live_emitters_convert_and_delta_replaces() {
        let mut snap = proto::SnapshotT::default();
        let mut e = proto::LightEmitterT::default();
        e.pos = Some(proto::Vec3fT { x: 12.5, y: 9.5, z: 0.85 });
        e.dir = Some(proto::Vec3fT { x: 0.0, y: 1.0, z: 0.0 });
        e.half_angle_deg = 35.0;
        e.range = 14.0;
        e.intensity = 2.2;
        e.color_r = 1.0;
        e.color_g = 0.85;
        e.color_b = 0.62;
        e.kind = 1;
        snap.emitters = Some(vec![e]);
        let emitters = super::emitters_from_snapshot(&snap);
        assert_eq!(emitters.len(), 1);
        assert_eq!(emitters[0].position, [12.5, -9.5, 0.85]);
        assert!(emitters[0].direction[1] < -0.99, "south beam -> north-negative");
        // Absent delta field: unchanged.
        let delta = proto::DeltaT::default();
        super::apply_delta_to_snapshot(&mut snap, &delta);
        assert_eq!(snap.emitters.as_ref().map(|v| v.len()), Some(1));
        // Present-but-empty: all off.
        let mut delta = proto::DeltaT::default();
        delta.emitters = Some(vec![]);
        super::apply_delta_to_snapshot(&mut snap, &delta);
        assert_eq!(snap.emitters, Some(vec![]));
        assert!(super::emitters_from_snapshot(&snap).is_empty());
    }

    /// Live fields (2026-12-26): snapshot field entries derive
    /// to wire fields with def string ids, unseen (BLANK)
    /// tiles excluded, and a delta that clears a tile's fields
    /// removes the derived field on rebuild.
    #[test]
    fn wire_fields_derive_visible_only_and_delta_removes() {
        fn def(id: u32, sid: &str, kind: proto::TileKind) -> proto::TileDefT {
            let mut d = proto::TileDefT::default();
            d.id = id;
            d.string_id = Some(sid.to_string());
            d.kind = kind;
            d
        }
        let mut defs = proto::TileDefsT::default();
        defs.defs = Some(vec![
            def(1, "t_floor", proto::TileKind::Terrain),
            def(7, "fd_fire", proto::TileKind::Field),
            def(8, "fd_smoke", proto::TileKind::Field),
            // Per-kind id collision: terrain id 7 must not
            // shadow field id 7.
            def(7, "ap_ground_solar_panel_v2", proto::TileKind::Terrain),
        ]);
        let mut block = proto::SubmapBlockT::default();
        block.origin = Some(proto::Vec3iT { x: 12, y: 0, z: 0 });
        block.terrain = Some(vec![1; 144]);
        let field = |tile_index: u16, type_: u32, intensity: u8| {
            let mut f = proto::FieldOnTileT::default();
            f.tile_index = tile_index;
            f.type_ = type_;
            f.intensity = intensity;
            f
        };
        // Tile (17,5) idx 65: fire int3 + smoke; tile (20,5)
        // idx 68: fire int1 but BLANK/unseen.
        block.fields = Some(vec![field(65, 7, 3), field(65, 8, 2), field(68, 7, 1)]);
        let mut seen = vec![255u8; 144];
        seen[68] = 0;
        block.seen = Some(seen);
        let mut lit = vec![proto::LitLevel::LIT; 144];
        lit[68] = proto::LitLevel::BLANK;
        block.lit = Some(lit);
        let mut snap = proto::SnapshotT::default();
        snap.blocks = Some(vec![block]);
        let fields = super::wire_fields(&defs, &snap);
        assert_eq!(
            fields,
            vec![
                super::WireField { tile: [17, 5, 0], field_id: "fd_fire".into(), intensity: 3 },
                super::WireField { tile: [17, 5, 0], field_id: "fd_smoke".into(), intensity: 2 },
            ]
        );
        // Delta clears the tile's fields: derivation empties.
        let mut tc = proto::TileChangeT::default();
        tc.pos = Some(proto::Vec3iT { x: 17, y: 5, z: 0 });
        tc.fields = Some(vec![]);
        let mut delta = proto::DeltaT::default();
        delta.tile_changes = Some(vec![tc]);
        super::apply_delta_to_snapshot(&mut snap, &delta);
        assert!(super::wire_fields(&defs, &snap).is_empty());
    }
}
