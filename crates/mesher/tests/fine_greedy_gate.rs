//! Greedy fine meshing gate (perf Slice 1, 2026-12-29).
//!
//! The fine mesher must merge coplanar adjacent visible faces
//! with identical rendered attributes into rectangles, while
//! covering EXACTLY the same unit faces with the same
//! per-face attributes as the naive per-cell mesher:
//!
//! - a wall-panel box (20 wide x 64 tall, face-flat colour,
//!   palette layer word) collapses from 3,904 unit faces to a
//!   few dozen quads, with identical covered-face set and
//!   surface area;
//! - no merged quad crosses a light-bake zone boundary (the
//!   per-vertex bake rounds vertex positions to tile corners,
//!   so a quad spanning the half-tile rounding boundary would
//!   change bake interpolation): panel front-face quads split
//!   at fine x = 15/16 exactly;
//! - emissive-marker (alpha 1.65 dormant source) and
//!   translucent (codes 5/6 alphas, transparent pass) cells
//!   never merge with plain cells, and translucent cells merge
//!   only with identical colour/alpha;
//! - a real-texture-layer box merges with world-anchored UVs
//!   that stay affine (corner UVs equal the per-cell mapping
//!   at the rectangle corners);
//! - a slope staircase keeps per-corner normals: top faces
//!   whose corner normals vary are NOT merged away.

use std::collections::HashSet;

use mesher::block::{
    Block, Pass, SOURCE_POTENTIAL_ALPHA, TRANSLUCENT_GLASS_ALPHA, TRANSLUCENT_VOLUME_ALPHA,
};
use mesher::chunk::ChunkMap;
use mesher::fine::{mesh_chunk_fine, FineLayer, FineVolume, FINE};
use mesher::mesh::encode_palette_layer;
use mesher::scale::WorldScale;

fn blk(id: u32, color: [f32; 4], pass: Pass, tex: Option<[u32; 4]>) -> Block {
    Block {
        id,
        color,
        pass,
        tex_layers: tex,
    }
}

/// Empty coarse world, one chunk, one level; fine volumes are
/// inserted directly so the fixture geometry is exact.
fn world() -> (ChunkMap, FineLayer) {
    let mut map = ChunkMap::new(WorldScale::default());
    map.add_chunk([0, 0], 1);
    (map, FineLayer::default())
}

fn fill_box(
    vol: &mut FineVolume,
    x: std::ops::Range<i32>,
    y: std::ops::Range<i32>,
    z: std::ops::Range<i32>,
    block: Block,
) {
    for fz in z {
        for ly in y.clone() {
            for lx in x.clone() {
                vol.set(lx, ly, fz - vol.z0, Some(block));
            }
        }
    }
}

/// Expand every quad of a pass mesh (fine scale: 1/32 block
/// units) to the set of unit faces `(cell, di)` it covers,
/// asserting no overlap (expanded count == set size).
/// World -> grid is the inverse (x, z, -y) rotation; fine
/// cell = round(grid * 32).
fn covered(mesh: &mesher::mesh::Mesh) -> HashSet<([i32; 3], usize)> {
    let mut set = HashSet::new();
    let mut expanded = 0usize;
    for quad in mesh.indices.chunks_exact(6) {
        let n = mesh.normals[quad[0] as usize];
        // Only axis normals appear in the fixtures that use
        // this expansion (slope fixture checks separately).
        let gn = [n[0], -n[2], n[1]];
        let (axis, di) = if gn[0] > 0.5 {
            (0, 0)
        } else if gn[0] < -0.5 {
            (0, 1)
        } else if gn[1] > 0.5 {
            (1, 2)
        } else if gn[1] < -0.5 {
            (1, 3)
        } else if gn[2] > 0.5 {
            (2, 4)
        } else {
            assert!(gn[2] < -0.5, "non-axis normal {n:?} in expansion fixture");
            (2, 5)
        };
        let pts: Vec<[i32; 3]> = quad[..4]
            .iter()
            .map(|&i| {
                let p = mesh.positions[i as usize];
                let g = [p[0], -p[2], p[1]];
                [
                    (g[0] * FINE as f32).round() as i32,
                    (g[1] * FINE as f32).round() as i32,
                    (g[2] * FINE as f32).round() as i32,
                ]
            })
            .collect();
        let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
        let (u, v) = (others[0], others[1]);
        let u_min = pts.iter().map(|p| p[u]).min().unwrap();
        let u_max = pts.iter().map(|p| p[u]).max().unwrap();
        let v_min = pts.iter().map(|p| p[v]).min().unwrap();
        let v_max = pts.iter().map(|p| p[v]).max().unwrap();
        for uu in u_min..u_max {
            for vv in v_min..v_max {
                let mut cell = [0i32; 3];
                cell[axis] = if di % 2 == 0 {
                    pts[0][axis] - 1
                } else {
                    pts[0][axis]
                };
                cell[u] = uu;
                cell[v] = vv;
                set.insert((cell, di));
                expanded += 1;
            }
        }
    }
    assert_eq!(expanded, set.len(), "merged quads must not overlap");
    set
}

