//! Voxel world -> BLAS triangle geometry.
//!
//! The hardware pipeline traces triangles, not the 64-tree, so the
//! scene is the exposed voxel faces of the same `VoxelWorld` the
//! software tracer consumes: one quad (two triangles) per visible
//! face, with a per-face record the closest-hit shader shades from.
//! Face visibility mirrors `mesher::mesher::face_visible` exactly
//! (opaque hidden only by opaque; cutout/transparent hidden by
//! opaque or by an identical material), and `LIT_BLANK` cells are
//! excluded, matching the tree builder.
//!
//! Coordinates stay in grid space `(x = east, y = south, z = up)`,
//! the space `treebuild::render::RtCamera` already works in, so the
//! camera converts exactly once (in the engine, as today) and this
//! crate never re-derives it.
//!
//! Determinism: cells are sorted by position before emission, so
//! primitive indices (and therefore `primitive_index / 2` face
//! lookups) are stable across runs despite `VoxelWorld` being a
//! hash map.

use treebuild::world::{
    VoxelCell, VoxelWorld, FLAG_CUTOUT, FLAG_MEMORIZED, FLAG_SHELTERED_SHELL, FLAG_SKY_EXPOSED,
    FLAG_TOP_OPEN,
    FLAG_TRANSPARENT, LIT_BLANK, LIT_MEMORIZED,
};

/// Face directions in grid space, same order as the mesher:
/// 0:+X 1:-X 2:+Y(south) 3:-Y(north) 4:+Z(up) 5:-Z(down).
pub const FACE_DIRS: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

/// Quad corners per direction, counter-clockwise seen from outside
/// the unit cube (the mesher's `FACE_CORNERS`, grid space). The RT
/// pipeline does not cull by winding (ray flags 0), so this only
/// needs to tile the face; the shading normal comes from the face
/// record, not the winding.
const FACE_CORNERS: [[[f32; 3]; 4]; 6] = [
    // +X
    [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]],
    // -X
    [[0., 1., 0.], [0., 0., 0.], [0., 0., 1.], [0., 1., 1.]],
    // +Y (south)
    [[1., 1., 0.], [0., 1., 0.], [0., 1., 1.], [1., 1., 1.]],
    // -Y (north)
    [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
    // +Z (up)
    [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
    // -Z (down)
    [[0., 1., 0.], [1., 1., 0.], [1., 0., 0.], [0., 0., 0.]],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    Opaque,
    Cutout,
    Transparent,
}

fn pass_of(cell: &VoxelCell) -> Pass {
    if cell.flags & FLAG_TRANSPARENT != 0 {
        Pass::Transparent
    } else if cell.flags & FLAG_CUTOUT != 0 {
        Pass::Cutout
    } else {
        Pass::Opaque
    }
}

/// The mesher's face-visibility rule, restated on `VoxelCell`
/// flags/material ids (see module docs).
fn face_visible(src: &VoxelCell, neighbor: Option<&VoxelCell>) -> bool {
    let Some(neighbor) = neighbor else {
        return true;
    };
    if neighbor.lit == LIT_BLANK {
        // Blank cells are excluded from the scene, so the face
        // against one is exposed.
        return true;
    }
    match pass_of(src) {
        Pass::Opaque => pass_of(neighbor) != Pass::Opaque,
        Pass::Cutout | Pass::Transparent => {
            pass_of(neighbor) != Pass::Opaque && neighbor.material_id != src.material_id
        }
    }
}

/// One exposed voxel face: everything the closest-hit shader needs
/// that the triangle itself cannot carry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceRecord {
    /// Grid-space outward normal (axis unit vector).
    pub normal: [f32; 3],
    /// Albedo + alpha (the cell's flat color; the texture spec,
    /// when present, overrides it in the closest-hit shader —
    /// the same fallback rule as the software tracer).
    pub color: [f32; 4],
    pub material_id: u32,
    /// Protocol `LitLevel` of the owning cell.
    pub lit: u8,
    /// `FLAG_*` bits of the owning cell.
    pub flags: u32,
    /// Owning cell position (its world's cell coords).
    pub cell: [i32; 3],
    /// Owning cell's min corner in coarse grid space
    /// (`cell * cell_size`); the texture UV/blend math reads it
    /// as the software shader's `voxel_min`.
    pub cell_min: [f32; 3],
    /// Cell edge length in coarse grid units: 1.0 for the
    /// coarse world, 1/32 for the fine (prop) world.
    pub cell_size: f32,
    /// Occupancy-AO count 0..=4: the SW tracer's shade() probes
    /// the four cells diagonally outside the face
    /// (center = voxel_min + n + 0.5, +/- tangents) against the
    /// coarse tree; computed CPU-side here against the coarse
    /// world (non-blank, non-transparent = occluding, mirroring
    /// point_occluded) so the shader needs no extra rays.
    pub ao_occ: u32,
}

