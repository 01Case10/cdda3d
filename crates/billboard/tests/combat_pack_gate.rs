//! Combat effects, slice 4 (E1, engine side): the billboard pack
//! hoist. The composite cache + packed atlas live in session
//! scope (`BillboardPack`) and rebuild only when an entity
//! signature changes — a still frame must not re-compose or
//! re-pack anything.
//!
//! Written failing-first: `BillboardPack` / `build_frame_cached`
//! do not exist yet.

use billboard::atlas::fixture_atlas;
use billboard::instance::FakeEntity;
use billboard::render::Camera;
use billboard::scene::{build_frame_cached, BillboardPack};
use glam::Vec3;

fn cam() -> Camera {
    Camera {
        target: Vec3::new(5.0, 0.0, -5.0),
        yaw_deg: 180.0,
        pitch_deg: 50.0,
        distance: 20.0,
    }
}

#[test]
fn packed_atlas_reused_when_signatures_unchanged() {
    let atlas = fixture_atlas();
    let entities = vec![
        FakeEntity::creature(1, "mon_zombie", [3, 4, 0]),
        FakeEntity::creature(2, "mon_zombie", [4, 4, 0]),
    ];
    let mut pack = BillboardPack::new();
    let f1 = build_frame_cached(&mut pack, &atlas, &entities, &cam(), 0.0);
    // Both zombies share one signature (same sprite, no
    // overlays, same facing): exactly one compose.
    assert_eq!(pack.cache.misses, 1, "one distinct signature composes once");
    let (hits1, misses1) = (pack.cache.hits, pack.cache.misses);
    let f2 = build_frame_cached(&mut pack, &atlas, &entities, &cam(), 0.0);
    assert_eq!(pack.cache.misses, misses1, "no new composes on an unchanged frame");
    assert!(pack.cache.hits > hits1, "the cache serves the second frame");
    assert!(
        std::rc::Rc::ptr_eq(&f1.packed, &f2.packed),
        "the packed image itself is reused, not re-packed"
    );
    // Change one zombie's sprite: only that signature re-composes.
    let mut changed = entities.clone();
    changed[1].sprite_id = "mon_skeleton".to_string();
    let _f3 = build_frame_cached(&mut pack, &atlas, &changed, &cam(), 0.0);
    assert_eq!(
        pack.cache.misses,
        misses1 + 1,
        "only the changed signature composes (the zombie hits the cache)"
    );
}
