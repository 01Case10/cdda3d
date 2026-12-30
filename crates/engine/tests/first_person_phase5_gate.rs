//! First-person Phase 5 gate: FP build bound + long
//! fence/hedge sightline vs the SW tracer 8192-step limit.
//!
//! The sightline half is CPU-oracle (`treebuild::cast_ray`,
//! the traversal the WGSL mirrors line-for-line): a ray
//! travelling inside a 144-tile fine fence lattice plane
//! (144 * 32 = 4608 fine cells, posts every 16 cells) must
//! reach the end wall — if it needed >8192 steps the cast
//! would return None (step cap) and the far wall would
//! vanish in SW RT. Same for a hedge-density lattice
//! (posts every 4 cells).

use engine::scene_policy::{within_fp_build_radius, FP_BUILD_RADIUS_TILES};
use glam::Vec3;
use treebuild::world::{VoxelCell, VoxelWorld, LIT_LIT};
use treebuild::{build_tree, cast_ray, BuildConfig, TraceMode};

#[test]
fn fp_build_radius_bound() {
    let player = [100, 100, 0];
    assert!(within_fp_build_radius(player, 100, 100));
    assert!(within_fp_build_radius(
        player,
        100 + FP_BUILD_RADIUS_TILES,
        100 - FP_BUILD_RADIUS_TILES
    ));
    assert!(!within_fp_build_radius(
        player,
        100 + FP_BUILD_RADIUS_TILES + 1,
        100
    ));
    assert!(!within_fp_build_radius(
        player,
        100,
        100 - FP_BUILD_RADIUS_TILES - 1
    ));
}

fn lattice_world(post_every: i32, length: i32) -> VoxelWorld {
    let mut world = VoxelWorld::new();
    let cell = VoxelCell {
        color: [0.5, 0.5, 0.5],
        alpha: 1.0,
        material_id: 1,
        lit: LIT_LIT,
        flags: 0,
        sky_exposed: true,
        top_open: true,
        sheltered_shell: false,
    };
    // Fence/hedge plane at y=16, posts every `post_every`
    // fine cells, height 32 (one storey at fine scale).
    for x in 0..length {
        if x % post_every < 2 {
            for z in 0..32 {
                world.set([x, 16, z], cell);
            }
        }
    }
    // End wall the ray must reach.
    for y in 0..32 {
        for z in 0..32 {
            world.set([length, y, z], cell);
        }
    }
    // Ground so the tree has a floor extent.
    for x in (0..length).step_by(64) {
        world.set([x, 0, 0], cell);
    }
    world
}

#[test]
fn long_fence_sightline_within_step_limit() {
    // 144 tiles at fine scale (city width).
    let length = 144 * 32;
    for post_every in [16, 4] {
        let world = lattice_world(post_every, length);
        let built = build_tree(&world, BuildConfig::default()).expect("tree builds");
        // Ray one cell beside the lattice plane, looking
        // along the fence at mid height: empty-cell advances
        // are capped by the neighbouring posts — the worst
        // step-count shape for a fence/hedge sightline.
        let ro = Vec3::new(2.5, 15.5, 16.5)
            - Vec3::new(built.origin[0] as f32, built.origin[1] as f32, built.origin[2] as f32);
        let hit = cast_ray(&built, ro, Vec3::X, length as f32 + 64.0, TraceMode::FirstHit);
        let hit = hit.unwrap_or_else(|| {
            panic!("post_every={post_every}: ray died before end wall (8192-step limit?)")
        });
        assert!(
            hit.dist > (length - 64) as f32,
            "post_every={post_every}: hit at dist {} — stopped early in lattice",
            hit.dist
        );
    }
}
