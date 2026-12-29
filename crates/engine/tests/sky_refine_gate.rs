//! Sky-factor refine corner coverage (perf-greedy-meshing
//! 2026-12-29): `refine_sky_factor_alpha` must assign the
//! factor to ALL FOUR quad corners. Quad indices are
//! [0, 1, 2, 0, 2, 3]; reading quad[..4] duplicates corner 0
//! and leaves corner 3 at alpha 1.0 — a sky-factor gradient
//! across every quad, invisible at naive per-cell size and
//! striped across greedy rectangles (sheltered interior wall
//! faces banded per tile in the equivalence captures).

use std::collections::HashSet;

use engine::frame::{BakeMode, LightingScene, SkyExposure};
use engine::scene_prep::refine_sky_factor_alpha;
use mesher::block::Pass;
use mesher::mesh::PassMeshes;
use mesher::scale::WorldScale;

#[test]
fn sky_refine_assigns_all_four_corners() {
    // One opaque quad: a +Y-facing wall face in tile (0, 0)
    // (world = (x, z, -y), so the face plane is z_world =
    // -0.375, normal (0, 0, -1) is grid +Y; the solid tile
    // behind the centre is (0, -1, 0), so the sample tile in
    // front is (0, 0, 0)).
    let mut meshes = PassMeshes::default();
    let mesh = &mut meshes.meshes[Pass::Opaque.index()];
    mesh.push_quad(
        [
            [0.2, 0.0, -0.375],
            [0.8, 0.0, -0.375],
            [0.8, 1.0, -0.375],
            [0.2, 1.0, -0.375],
        ],
        [0.0, 0.0, -1.0],
        [0.5, 0.5, 0.5, 1.0],
    );
    let lit = LightingScene {
        grid: lighting::LightGrid::new([0, 0, 0], [4, 4, 1]),
        env: lighting::Environment::neutral(),
        min_game_z: 0,
        bake_mode: BakeMode::PerVertex,
        sky_exposure: Some(SkyExposure {
            sheltered: HashSet::from([[0, 0, 0]]),
        }),
    };
    refine_sky_factor_alpha(&mut meshes, &lit, WorldScale::default());
    let alphas: Vec<f32> = meshes.meshes[Pass::Opaque.index()]
        .colors
        .iter()
        .map(|c| c[3])
        .collect();
    assert_eq!(
        alphas,
        vec![0.0, 0.0, 0.0, 0.0],
        "every corner takes the sheltered factor 0, corner 3 included"
    );
}