/// Fine-world cell scale: `mesher::fine::FINE` fine cells span
/// one coarse cell on every axis (the software two-tree trace
/// maps fine hits back by the same 1/32).
pub const FINE_CELL_SIZE: f32 = 1.0 / 32.0;

/// Chunk edge in coarse tiles (`mesher::chunk::CHUNK_W/H`):
/// geometry is grouped into 12x12-tile chunks, one BLAS each,
/// so scene rebuilds reuse unchanged chunks' BLAS by content
/// hash instead of rebuilding the whole scene.
pub const CHUNK_TILES: i32 = 12;

/// One chunk's contiguous ranges in the flat arrays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HwChunk {
    pub coord: [i32; 2],
    pub fine: bool,
    /// TLAS instance mask: 1 = opaque/cutout, 2 = transparent
    /// (SW two-trace overlay: primary+shadow rays take mask 1,
    /// the transparent overlay trace takes mask 2).
    pub mask: u8,
    pub face_start: usize,
    pub face_count: usize,
    pub vertex_start: usize,
    pub vertex_count: usize,
    pub index_start: usize,
    pub index_count: usize,
}

/// Indexed triangle geometry grouped by chunk, plus the
/// per-face side table. A hit's face is
/// `faces[chunk.face_start + primitive_index / 2]` for the
/// chunk instance that was hit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HwGeometry {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub faces: Vec<FaceRecord>,
    pub chunks: Vec<HwChunk>,
    /// Non-blank cells that contributed (or could have
    /// contributed) faces.
    pub cells: usize,
}

impl HwGeometry {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }
}

/// Extract the exposed-face geometry of `world`.
pub fn geometry_from_world(world: &VoxelWorld) -> HwGeometry {
    let mut out = HwGeometry::default();
    extract_world(world, world, 1.0, &mut out);
    out
}

/// Extract coarse + fine worlds into one BLAS geometry: the
/// hardware form of the software two-tree trace. Fine faces
/// (prop models) land at 1/32 scale in coarse grid space;
/// visibility is resolved within each world (a fine face
/// against a coarse solid is emitted and depth-occluded, where
/// the two-tree trace would cull it by nearest-hit — same
/// image, more triangles).
pub fn geometry_from_worlds(coarse: &VoxelWorld, fine: Option<&VoxelWorld>) -> HwGeometry {
    let mut out = HwGeometry::default();
    extract_world(coarse, coarse, 1.0, &mut out);
    if let Some(fine) = fine {
        extract_world(fine, coarse, FINE_CELL_SIZE, &mut out);
    }
    out
}

fn chunk_coord(pos: [i32; 3], cell_size: f32) -> [i32; 2] {
    // Chunk in coarse tiles: coarse cell pos is tiles, fine
    // cell pos is 1/32 tiles (divisor 12 * 32).
    let divisor = (CHUNK_TILES as f32 / cell_size) as i32;
    [pos[0].div_euclid(divisor), pos[1].div_euclid(divisor)]
}

