//! Combat effects, slice 4 (E1, engine side): billboard culling
//! before compositing. An entity the game cannot see, or beyond
//! the 60-tile view distance, never reaches the pack/upload path
//! — it is depth-occluded or out of range in the render either
//! way. A snapshot carrying no `seen` data at all (fixtures,
//! pre-visibility exports) keeps everything: the cull fails
//! open, never fails closed.
//!
//! Written failing-first: `billboard_entities` currently returns
//! every snapshot entity without culling.

use engine::wire::billboard_entities;
use proto::{EntityT, SnapshotT, SubmapBlockT, Vec3iT};

fn v3(x: i32, y: i32, z: i32) -> Option<Vec3iT> {
    Some(Vec3iT { x, y, z })
}

fn entity(id: u64, sprite: &str, pos: [i32; 3]) -> EntityT {
    let mut e = EntityT::default();
    e.id = id;
    e.sprite_id = Some(sprite.into());
    e.pos = v3(pos[0], pos[1], pos[2]);
    e.hp_frac = 255;
    e
}

/// One 12x12 block at `origin`, with `seen` flags (0 = never
/// seen, 255 = full) at the given (lx, ly) offsets.
fn block(origin: [i32; 3], seen_at: &[(i32, i32)]) -> SubmapBlockT {
    let mut b = SubmapBlockT::default();
    b.origin = v3(origin[0], origin[1], origin[2]);
    let mut seen = vec![0u8; 144];
    for (lx, ly) in seen_at {
        seen[(ly * 12 + lx) as usize] = 255;
    }
    b.seen = Some(seen);
    b
}

fn snapshot(entities: Vec<EntityT>, blocks: Vec<SubmapBlockT>) -> SnapshotT {
    let mut s = SnapshotT::default();
    s.entities = Some(entities);
    s.blocks = Some(blocks);
    s
}

#[test]
fn billboard_entities_culls_unseen_and_distant() {
    let snap = snapshot(
        vec![
            entity(1, "player_male", [5, 10, 0]),
            entity(2, "mon_zombie", [6, 10, 0]), // seen + near: kept
            entity(3, "mon_zombie", [7, 10, 0]), // unseen + near: culled
            entity(4, "mon_zombie", [66, 10, 0]), // seen but 61 away: culled
        ],
        vec![
            // Covers x 0..12, y 0..12: player + A seen, B not.
            block([0, 0, 0], &[(5, 10), (6, 10)]),
            // Covers x 60..72: C's tile is seen — distance alone culls it.
            block([60, 0, 0], &[(6, 10)]),
        ],
    );
    let got = billboard_entities(&snap);
    let ids: Vec<u64> = got.iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![1, 2], "only the player and the seen, in-range zombie reach compositing");
}

#[test]
fn billboard_entities_culls_seen_flag_on_blank_tile() {
    // Black-unseen audit (2026-12-24): `seen > 0` alone is not
    // visibility — a BLANK lit level is Hidden even if a stale
    // seen byte survives, and an entity there must not leak
    // over the black tile.
    let mut b = block([0, 0, 0], &[(5, 10), (6, 10), (7, 10)]);
    let mut lit = vec![proto::LitLevel::LIT; 144];
    lit[(10 * 12 + 7) as usize] = proto::LitLevel::BLANK;
    b.lit = Some(lit);
    let snap = snapshot(
        vec![
            entity(1, "player_male", [5, 10, 0]),
            entity(2, "mon_zombie", [6, 10, 0]),
            entity(3, "mon_zombie", [7, 10, 0]),
        ],
        vec![b],
    );
    let ids: Vec<u64> = billboard_entities(&snap).iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![1, 2], "BLANK tile entity must be culled despite seen byte");
}

#[test]
fn billboard_entities_keeps_all_when_no_seen_data() {
    let mut snap = snapshot(
        vec![
            entity(1, "player_male", [5, 10, 0]),
            // In range (25 tiles): with no seen data there is no
            // seen-cull, and the distance rule keeps it.
            entity(2, "mon_zombie", [30, 10, 0]),
        ],
        vec![SubmapBlockT::default()],
    );
    // No block carries a `seen` array: fail open, keep everything.
    snap.blocks.as_mut().unwrap()[0].seen = None;
    let got = billboard_entities(&snap);
    assert_eq!(got.len(), 2, "without seen data there is nothing to cull by");
}