/// Brute-force visible unit faces of an axis-aligned solid
/// box of fine cells (all neighbours outside the box are air).
fn box_faces(
    x: std::ops::Range<i32>,
    y: std::ops::Range<i32>,
    z: std::ops::Range<i32>,
) -> HashSet<([i32; 3], usize)> {
    let mut set = HashSet::new();
    for fz in z.clone() {
        for fy in y.clone() {
            for fx in x.clone() {
                if fx == x.start {
                    set.insert(([fx, fy, fz], 1));
                }
                if fx == x.end - 1 {
                    set.insert(([fx, fy, fz], 0));
                }
                if fy == y.start {
                    set.insert(([fx, fy, fz], 3));
                }
                if fy == y.end - 1 {
                    set.insert(([fx, fy, fz], 2));
                }
                if fz == z.start {
                    set.insert(([fx, fy, fz], 5));
                }
                if fz == z.end - 1 {
                    set.insert(([fx, fy, fz], 4));
                }
            }
        }
    }
    set
}

#[test]
fn wall_panel_merges_to_rectangles_covering_same_faces() {
    let (map, mut layer) = world();
    // W1-like panel: 20 wide, 8 thick, 64 tall, face-flat
    // colour carried as a palette layer word (the stamped
    // prop form) plus the same RGB as flat colour.
    let word = encode_palette_layer(7, 42);
    let panel = blk(
        500,
        [0.8, 0.75, 0.7, 1.0],
        Pass::Opaque,
        Some([word, word, word, word]),
    );
    let mut vol = FineVolume::new((0, 0), 0, 96);
    fill_box(&mut vol, 6..26, 12..20, 0..64, panel);
    layer.insert(vol);

    let meshes = mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), true)
        .expect("chunk meshes");
    let want = box_faces(6..26, 12..20, 0..64);
    assert_eq!(want.len(), 3904, "fixture unit-face count");
    let got = covered(meshes.get(Pass::Opaque));
    assert_eq!(got, want, "merged quads cover exactly the naive faces");
    let quads = meshes.get(Pass::Opaque).quad_count();
    assert!(
        quads <= 40,
        "panel must collapse to a few dozen quads, got {quads} (naive 3904)"
    );
    // Every vertex keeps the panel colour, palette word and
    // unit occlusion (open air around the panel).
    let mesh = meshes.get(Pass::Opaque);
    assert!(mesh.colors.iter().all(|c| *c == panel.color));
    assert!(mesh.layers.iter().all(|l| *l == word));
    assert!(
        mesh.tex_occlusion.iter().all(|o| *o == 1.0),
        "open panel faces keep occlusion 1.0"
    );

    // Bake-zone split: front face (+Y/south, plane fy=20)
    // quads must not span across the half-tile rounding
    // boundary at fine x=16 with width > 1 crossing it; the
    // exact split is [6,15] [15,16] [16,26].
    let mut front_spans: Vec<(i32, i32)> = Vec::new();
    for quad in mesh.indices.chunks_exact(6) {
        let n = mesh.normals[quad[0] as usize];
        if n != [0.0, 0.0, -1.0] {
            continue; // +Y grid (south) is -Z world
        }
        let xs: Vec<i32> = quad[..4]
            .iter()
            .map(|&i| (mesh.positions[i as usize][0] * FINE as f32).round() as i32)
            .collect();
        front_spans.push((*xs.iter().min().unwrap(), *xs.iter().max().unwrap()));
    }
    front_spans.sort_unstable();
    assert_eq!(
        front_spans,
        vec![(6, 15), (15, 16), (16, 26)],
        "front face splits at the bake rounding boundary"
    );
}

