//! Gate tests for the wall/door tiling plan (2026-11-30, P0/P1):
//! side-face UVs are LEVEL-relative vertically (one texture spans
//! a whole z-level = `blocks_per_z_level` blocks, not one block)
//! and WORLD-anchored horizontally (phase follows the grid, so a
//! run split by a door or a chunk seam does not restart the
//! pattern). These tests fail on the pre-plan mesher, where every
//! block spanned [0,1]^2 on its own (the 3x vertical squash) and
//! u restarted at every quad.

use mesher::block::{Block, Pass};
use mesher::grid::VoxelGrid;
use mesher::mesh::Mesh;
use mesher::mesher::{mesh_greedy, mesh_naive};
use mesher::scale::WorldScale;

fn scale() -> WorldScale {
    WorldScale::default() // 3 blocks per z-level
}

fn textured_block() -> Block {
    Block {
        id: 42,
        color: [0.7, 0.68, 0.62, 1.0],
        pass: Pass::Opaque,
        tex_layers: Some([10, 11, 11, 12]),
    }
}

/// All quads of `mesh` whose world normal is `want` (world space:
/// x = grid x, y = grid z up, z = -grid y), as (v_min, v_max,
/// u_min, u_max, world_y_min, world_y_max).
fn quads_with_normal(mesh: &Mesh, want: [f32; 3]) -> Vec<(f32, f32, f32, f32, f32, f32)> {
    let mut out = Vec::new();
    for quad in mesh.indices.chunks_exact(6) {
        let verts: Vec<usize> = quad[..4].iter().map(|&i| i as usize).collect();
        let n = mesh.normals[verts[0]];
        if (n[0] - want[0]).abs() > 0.5 || (n[1] - want[1]).abs() > 0.5 || (n[2] - want[2]).abs() > 0.5
        {
            continue;
        }
        let (mut u0, mut u1) = (f32::MAX, f32::MIN);
        let (mut v0, mut v1) = (f32::MAX, f32::MIN);
        let (mut y0, mut y1) = (f32::MAX, f32::MIN);
        for &v in &verts {
            let [u, vv] = mesh.uvs[v];
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(vv);
            v1 = v1.max(vv);
            let y = mesh.positions[v][1];
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        out.push((v0, v1, u0, u1, y0, y1));
    }
    out
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn gate_tiling_column_v_spans_level_not_block() {
    // A 1x1 column two levels tall (6 blocks). Each block's +X
    // side face must sample its THIRD of the level's texture:
    // bottom block of a level v in [2/3, 1], middle [1/3, 2/3],
    // top [0, 1/3]; the second level repeats the same bands.
    let mut grid = VoxelGrid::new([1, 1, 6]);
    grid.fill(textured_block());
    let naive = mesh_naive(&grid, [0, 0, 0], grid.size, scale());
    let mesh = &naive.meshes[Pass::Opaque.index()];
    let quads = quads_with_normal(mesh, [1.0, 0.0, 0.0]); // world +X
    assert_eq!(quads.len(), 6, "one +X quad per block (naive)");
    for &(v0, v1, _u0, _u1, y0, y1) in &quads {
        let z = y0 as i32; // block z == world y at block_size 1
        assert!(close(y1 - y0, 1.0), "naive quad is one block tall");
        let frac = (z % 3) as f32 / 3.0;
        let want_v1 = 1.0 - frac; // top edge of this block
        let want_v0 = want_v1 - 1.0 / 3.0; // bottom edge
        assert!(
            close(v0, want_v0) && close(v1, want_v1),
            "block z={z}: v range [{v0}, {v1}] must be the level band [{want_v0}, {want_v1}] \
             (one texture per z-level, not per block)"
        );
    }
}

#[test]
fn gate_tiling_u_is_world_anchored_across_a_gap() {
    // Two isolated blocks at grid x = 0 and x = 3. Their south
    // faces (world -Z normal; grid +Y side) must carry u following
    // the world: [0,1] and [3,4]. Per-quad anchoring would give
    // [0,1] for both and restart the pattern after the gap.
    let mut grid = VoxelGrid::new([4, 1, 1]);
    grid.set(0, 0, 0, textured_block());
    grid.set(3, 0, 0, textured_block());
    for (label, meshes) in [
        ("naive", mesh_naive(&grid, [0, 0, 0], grid.size, scale())),
        ("greedy", mesh_greedy(&grid, [0, 0, 0], grid.size, scale())),
    ] {
        let mesh = &meshes.meshes[Pass::Opaque.index()];
        // World -Z normal == grid +Y face (south face of the run).
        let quads = quads_with_normal(mesh, [0.0, 0.0, -1.0]);
        assert_eq!(quads.len(), 2, "{label}: one south quad per block");
        let mut us: Vec<(f32, f32)> = quads.iter().map(|q| (q.2, q.3)).collect();
        us.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        assert!(
            close(us[0].0, 0.0) && close(us[0].1, 1.0),
            "{label}: block at x=0 has u [{}, {}], want [0, 1]",
            us[0].0,
            us[0].1
        );
        assert!(
            close(us[1].0, 3.0) && close(us[1].1, 4.0),
            "{label}: block at x=3 has u [{}, {}], want [3, 4] (world-anchored phase)",
            us[1].0,
            us[1].1
        );
    }
}

#[test]
fn gate_tiling_greedy_wall_one_texture_per_level() {
    // A 6-long, one-level-tall wall run: greedy merges the south
    // face into ONE quad whose v spans exactly [0, 1] (one texture
    // for the level) and u spans [0, 6] (one repeat per tile,
    // world-anchored). The pre-plan mesher gave v span 3 (one
    // texture per block, squashed).
    let mut grid = VoxelGrid::new([6, 1, 3]);
    grid.fill(textured_block());
    let greedy = mesh_greedy(&grid, [0, 0, 0], grid.size, scale());
    let mesh = &greedy.meshes[Pass::Opaque.index()];
    let quads = quads_with_normal(mesh, [0.0, 0.0, -1.0]);
    assert_eq!(quads.len(), 1, "greedy merges the run into one quad");
    let (v0, v1, u0, u1, ..) = quads[0];
    assert!(
        close(v0, 0.0) && close(v1, 1.0),
        "merged wall v [{v0}, {v1}] must span exactly one texture (the level)"
    );
    assert!(
        close(u0, 0.0) && close(u1, 6.0),
        "merged wall u [{u0}, {u1}] must span the 6 tiles"
    );
}