fn ao_occ(coarse: &VoxelWorld, cell_min: [f32; 3], dir: [i32; 3]) -> u32 {
    let n = [dir[0] as f32, dir[1] as f32, dir[2] as f32];
    let center = [
        cell_min[0] + n[0] + 0.5,
        cell_min[1] + n[1] + 0.5,
        cell_min[2] + n[2] + 0.5,
    ];
    let (t1, t2): ([f32; 3], [f32; 3]) = if dir[0] != 0 {
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0])
    } else if dir[1] != 0 {
        ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])
    } else {
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
    };
    let mut occ = 0;
    for t in [t1, t2] {
        for sign in [1.0f32, -1.0] {
            let p = [
                (center[0] + sign * t[0]).floor() as i32,
                (center[1] + sign * t[1]).floor() as i32,
                (center[2] + sign * t[2]).floor() as i32,
            ];
            if let Some(cell) = coarse.get(p) {
                if cell.lit != LIT_BLANK && cell.flags & FLAG_TRANSPARENT == 0 {
                    occ += 1;
                }
            }
        }
    }
    occ
}

fn extract_world(world: &VoxelWorld, coarse: &VoxelWorld, cell_size: f32, out: &mut HwGeometry) {
    let mut cells: Vec<([i32; 3], VoxelCell)> = world
        .iter()
        .filter(|(_, cell)| cell.lit != LIT_BLANK)
        .map(|(pos, cell)| (*pos, *cell))
        .collect();
    // Hash-map order must not leak into primitive indices;
    // chunk-major order keeps each chunk's faces/vertices/
    // indices contiguous for its BLAS.
    cells.sort_by_key(|(pos, cell)| {
        (
            chunk_coord(*pos, cell_size),
            u8::from(cell.flags & FLAG_TRANSPARENT != 0),
            *pos,
        )
    });

    out.cells += cells.len();
    let fine = cell_size != 1.0;
    let mut current: Option<HwChunk> = None;
    for (pos, cell) in &cells {
        let coord = chunk_coord(*pos, cell_size);
        let mask = if cell.flags & FLAG_TRANSPARENT != 0 {
            2
        } else {
            1
        };
        if current.map(|c| (c.coord, c.mask)) != Some((coord, mask)) {
            if let Some(chunk) = current.take() {
                if chunk.face_count > 0 {
                    out.chunks.push(chunk);
                }
            }
            current = Some(HwChunk {
                coord,
                fine,
                mask,
                face_start: out.faces.len(),
                face_count: 0,
                vertex_start: out.positions.len(),
                vertex_count: 0,
                index_start: out.indices.len(),
                index_count: 0,
            });
        }
        for (di, dir) in FACE_DIRS.iter().enumerate() {
            let neighbor_pos = [pos[0] + dir[0], pos[1] + dir[1], pos[2] + dir[2]];
            if !face_visible(cell, world.get(neighbor_pos)) {
                continue;
            }
            let base = out.positions.len() as u32;
            for corner in FACE_CORNERS[di] {
                out.positions.push([
                    (pos[0] as f32 + corner[0]) * cell_size,
                    (pos[1] as f32 + corner[1]) * cell_size,
                    (pos[2] as f32 + corner[2]) * cell_size,
                ]);
            }
            out.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            out.faces.push(FaceRecord {
                normal: [dir[0] as f32, dir[1] as f32, dir[2] as f32],
                color: [cell.color[0], cell.color[1], cell.color[2], cell.alpha],
                material_id: cell.material_id,
                lit: cell.lit,
                // Same flag assembly as treebuild's SideEntry::from_cell.
                flags: cell.flags
                    | if cell.lit == LIT_MEMORIZED {
                        FLAG_MEMORIZED
                    } else {
                        0
                    }
                    | if cell.sky_exposed {
                        FLAG_SKY_EXPOSED
                    } else {
                        0
                    }
                    | if cell.top_open { FLAG_TOP_OPEN } else { 0 }
                    | if cell.sheltered_shell {
                        FLAG_SHELTERED_SHELL
                    } else {
                        0
                    },
                cell: *pos,
                cell_min: [
                    pos[0] as f32 * cell_size,
                    pos[1] as f32 * cell_size,
                    pos[2] as f32 * cell_size,
                ],
                cell_size,
                ao_occ: ao_occ(
                    coarse,
                    [
                        pos[0] as f32 * cell_size,
                        pos[1] as f32 * cell_size,
                        pos[2] as f32 * cell_size,
                    ],
                    *dir,
                ),
            });
            let chunk = current.as_mut().expect("chunk open");
            chunk.face_count += 1;
            chunk.vertex_count += 4;
            chunk.index_count += 6;
        }
    }
    if let Some(chunk) = current.take() {
        if chunk.face_count > 0 {
            out.chunks.push(chunk);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use treebuild::world::{FLAG_MEMORIZED, LIT_LIT};

    fn cell(material_id: u32) -> VoxelCell {
        VoxelCell::new([0.5, 0.25, 0.125], material_id)
    }

    #[test]
    fn lone_cube_has_six_faces() {
        let mut world = VoxelWorld::new();
        world.set([0, 0, 0], cell(1));
        let geo = geometry_from_world(&world);
        assert_eq!(geo.cells, 1);
        assert_eq!(geo.faces.len(), 6);
        assert_eq!(geo.triangle_count(), 12);
        assert_eq!(geo.positions.len(), 24);
        // Every face record points back at the one cell, and the
        // six normals are the six axis directions.
        let mut normals: Vec<[i32; 3]> = geo
            .faces
            .iter()
            .map(|f| [f.normal[0] as i32, f.normal[1] as i32, f.normal[2] as i32])
            .collect();
        normals.sort();
        let mut dirs = FACE_DIRS.to_vec();
        dirs.sort();
        assert_eq!(normals, dirs);
        assert!(geo.faces.iter().all(|f| f.cell == [0, 0, 0]));
    }

    #[test]
    fn adjacent_opaque_cubes_share_no_internal_face() {
        let mut world = VoxelWorld::new();
        world.set([0, 0, 0], cell(1));
        world.set([1, 0, 0], cell(2));
        let geo = geometry_from_world(&world);
        // 6 + 6 - 2 hidden internal faces.
        assert_eq!(geo.faces.len(), 10);
    }

    #[test]
    fn opaque_face_against_transparent_neighbor_is_exposed() {
        let mut world = VoxelWorld::new();
        world.set([0, 0, 0], cell(1));
        let mut glass = cell(2);
        glass.flags |= FLAG_TRANSPARENT;
        glass.alpha = 0.4;
        world.set([1, 0, 0], glass);
        let geo = geometry_from_world(&world);
        // Opaque cube keeps all 6; glass loses the face against
        // the opaque cube: 6 + 5.
        assert_eq!(geo.faces.len(), 11);
    }

    #[test]
    fn identical_transparent_neighbors_share_no_internal_face() {
        let mut world = VoxelWorld::new();
        for x in 0..2 {
            let mut glass = cell(7);
            glass.flags |= FLAG_TRANSPARENT;
            world.set([x, 0, 0], glass);
        }
        let geo = geometry_from_world(&world);
        assert_eq!(geo.faces.len(), 10);
    }

    #[test]
    fn blank_cells_are_excluded_and_do_not_occlude() {
        let mut world = VoxelWorld::new();
        world.set([0, 0, 0], cell(1));
        let mut blank = cell(2);
        blank.lit = LIT_BLANK;
        world.set([1, 0, 0], blank);
        let geo = geometry_from_world(&world);
        assert_eq!(geo.cells, 1);
        assert_eq!(geo.faces.len(), 6);
    }

    #[test]
    fn memorized_cells_are_included_with_their_flags() {
        let mut world = VoxelWorld::new();
        let mut c = cell(3);
        c.flags |= FLAG_MEMORIZED;
        c.lit = treebuild::world::LIT_MEMORIZED;
        world.set([2, 3, 1], c);
        let geo = geometry_from_world(&world);
        assert_eq!(geo.faces.len(), 6);
        assert!(geo.faces.iter().all(|f| f.flags & FLAG_MEMORIZED != 0));
        assert!(geo.faces.iter().all(|f| f.lit != LIT_LIT));
    }

    #[test]
    fn extraction_is_deterministic() {
        let mut world = VoxelWorld::new();
        for x in 0..4 {
            for y in 0..3 {
                world.set([x, y, (x + y) % 2], cell((x * 3 + y) as u32));
            }
        }
        assert_eq!(geometry_from_world(&world), geometry_from_world(&world));
    }

    #[test]
    fn empty_world_has_no_geometry() {
        let geo = geometry_from_world(&VoxelWorld::new());
        assert!(geo.is_empty());
        assert_eq!(geo.cells, 0);
    }
    #[test]
    fn fine_world_merges_at_thirty_second_scale() {
        let mut coarse = VoxelWorld::new();
        coarse.set([0, 0, 0], cell(1));
        let mut fine = VoxelWorld::new();
        // One fine cell atop the coarse cube: fine coords
        // (0, 0, 32) = coarse (0, 0, 1).
        fine.set([0, 0, 32], cell(2));
        let geo = geometry_from_worlds(&coarse, Some(&fine));
        assert_eq!(geo.cells, 2);
        assert_eq!(geo.faces.len(), 12);
        let fine_faces: Vec<_> = geo.faces.iter().filter(|f| f.material_id == 2).collect();
        assert_eq!(fine_faces.len(), 6);
        assert!(fine_faces.iter().all(|f| f.cell_size == FINE_CELL_SIZE));
        assert!(fine_faces.iter().all(|f| f.cell_min == [0.0, 0.0, 1.0]));
        // Fine vertices span 1/32 in coarse space.
        let max_z = geo.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((max_z - (1.0 + FINE_CELL_SIZE)).abs() < 1e-6);
    }

    #[test]
    fn worlds_without_fine_matches_coarse_only() {
        let mut coarse = VoxelWorld::new();
        coarse.set([1, 2, 3], cell(1));
        assert_eq!(
            geometry_from_worlds(&coarse, None),
            geometry_from_world(&coarse)
        );
    }
    #[test]
    fn chunks_partition_geometry_by_twelve_tile_cells() {
        let mut coarse = VoxelWorld::new();
        // Three coarse chunks: (-1,0) from x=-1, (0,0), (1,0)
        // from x=12; y=12 opens (0,1).
        for pos in [[-1, 0, 0], [0, 0, 0], [11, 0, 0], [12, 0, 0], [0, 12, 0]] {
            coarse.set(pos, cell(1));
        }
        let mut fine = VoxelWorld::new();
        // Fine cell in coarse tile (12, 0): chunk (1,0), fine.
        fine.set([12 * 32, 0, 32], cell(2));
        let geo = geometry_from_worlds(&coarse, Some(&fine));

        let coords: Vec<_> = geo.chunks.iter().map(|c| (c.coord, c.fine)).collect();
        assert_eq!(
            coords,
            vec![
                ([-1, 0], false),
                ([0, 0], false),
                ([0, 1], false),
                ([1, 0], false),
                ([1, 0], true),
            ]
        );
        // Ranges partition the flat arrays contiguously, in
        // order, with 4 vertices / 6 indices per face.
        let (mut face, mut vertex, mut index) = (0, 0, 0);
        for chunk in &geo.chunks {
            assert_eq!(chunk.face_start, face);
            assert_eq!(chunk.vertex_start, vertex);
            assert_eq!(chunk.index_start, index);
            assert_eq!(chunk.vertex_count, chunk.face_count * 4);
            assert_eq!(chunk.index_count, chunk.face_count * 6);
            // Every face in the chunk belongs to a cell whose
            // chunk coord matches.
            for f in &geo.faces[chunk.face_start..chunk.face_start + chunk.face_count] {
                assert_eq!(chunk_coord(f.cell, f.cell_size), chunk.coord);
                assert_eq!(f.cell_size != 1.0, chunk.fine);
            }
            face += chunk.face_count;
            vertex += chunk.vertex_count;
            index += chunk.index_count;
        }
        assert_eq!(face, geo.faces.len());
        assert_eq!(vertex, geo.positions.len());
        assert_eq!(index, geo.indices.len());
    }
}