#[test]
fn emissive_and_translucent_codes_never_merge_across() {
    let (map, mut layer) = world();
    let plain = blk(501, [0.5, 0.5, 0.5, 1.0], Pass::Opaque, None);
    let mut dormant = plain;
    dormant.color[3] = SOURCE_POTENTIAL_ALPHA; // code 3
    let glass = blk(
        502,
        [0.6, 0.8, 0.9, TRANSLUCENT_GLASS_ALPHA],
        Pass::Transparent,
        None,
    );
    let water = blk(
        503,
        [0.2, 0.4, 0.8, TRANSLUCENT_VOLUME_ALPHA],
        Pass::Transparent,
        None,
    );
    let mut vol = FineVolume::new((0, 0), 0, 96);
    // Plain slab with a dormant-source stripe embedded in its
    // front row: the stripe faces must stay separate quads
    // carrying the marker alpha.
    fill_box(&mut vol, 4..28, 8..16, 0..32, plain);
    fill_box(&mut vol, 12..20, 15..16, 8..24, dormant);
    // Glass pane beside a water volume (different alpha and
    // colour): each merges within itself, never across.
    fill_box(&mut vol, 4..20, 24..25, 0..32, glass);
    fill_box(&mut vol, 20..28, 24..25, 0..32, water);
    layer.insert(vol);

    let meshes = mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), true)
        .expect("chunk meshes");
    let opaque = meshes.get(Pass::Opaque);
    let marker_quads = opaque
        .indices
        .chunks_exact(6)
        .filter(|q| (opaque.colors[q[0] as usize][3] - SOURCE_POTENTIAL_ALPHA).abs() < 0.01)
        .count();
    assert!(marker_quads >= 1, "dormant stripe faces exist");
    // No opaque quad mixes marker and plain alphas.
    for q in opaque.indices.chunks_exact(6) {
        let alphas: HashSet<u32> = q[..4]
            .iter()
            .map(|&i| opaque.colors[i as usize][3].to_bits())
            .collect();
        assert_eq!(alphas.len(), 1, "quad mixes alphas");
    }
    let trans = meshes.get(Pass::Transparent);
    for q in trans.indices.chunks_exact(6) {
        let alphas: HashSet<u32> = q[..4]
            .iter()
            .map(|&i| trans.colors[i as usize][3].to_bits())
            .collect();
        assert_eq!(alphas.len(), 1, "translucent quad mixes code 5/6 alphas");
    }
    // Glass front face (16x32 unit faces) merges to <= 3 quads
    // (bake-zone split), water front (8x32) likewise.
    let front = |alpha: f32| {
        trans
            .indices
            .chunks_exact(6)
            .filter(|q| {
                trans.normals[q[0] as usize] == [0.0, 0.0, -1.0]
                    && (trans.colors[q[0] as usize][3] - alpha).abs() < 0.01
            })
            .count()
    };
    assert!(
        front(TRANSLUCENT_GLASS_ALPHA) <= 3,
        "glass pane front merges, got {}",
        front(TRANSLUCENT_GLASS_ALPHA)
    );
    assert!(
        front(TRANSLUCENT_VOLUME_ALPHA) <= 3,
        "water front merges, got {}",
        front(TRANSLUCENT_VOLUME_ALPHA)
    );
}

#[test]
fn textured_box_merges_with_affine_world_uvs() {
    let (map, mut layer) = world();
    // Real texture layers [top, side_x, side_y, bottom].
    let tex = blk(504, [1.0, 1.0, 1.0, 1.0], Pass::Opaque, Some([10, 11, 12, 13]));
    let mut vol = FineVolume::new((1, 0), 0, 96);
    fill_box(&mut vol, 2..30, 10..22, 0..48, tex);
    layer.insert(vol);
    let meshes = mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), true)
        .expect("chunk meshes");
    let mesh = meshes.get(Pass::Opaque);
    assert!(
        mesh.quad_count() <= 60,
        "textured box merges, got {} quads",
        mesh.quad_count()
    );
    // South face (side_y layer 12): u = absolute grid x in
    // block units, v = 1 - z_block/3. Every south vertex UV
    // must equal that affine mapping at its own position —
    // exactly what per-cell quads would sample.
    let mut checked = 0;
    for (i, n) in mesh.normals.iter().enumerate() {
        if *n == [0.0, 0.0, -1.0] {
            assert_eq!(mesh.layers[i], 12);
            let p = mesh.positions[i];
            let want = [p[0], 1.0 - p[1] / 3.0];
            let got = mesh.uvs[i];
            assert!(
                (got[0] - want[0]).abs() < 1e-6 && (got[1] - want[1]).abs() < 1e-6,
                "south UV {got:?} != affine {want:?} at {p:?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn slope_staircase_keeps_per_corner_normals() {
    let (map, mut layer) = world();
    let rock = blk(505, [0.45, 0.42, 0.4, 1.0], Pass::Opaque, None);
    let mut vol = FineVolume::new((0, 0), 0, 96);
    // Staircase rising eastward: column height 8 + lx/2.
    for lx in 0..32 {
        let h = 8 + lx / 2;
        fill_box(&mut vol, lx..lx + 1, 8..24, 0..h, rock);
    }
    layer.insert(vol);
    let meshes = mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), true)
        .expect("chunk meshes");
    let mesh = meshes.get(Pass::Opaque);
    // Some top-face vertices carry tilted (non-axis) normals:
    // slope shading survived merging.
    let tilted = mesh
        .normals
        .iter()
        .filter(|n| n[1] > 0.5 && n[1] < 0.999)
        .count();
    assert!(tilted > 0, "slope top normals must stay tilted");
    // Total area still equals the naive staircase area:
    // top 32*16 + bottom 32*16 + south/north profiles
    // sum(h)*2 + west 8*16 + east 23*16 + risers 15*16,
    // all in fine cells, scaled by (1/32)^2.
    let profile: i32 = (0..32).map(|lx| 8 + lx / 2).sum();
    let fine_area = 32 * 16 * 2 + profile * 2 + 8 * 16 + 23 * 16 + 15 * 16;
    let want = fine_area as f32 / (FINE * FINE) as f32;
    let got = mesh.surface_area();
    assert!(
        (got - want).abs() < 1e-4,
        "staircase area {got} != naive {want}"
    );
}

#[test]
fn destroying_wall_tile_leaves_no_ghost_and_exposes_neighbours() {
    // Joey 2026-12-29: "Ensure destroying a wall still works
    // after this." Three composed wall panels in a row
    // (tiles 0,1,2; panel spans the full tile width so the
    // internal end faces are culled), then the middle tile
    // is destroyed (its fine volume removed, as a terrain
    // change to rubble/open does) and the chunk remeshed.
    // The merged mesh must contain no ghost geometry in the
    // destroyed tile and must expose both neighbours' end
    // faces in full — no missing faces where merged quads
    // spanned the destroyed tile's adjacency.
    let (map, mut layer) = world();
    let word = encode_palette_layer(7, 42);
    let panel = blk(
        500,
        [0.8, 0.75, 0.7, 1.0],
        Pass::Opaque,
        Some([word, word, word, word]),
    );
    for tx in 0..3 {
        let mut vol = FineVolume::new((tx, 0), 0, 96);
        fill_box(&mut vol, 0..32, 12..20, 0..64, panel);
        layer.insert(vol);
    }
    let before = mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), true)
        .expect("chunk meshes");
    // Internal end faces culled: covered set is the union
    // box 0..96 wide, and it is merged (not per-cell).
    assert_eq!(
        covered(before.get(Pass::Opaque)),
        box_faces(0..96, 12..20, 0..64)
    );
    assert!(
        before.get(Pass::Opaque).quad_count() < 200,
        "run merges before destruction, got {}",
        before.get(Pass::Opaque).quad_count()
    );

    // Destroy the middle tile.
    assert_eq!(layer.remove_tile((1, 0)), 1);
    let after = mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), true)
        .expect("chunk meshes");
    let got = covered(after.get(Pass::Opaque));
    let mut want = box_faces(0..32, 12..20, 0..64);
    want.extend(box_faces(64..96, 12..20, 0..64));
    assert_eq!(got, want, "no ghost, neighbours fully exposed");
    assert!(
        got.iter().all(|(cell, _)| !(32..64).contains(&cell[0])),
        "no covered face inside the destroyed tile"
    );
    // The newly exposed end faces are present as merged
    // rectangles (bake-zone split along y: 3 quads each),
    // not missing and not per-cell.
    let mesh = after.get(Pass::Opaque);
    let end_quads = |nx: f32, plane_x: f32| {
        mesh.indices
            .chunks_exact(6)
            .filter(|q| {
                mesh.normals[q[0] as usize] == [nx, 0.0, 0.0]
                    && (mesh.positions[q[0] as usize][0] - plane_x).abs() < 1e-6
            })
            .count()
    };
    assert_eq!(end_quads(1.0, 1.0), 3, "left neighbour end face exposed");
    assert_eq!(end_quads(-1.0, 2.0), 3, "right neighbour end face exposed");

    // Corner destruction: L of three panels, remove the
    // corner tile; both arms expose their end faces.
    let (map, mut layer) = world();
    for tile in [(0, 0), (1, 0), (0, 1)] {
        let mut vol = FineVolume::new(tile, 0, 96);
        if tile == (0, 1) {
            // North arm panel runs along y.
            fill_box(&mut vol, 12..20, 0..32, 0..64, panel);
        } else {
            fill_box(&mut vol, 0..32, 12..20, 0..64, panel);
        }
        layer.insert(vol);
    }
    assert_eq!(layer.remove_tile((0, 0)), 1);
    let after = mesh_chunk_fine(&map, &layer, [0, 0], WorldScale::default(), true)
        .expect("chunk meshes");
    let got = covered(after.get(Pass::Opaque));
    let mut want = box_faces(32..64, 12..20, 0..64);
    want.extend(box_faces(12..20, 32..64, 0..64));
    assert_eq!(got, want, "corner destroyed: arms exposed, no ghost");
}
