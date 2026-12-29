//! Phase 9 fine grid (plan §11b, design lock 9.0): per-tile
//! fine volumes, the fine layer that holds them, model
//! stamping, and the fine sampler — the unified read path over
//! (fine layer, coarse world).
//!
//! Terms, as locked in 9.0:
//!
//! - **Fine cell**: the world's sub-tile unit. [`FINE`] = 32
//!   cells span one block (tile) edge, so one game z-level
//!   (3 blocks at the default [`crate::WorldScale`]) is 96 fine
//!   cells tall. Fine coordinates are written `(fx, fy, fz)`:
//!   `fx` east, `fy` south, `fz` up, all in fine cells.
//! - **Fine volume**: the stamped cells of ONE tile at one
//!   z-range, stored as run-length columns (see
//!   [`FineVolume`]). Only tiles whose furniture carries a
//!   prop model get a volume; everything else stays coarse.
//! - **Fine layer**: the map from tile coordinates to fine
//!   volumes ([`FineLayer`]). It sits beside the coarse
//!   `ChunkMap`, never inside it.
//! - **Fine sampler** ([`FineSampler`]): resolves a fine cell
//!   to (a) its stamped cell when its tile has a fine volume
//!   covering it, else (b) its containing coarse block,
//!   expanded — the existing [`crate::VoxelSampler`] contract
//!   honoured at fine resolution.
//! - **Model cell**: one voxel of a prop model (1 sprite
//!   pixel). A model cell is exactly 1 fine cell — stamping is
//!   a COPY, never a resample or rescale (9.0), even though
//!   sprite-derived model heights are far below the 96-cell
//!   level depth.
//!
//! This module is deliberately engine-free: models arrive
//! through the [`ModelCells`] trait, which mirrors the layout
//! of the engine's `PropModelData` (model voxel index
//! `(y * d + z) * w + x`; model `z = d - 1` is the FRONT).
//!
//! Slice 2 (9.4 + 9.10) adds [`mesh_chunk_fine`], the raster
//! fine mesher. Its boundary rule and dispatch contract:
//!
//! - **Dispatch contract**: the caller (the engine's raster
//!   scene preparation) meshes a chunk with
//!   [`mesh_chunk_fine`] iff that chunk's
//!   [`crate::chunk::Chunk::has_fine`] flag is set (refreshed
//!   from the layer after stamping), and with the ordinary
//!   coarse `ChunkMap::mesh_chunk` otherwise. A chunk with no
//!   fine volumes is therefore meshed exactly as before
//!   Phase 9, and a scene in which nothing was stamped has no
//!   flagged chunks at all — its meshes are literally the
//!   pre-Phase-9 meshes.
//! - **Boundary rule (coarse side)**: a coarse block's face
//!   whose neighbour cell is AIR but lies in a tile holding a
//!   fine volume whose z-range covers the neighbour block's
//!   whole fine-z span is culled iff ALL 32×32 stamped fine
//!   cells of that volume on the face plane (the fine cells
//!   immediately across the plane from the block) are opaque;
//!   otherwise the coarse face is drawn (the prop does not
//!   fully cover it, so culling it would leave a hole).
//! - **Boundary rule (fine side)**: a stamped fine cell's
//!   faces are decided by [`FineSampler`], so a face against
//!   a coarse block resolves to that block expanded — a prop
//!   face against a wall or a floor slab is culled exactly
//!   when [`crate::mesher::face_visible`] says the coarse
//!   block hides it.

use std::collections::BTreeMap;
use std::fmt;

use crate::block::{Block, Pass};
use crate::chunk::{ChunkMap, CHUNK_H, CHUNK_W};
use crate::grid::VoxelSampler;
use crate::mesh::PassMeshes;
use crate::mesher::{
    face_visible, layer_for_dir, normal_to_world, quad_uvs, to_world, FACE_CORNERS, FACE_DIRS,
};
use crate::scale::WorldScale;

/// Fine cells per block (tile) edge — the Phase 9 resolution
/// lock (plan §11b, 9.0). A z-level is
/// `blocks_per_z_level * FINE` fine cells tall: 96 at the
/// default scale (3 blocks per level).
pub const FINE: i32 = 32;

/// One run in a fine volume's run-length column: `len`
/// consecutive fine cells (along fine z) carrying `block`
/// (`None` = no stamped cell in this run).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FineRun {
    /// Number of fine cells this run covers (always >= 1).
    pub len: u32,
    /// The stamped block for the whole run, or `None` for an
    /// unstamped (empty) run.
    pub block: Option<Block>,
}

/// A per-tile fine volume in run-length columns (plan §11b's
/// words): for each `(lx, ly)` column of the 32x32 tile
/// footprint, a `Vec` of [`FineRun`]s along fine z covering
/// `depth_z` cells starting at the volume's absolute fine-z
/// origin `z0`.
///
/// Props are mostly solid/empty runs, so a column is typically
/// 1-3 runs; the dense equivalent (32 * 32 * `depth_z` blocks)
/// is what [`FineVolume::memory_bytes`] is measured against in
/// the 9.1 gate.
///
/// Local coordinates: `lx`/`ly` are fine offsets within the
/// tile footprint (`0..FINE`, x east, y south); `fz` in
/// [`FineVolume::get`] is an ABSOLUTE fine z, matched against
/// `z0..z0 + depth_z`.
#[derive(Debug, Clone)]
pub struct FineVolume {
    /// Tile this volume belongs to, in game tile coordinates.
    pub tile: (i32, i32),
    /// Absolute fine-z origin: the first fine z this volume
    /// covers (the floor-slab top of its z-level when stamped
    /// by the engine, see `engine::snapshot_world`).
    pub z0: i32,
    /// Fine cells of z this volume covers (one z-level's fine
    /// depth: 96 at the default scale).
    pub depth_z: i32,
    /// Columns in `(ly * FINE + lx)` order; each column's runs
    /// sum to exactly `depth_z`.
    columns: Vec<Vec<FineRun>>,
}

impl FineVolume {
    /// An empty volume (every column one unstamped run) for
    /// `tile` at absolute fine-z origin `z0`, covering
    /// `depth_z` fine cells.
    pub fn new(tile: (i32, i32), z0: i32, depth_z: i32) -> Self {
        debug_assert!(depth_z > 0, "a fine volume covers at least one cell");
        let depth = depth_z.max(1);
        Self {
            tile,
            z0,
            depth_z: depth,
            columns: vec![
                vec![FineRun {
                    len: depth as u32,
                    block: None,
                }];
                (FINE * FINE) as usize
            ],
        }
    }

    fn column_index(lx: i32, ly: i32) -> usize {
        (ly * FINE + lx) as usize
    }

    /// The stamped block at local `(lx, ly)` and ABSOLUTE fine
    /// z `fz`, or `None` when the cell is unstamped or outside
    /// this volume (wrong column or z outside `z0..z0+depth_z`).
    pub fn get(&self, lx: i32, ly: i32, fz: i32) -> Option<Block> {
        if !(0..FINE).contains(&lx) || !(0..FINE).contains(&ly) {
            return None;
        }
        let off = fz - self.z0;
        if off < 0 || off >= self.depth_z {
            return None;
        }
        let mut rest = off;
        for run in &self.columns[Self::column_index(lx, ly)] {
            if rest < run.len as i32 {
                return run.block;
            }
            rest -= run.len as i32;
        }
        None
    }

    /// Set one cell during construction: local `(lx, ly)`,
    /// z OFFSET `off` within the volume (`0..depth_z`), to
    /// `block` (`None` clears). Splits/merges runs so the
    /// column stays a minimal run list covering `depth_z`.
    pub fn set(&mut self, lx: i32, ly: i32, off: i32, block: Option<Block>) {
        debug_assert!((0..FINE).contains(&lx) && (0..FINE).contains(&ly));
        debug_assert!(off >= 0 && off < self.depth_z);
        if !(0..FINE).contains(&lx) || !(0..FINE).contains(&ly) || off < 0 || off >= self.depth_z {
            return;
        }
        let col = &mut self.columns[Self::column_index(lx, ly)];
        // Find the run containing `off`.
        let mut start = 0i32;
        let mut idx = 0usize;
        while idx < col.len() {
            let end = start + col[idx].len as i32;
            if off < end {
                break;
            }
            start = end;
            idx += 1;
        }
        let run = col[idx];
        let run_end = start + run.len as i32;
        if run.block == block {
            return; // already carries the value; runs stay minimal
        }
        // Replace the run with (before?, single, after?).
        let mut replacement: Vec<FineRun> = Vec::with_capacity(3);
        if off > start {
            replacement.push(FineRun {
                len: (off - start) as u32,
                block: run.block,
            });
        }
        replacement.push(FineRun { len: 1, block });
        if off + 1 < run_end {
            replacement.push(FineRun {
                len: (run_end - off - 1) as u32,
                block: run.block,
            });
        }
        let at = idx;
        col.splice(at..at + 1, replacement);
        // Merge the (at most) single-cell run with equal-valued
        // neighbours so repeated sets stay run-minimal.
        merge_at(col, at.saturating_sub(1));
        merge_at(col, at);
        merge_at(col, at + 1);
    }

    /// Number of stamped (non-empty, non-air) cells in the
    /// volume.
    pub fn solid_count(&self) -> usize {
        let mut n = 0usize;
        for col in &self.columns {
            for run in col {
                if let Some(b) = run.block {
                    if !b.is_air() {
                        n += run.len as usize;
                    }
                }
            }
        }
        n
    }

    /// Full content hash for the chunk mesh cache key
    /// (`chunk_cache`): tile, z range, and every
    /// column's runs in order. Two volumes with the
    /// same hash are interchangeable for meshing (up
    /// to 64-bit collision).
    pub fn content_hash(&self, state: &mut u64) {
        use crate::chunk_cache::{block_hash, hash_mix};
        hash_mix(state, self.tile.0 as i64 as u64);
        hash_mix(state, self.tile.1 as i64 as u64);
        hash_mix(state, self.z0 as i64 as u64);
        hash_mix(state, self.depth_z as i64 as u64);
        for col in &self.columns {
            hash_mix(state, col.len() as u64);
            for run in col {
                hash_mix(state, run.len as u64);
                match &run.block {
                    None => hash_mix(state, 0),
                    Some(b) => {
                        hash_mix(state, 1);
                        block_hash(state, b);
                    }
                }
            }
        }
    }

    /// Actual heap footprint estimate: this struct, the column
    /// vector's capacity, and every column's run-vector
    /// capacity times `size_of::<FineRun>()`. This is the
    /// number the 9.1 gate compares against the dense
    /// equivalent (`32 * 32 * depth_z * size_of::<Block>()`).
    pub fn memory_bytes(&self) -> usize {
        let mut bytes = std::mem::size_of::<Self>()
            + self.columns.capacity() * std::mem::size_of::<Vec<FineRun>>();
        for col in &self.columns {
            bytes += col.capacity() * std::mem::size_of::<FineRun>();
        }
        bytes
    }
}

/// Merge runs `i` and `i + 1` of a column when they carry the
/// same block (helper for [`FineVolume::set`]).
fn merge_at(col: &mut Vec<FineRun>, i: usize) {
    if i + 1 < col.len() && col[i].block == col[i + 1].block {
        col[i].len += col[i + 1].len;
        col.remove(i + 1);
    }
}

/// Read access to a prop model's cells, engine-free (the
/// engine adapts its `PropModelData` onto this trait).
///
/// Layout mirrors `engine::materials::PropModelData`: size is
/// `[w, h, d]` — `w` = x east, `h` = y up, `d` = z depth —
/// the voxel index is `(y * d + z) * w + x`, and model
/// `z = d - 1` is the FRONT (the face the sprite shows).
pub trait ModelCells {
    /// `[width (x, east), height (y, up), depth (z)]` in
    /// model cells.
    fn size(&self) -> [u32; 3];
    /// The block for model cell `(x, y, z)`, or `None` for an
    /// empty cell. `y = 0` is the object's bottom.
    fn cell(&self, x: u32, y: u32, z: u32) -> Option<Block>;
}

/// Why a stamp was refused. On error the target layer is
/// unchanged (validation happens before any mutation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampError {
    /// The model exceeds its tile footprint (width or depth
    /// over [`FINE`]) or the level's fine depth (height) —
    /// a build error per 9.0, never a silent clip.
    ExceedsTile {
        /// The offending model's `[w, h, d]`.
        size: [u32; 3],
    },
}

impl fmt::Display for StampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StampError::ExceedsTile { size } => write!(
                f,
                "prop model size {size:?} exceeds its tile footprint \
                 ({FINE}x{FINE} cells) or the level fine depth"
            ),
        }
    }
}

impl std::error::Error for StampError {}

/// What a stamp (or a batch of stamps) wrote.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StampReport {
    /// Model cells copied into fine volumes.
    pub stamped_cells: usize,
    /// Fine volumes inserted.
    pub volumes: usize,
    /// Sum of the inserted volumes' `memory_bytes()`.
    pub memory_bytes: usize,
    /// Placements skipped because they resolved to no model
    /// (only the engine's batch stamper fills this in;
    /// [`stamp_model`] always reports 0).
    pub skipped: usize,
}

/// The fine layer: tile coordinates -> that tile's fine
/// volumes. A tile can hold volumes at multiple z-ranges
/// (usually one — one modelled furniture per tile per level);
/// volumes are keyed additionally by their `z0` for lookup
/// and restamping.
///
/// The layer also owns the level fine depth used to bound
/// model heights at stamp time (`depth_z`: 96 at the default
/// scale — pass `scale.blocks_per_z_level * FINE` for other
/// scales; [`FineLayer::default`] is the default-scale 96).
#[derive(Debug, Clone)]
pub struct FineLayer {
    /// Fine cells of z in one z-level; stamped volumes cover
    /// exactly this depth and models taller than it are a
    /// [`StampError::ExceedsTile`].
    pub depth_z: i32,
    /// BTreeMap so every iteration (chunk scans, reports) is
    /// in deterministic tile order.
    volumes: BTreeMap<(i32, i32), Vec<FineVolume>>,
}

impl Default for FineLayer {
    fn default() -> Self {
        // Default WorldScale: 3 blocks per z-level.
        Self::new(3 * FINE)
    }
}

impl FineLayer {
    /// A layer whose z-level fine depth is `depth_z` cells.
    pub fn new(depth_z: i32) -> Self {
        Self {
            depth_z: depth_z.max(1),
            volumes: BTreeMap::new(),
        }
    }

    /// Insert a volume. A volume with the same tile AND the
    /// same `z0` as an existing one replaces it (restamping a
    /// level never leaves two volumes claiming the same
    /// cells); a different `z0` stacks beside it.
    pub fn insert(&mut self, volume: FineVolume) {
        let entry = self.volumes.entry(volume.tile).or_default();
        if let Some(slot) = entry.iter_mut().find(|v| v.z0 == volume.z0) {
            *slot = volume;
        } else {
            entry.push(volume);
        }
    }

    /// All volumes held for `tile` (empty slice when none).
    pub fn volumes_for_tile(&self, tile: (i32, i32)) -> &[FineVolume] {
        self.volumes.get(&tile).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// The volume covering absolute fine coordinate
    /// `(fx, fy, fz)`: the volume of the containing tile whose
    /// z-range covers `fz`, if any.
    pub fn volume_at(&self, fx: i32, fy: i32, fz: i32) -> Option<&FineVolume> {
        let tile = (fx.div_euclid(FINE), fy.div_euclid(FINE));
        self.volumes
            .get(&tile)?
            .iter()
            .find(|v| fz >= v.z0 && fz < v.z0 + v.depth_z)
    }

    /// The stamped block at absolute fine coordinate
    /// `(fx, fy, fz)`, or `None` when no volume covers it or
    /// the covered cell is unstamped. Exact for negative
    /// coordinates (`div_euclid` / `rem_euclid`).
    pub fn block_at_fine(&self, fx: i32, fy: i32, fz: i32) -> Option<Block> {
        let vol = self.volume_at(fx, fy, fz)?;
        vol.get(fx.rem_euclid(FINE), fy.rem_euclid(FINE), fz)
    }

    /// Drop EVERY volume of `tile` (the delta/restamp drop:
    /// the tile's furniture went away or changed). Returns how
    /// many volumes were removed.
    pub fn remove_tile(&mut self, tile: (i32, i32)) -> usize {
        self.volumes.remove(&tile).map(|v| v.len()).unwrap_or(0)
    }

    /// Drop `tile`'s volumes whose z-range OVERLAPS
    /// `z_lo..z_hi` (the level-scoped restamp drop: other
    /// levels' volumes on the same tile survive). Returns how
    /// many volumes were removed.
    pub fn remove_tile_in_z_range(&mut self, tile: (i32, i32), z_lo: i32, z_hi: i32) -> usize {
        let Some(entry) = self.volumes.get_mut(&tile) else {
            return 0;
        };
        let before = entry.len();
        entry.retain(|v| v.z0 + v.depth_z <= z_lo || v.z0 >= z_hi);
        let removed = before - entry.len();
        if entry.is_empty() {
            self.volumes.remove(&tile);
        }
        removed
    }

    /// Tiles holding at least one volume inside chunk column
    /// `chunk` (chunk coords are tile coords / 12, the
    /// `ChunkMap` convention), in ascending tile order.
    pub fn tiles_in_chunk(&self, chunk: [i32; 2]) -> Vec<(i32, i32)> {
        self.volumes
            .keys()
            .filter(|t| {
                t.0.div_euclid(CHUNK_W as i32) == chunk[0]
                    && t.1.div_euclid(CHUNK_H as i32) == chunk[1]
            })
            .copied()
            .collect()
    }

    /// Whether any volume's tile lies in chunk column `chunk`
    /// — the [`crate::chunk::Chunk::has_fine`] flag's source
    /// of truth.
    pub fn chunk_has_fine(&self, chunk: [i32; 2]) -> bool {
        self.volumes.keys().any(|t| {
            t.0.div_euclid(CHUNK_W as i32) == chunk[0] && t.1.div_euclid(CHUNK_H as i32) == chunk[1]
        })
    }

    /// Number of tiles holding at least one volume.
    pub fn tile_count(&self) -> usize {
        self.volumes.len()
    }

    /// Every tile holding at least one volume, in ascending
    /// tile order (the map is a `BTreeMap`).
    pub fn tiles(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.volumes.keys().copied()
    }

    /// Whether the layer holds no volumes at all.
    pub fn is_empty(&self) -> bool {
        self.volumes.is_empty()
    }

    /// Total `memory_bytes()` over all volumes (the fine
    /// layer's heap footprint estimate).
    pub fn memory_bytes(&self) -> usize {
        self.volumes
            .values()
            .flat_map(|vs| vs.iter())
            .map(|v| v.memory_bytes())
            .sum()
    }
}

/// Stamp `model` into `layer` as tile `tile`'s fine volume at
/// absolute fine-z origin `fine_z0`.
///
/// Mapping (the v2 contract in `engine::materials`): model
/// cell `(mx, my, mz)` lands at fine coordinate
/// `(tile_x * FINE + mx, tile_y * FINE + (FINE - d) + mz,
/// fine_z0 + my)` — the model's FRONT (`mz = d - 1`) lands
/// flush on the tile's SOUTH edge (local fine y = `FINE - 1`),
/// model `y = 0` is the bottom, and a model cell is exactly
/// one fine cell (copy, never resample — 9.0).
///
/// Errors: a model with `w > FINE`, `d > FINE`, or
/// `h > layer.depth_z` returns [`StampError::ExceedsTile`]
/// and leaves `layer` unchanged.
pub fn stamp_model(
    layer: &mut FineLayer,
    tile: (i32, i32),
    fine_z0: i32,
    model: &dyn ModelCells,
) -> Result<StampReport, StampError> {
    stamp_model_rotated(layer, tile, fine_z0, model, 0)
}

/// Stamp `model` into `layer` as tile `tile`'s fine volume at
/// absolute fine-z origin `fine_z0`, rotated within the tile
/// footprint by `quarter_turns` quarter turns (plan §11b,
/// 9.7).
///
/// The base mapping is [`stamp_model`]'s, unchanged: model
/// cell `(mx, my, mz)` first lands at tile-local
/// `(lx, ly) = (mx, (FINE - d) + mz)` with height `my`. Each
/// cell's `(lx, ly)` is then rotated by `quarter_turns % 4`
/// steps of `(lx, ly) -> (FINE - 1 - ly, lx)` inside the
/// 32x32 tile footprint; height is untouched, so one step
/// turns the model's front from the tile's SOUTH edge to its
/// WEST edge, two steps put it on the NORTH edge, and three
/// on the EAST edge. `quarter_turns = 0` (or any multiple of
/// 4) is exactly [`stamp_model`].
///
/// Errors: exactly [`stamp_model`]'s — a model with
/// `w > FINE`, `d > FINE`, or `h > layer.depth_z` returns
/// [`StampError::ExceedsTile`] and leaves `layer` unchanged,
/// at every turn count (rotation never changes which models
/// fit: a footprint that fits unrotated fits rotated, since
/// both axes are bounded by the same `FINE`).
pub fn stamp_model_rotated(
    layer: &mut FineLayer,
    tile: (i32, i32),
    fine_z0: i32,
    model: &dyn ModelCells,
    quarter_turns: u8,
) -> Result<StampReport, StampError> {
    let [w, h, d] = model.size();
    if w > FINE as u32 || d > FINE as u32 || h > layer.depth_z as u32 {
        return Err(StampError::ExceedsTile { size: [w, h, d] });
    }
    let turns = quarter_turns % 4;
    let mut volume = FineVolume::new(tile, fine_z0, layer.depth_z);
    let mut cells = 0usize;
    // y (up) outermost so each column is filled bottom-up.
    for my in 0..h {
        for mz in 0..d {
            for mx in 0..w {
                if let Some(block) = model.cell(mx, my, mz) {
                    let mut lx = mx as i32;
                    let mut ly = (FINE - d as i32) + mz as i32;
                    for _ in 0..turns {
                        (lx, ly) = (FINE - 1 - ly, lx);
                    }
                    volume.set(lx, ly, my as i32, Some(block));
                    cells += 1;
                }
            }
        }
    }
    let memory_bytes = volume.memory_bytes();
    layer.insert(volume);
    Ok(StampReport {
        stamped_cells: cells,
        volumes: 1,
        memory_bytes,
        skipped: 0,
    })
}

/// The fine sampler: the unified read path over a coarse
/// [`VoxelSampler`] (in practice the world `ChunkMap`) plus a
/// [`FineLayer`]. Slice 2's fine mesher reads through this.
#[derive(Clone)]
pub struct FineSampler<'a> {
    /// The coarse world (block-resolution sampler).
    pub coarse: &'a dyn VoxelSampler,
    /// The fine layer laid over it.
    pub layer: &'a FineLayer,
    /// Last tile resolved + its volumes. Meshing walks
    /// cells tile-by-tile and probes 6 neighbours + 5
    /// occlusion cells per visible face, nearly all in
    /// the same tile; without the cache every probe paid
    /// a BTreeMap lookup (W1 dense-city measurement
    /// 2026-12-28: ~128M lookups, 45s mesh for 480 wall
    /// tiles). Behaviour-identical: same volumes, same
    /// order.
    cache: std::cell::Cell<Option<((i32, i32), &'a [FineVolume])>>,
    /// Last coarse block resolved (tile + block z): air
    /// probes beside a stamped face fall through to the
    /// coarse world repeatedly for the same tile.
    coarse_cache: std::cell::Cell<Option<((i32, i32, i32), Block)>>,
}

impl<'a> FineSampler<'a> {
    /// A sampler over `coarse` with `layer` stamped on top.
    pub fn new(coarse: &'a dyn VoxelSampler, layer: &'a FineLayer) -> Self {
        Self {
            coarse,
            layer,
            cache: std::cell::Cell::new(None),
            coarse_cache: std::cell::Cell::new(None),
        }
    }

    fn stamped_at(&self, fx: i32, fy: i32, fz: i32) -> Option<Block> {
        let tile = (fx.div_euclid(FINE), fy.div_euclid(FINE));
        let volumes: &'a [FineVolume] = match self.cache.get() {
            Some((t, v)) if t == tile => v,
            _ => {
                let v = self.layer.volumes_for_tile(tile);
                self.cache.set(Some((tile, v)));
                v
            }
        };
        let vol = volumes
            .iter()
            .find(|v| fz >= v.z0 && fz < v.z0 + v.depth_z)?;
        vol.get(fx.rem_euclid(FINE), fy.rem_euclid(FINE), fz)
    }

    /// Resolve absolute fine coordinate `(fx, fy, fz)`:
    /// (a) the stamped cell, when the containing tile has a
    /// fine volume covering `fz` with a stamped cell there;
    /// (b) otherwise the containing coarse block, expanded —
    /// `coarse.block_at(fx / FINE, fy / FINE, fz / FINE)` with
    /// Euclidean division, exact for negative coordinates.
    pub fn block_at_fine(&self, fx: i32, fy: i32, fz: i32) -> Block {
        if let Some(b) = self.stamped_at(fx, fy, fz) {
            return b;
        }
        let key = (
            fx.div_euclid(FINE),
            fy.div_euclid(FINE),
            fz.div_euclid(FINE),
        );
        if let Some((k, b)) = self.coarse_cache.get() {
            if k == key {
                return b;
            }
        }
        let b = self.coarse.block_at(key.0, key.1, key.2);
        self.coarse_cache.set(Some((key, b)));
        b
    }

    /// Whether fine cell `(fx, fy, fz)` is a STAMPED cell
    /// (case (a) of [`FineSampler::block_at_fine`]) as opposed
    /// to a coarse-expanded one — the distinction slice 2's
    /// mesher needs at fine/coarse boundaries.
    pub fn is_stamped(&self, fx: i32, fy: i32, fz: i32) -> bool {
        self.stamped_at(fx, fy, fz).is_some()
    }
}

/// Geometric occlusion for fine props (Stage H, Joey's
/// 8c-A, 2026-11-23 — see `docs/phase9-fine.md` §1, where
/// this was the named candidate). The game's light truth
/// is per-tile, so this is INVENTED lighting: a plausible
/// darkening computed from the stamped geometry itself,
/// nothing else. For a visible face of the stamped cell at
/// `(fx, fy, fz)` looking along `dir`, let `a` be the air
/// cell in front of the face. The occluders are the opaque
/// cells beside `a` in the face plane (4: for a side face
/// those are the cells above, below, and to both sides of
/// `a` — so a face under a prop overhang or on the floor
/// picks up its shelf/floor contact; for a top face, the
/// cells around `a` at its own height) plus the cell
/// straight ahead of the face at `a + dir` (a wall one
/// cell away closes the pocket). Each occluder costs 0.11
/// of light, floored at 0.56: a face in the open keeps
/// 1.0 exactly (unoccluded scenes mesh byte-identically
/// to the pre-pass mesher), a face in a pocket between
/// prop and wall drops toward 0.67, a face boxed in on
/// all sides to the 0.56 floor. Opacity here is
/// `Pass::Opaque` only — glass and cutout do not occlude.
/// The occluder count around air position `a` for a face
/// looking along `dir` (the counting core of
/// [`face_occlusion`]): the opaque cells beside `a` in the
/// face plane plus the cell straight ahead at `a + dir`.
/// Cell lookup the mesher's geometry helpers read through:
/// the [`FineSampler`] for the naive path, a dense per-volume
/// grid for the greedy path (perf Slice 1). Both resolve a
/// fine coordinate to exactly the sampler's block.
type CellGet<'a> = &'a dyn Fn(i32, i32, i32) -> Block;

fn occlusion_count(get: CellGet, a: [i32; 3], dir: [i32; 3]) -> u32 {
    let opaque = |p: [i32; 3]| {
        let b = get(p[0], p[1], p[2]);
        !b.is_air() && b.pass == Pass::Opaque
    };
    let mut count = 0u32;
    for axis in 0..3 {
        if dir[axis] != 0 {
            continue;
        }
        for s in [-1, 1] {
            let mut p = a;
            p[axis] += s;
            if opaque(p) {
                count += 1;
            }
        }
    }
    if opaque([a[0] + dir[0], a[1] + dir[1], a[2] + dir[2]]) {
        count += 1;
    }
    count
}

fn occlusion_factor(count: u32) -> f32 {
    (1.0 - 0.11 * count as f32).max(0.56)
}

pub fn face_occlusion(sampler: &FineSampler, fx: i32, fy: i32, fz: i32, dir: [i32; 3]) -> f32 {
    face_occlusion_get(&|x, y, z| sampler.block_at_fine(x, y, z), fx, fy, fz, dir)
}

fn face_occlusion_get(get: CellGet, fx: i32, fy: i32, fz: i32, dir: [i32; 3]) -> f32 {
    let a = [fx + dir[0], fy + dir[1], fz + dir[2]];
    occlusion_factor(occlusion_count(get, a, dir))
}

/// Per-corner occlusion (docs/fine-slope-normals.md §13):
/// the [`face_occlusion`] counting rule run from the air
/// cell diagonally in front of one face corner — the front
/// cell that has the corner vertex on its back face, one
/// cell beyond the face's own front cell in each in-plane
/// axis toward the corner (`corner` is the face's
/// `FACE_CORNERS` entry for the corner, components in
/// {0, 1}; the component along `dir` is fixed by the face
/// and ignored). Where the flat form stamps one factor on
/// the whole face — a uniform dark notch on the tread
/// beside a 1-cell step — the corner form reads the step
/// only at the corners whose front cell sits against it,
/// so the rasteriser interpolates a gradient across the
/// tread. Same 0.11 step and 0.56 floor as the flat form;
/// a corner in the open keeps 1.0 exactly.
pub fn corner_occlusion(
    sampler: &FineSampler,
    fx: i32,
    fy: i32,
    fz: i32,
    dir: [i32; 3],
    corner: [f32; 3],
) -> f32 {
    corner_occlusion_get(
        &|x, y, z| sampler.block_at_fine(x, y, z),
        fx,
        fy,
        fz,
        dir,
        corner,
    )
}

fn corner_occlusion_get(
    get: CellGet,
    fx: i32,
    fy: i32,
    fz: i32,
    dir: [i32; 3],
    corner: [f32; 3],
) -> f32 {
    let mut a = [fx + dir[0], fy + dir[1], fz + dir[2]];
    for axis in 0..3 {
        if dir[axis] != 0 {
            continue;
        }
        a[axis] += if corner[axis] > 0.5 { 1 } else { -1 };
    }
    occlusion_factor(occlusion_count(get, a, dir))
}

/// A stamped cell's overall occlusion: the mean of
/// [`face_occlusion`] over its exposed faces (a face is
/// exposed when the neighbouring cell is not opaque). A
/// fully enclosed cell (no exposed face) takes the floor
/// value 0.56. The RT path uses this to step a fine cell's
/// categorical `lit` down; the raster fine mesher uses
/// the per-face form directly.
pub fn cell_occlusion(sampler: &FineSampler, fx: i32, fy: i32, fz: i32) -> f32 {
    let mut sum = 0.0f32;
    let mut n = 0u32;
    for dir in FACE_DIRS {
        let b = sampler.block_at_fine(fx + dir[0], fy + dir[1], fz + dir[2]);
        if !b.is_air() && b.pass == Pass::Opaque {
            continue; // face not exposed
        }
        sum += face_occlusion(sampler, fx, fy, fz, dir);
        n += 1;
    }
    if n == 0 {
        0.56
    } else {
        sum / n as f32
    }
}

impl ChunkMap {
    /// Recompute chunk column `coord`'s `has_fine` flag from
    /// `layer` (flagged iff any volume's tile lies in it).
    /// Returns the flag's new value; a missing chunk reports
    /// `false` and is left alone.
    pub fn refresh_chunk_fine(&mut self, coord: [i32; 2], layer: &FineLayer) -> bool {
        let flag = layer.chunk_has_fine(coord);
        if let Some(chunk) = self.chunks.get_mut(&coord) {
            chunk.has_fine = flag;
            flag
        } else {
            false
        }
    }

    /// Recompute EVERY chunk's `has_fine` flag from `layer`.
    pub fn refresh_fine_flags(&mut self, layer: &FineLayer) {
        for (coord, chunk) in self.chunks.iter_mut() {
            chunk.has_fine = layer.chunk_has_fine(*coord);
        }
    }
}

// ---------------------------------------------------------------------
// Phase 9 slice 2 (9.4): the raster fine mesher
// ---------------------------------------------------------------------

/// Whether the coarse face from a block toward its neighbour
/// cell `n` (grid/block coordinates) is culled by the fine
/// boundary rule (see the module docs). Returns:
/// - `Some(true)` — the rule applies and every one of the
///   32×32 stamped fine cells on the face plane is opaque:
///   cull the coarse face;
/// - `Some(false)` — the rule applies but the plane is not
///   fully covered by opaque stamped cells: draw the face;
/// - `None` — the rule does not apply (the neighbour cell is
///   not air, its tile holds no fine volume, or no volume's
///   z-range covers the neighbour block's whole fine-z span):
///   the caller falls back to `face_visible`.
fn coarse_face_cull_by_fine(
    coarse: &ChunkMap,
    layer: &FineLayer,
    n: [i32; 3],
    dir: [i32; 3],
) -> Option<bool> {
    if !coarse.block_at(n[0], n[1], n[2]).is_air() {
        return None;
    }
    let tile = (n[0], n[1]);
    let z_lo = n[2] * FINE;
    let z_hi = z_lo + FINE;
    let vol = layer
        .volumes_for_tile(tile)
        .iter()
        .find(|v| v.z0 <= z_lo && z_hi <= v.z0 + v.depth_z)?;
    // The face plane's fixed fine coordinate (the fine cells
    // immediately across the plane from the source block, i.e.
    // the first fine layer inside the neighbour block along
    // `dir`), and the two varying axes spanning the block face.
    let axis = (0..3).find(|&a| dir[a] != 0).unwrap();
    let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
    let mut fixed = [0i32; 3];
    for a in 0..3 {
        fixed[a] = n[a] * FINE;
    }
    if dir[axis] < 0 {
        fixed[axis] = n[axis] * FINE + (FINE - 1);
    }
    // For +Z this is the volume's bottom fine layer when the
    // neighbour block is the volume's first block (the floor
    // slab under a prop in the same tile) — `fixed[2]` is
    // exactly `n[2] * FINE`, the neighbour block's bottom.
    for u in 0..FINE {
        for v in 0..FINE {
            let mut f = fixed;
            f[others[0]] = n[others[0]] * FINE + u;
            f[others[1]] = n[others[1]] * FINE + v;
            let lx = f[0] - tile.0 * FINE;
            let ly = f[1] - tile.1 * FINE;
            match vol.get(lx, ly, f[2]) {
                Some(b) if !b.is_air() && b.pass == Pass::Opaque => {}
                _ => return Some(false),
            }
        }
    }
    Some(true)
}

/// Hard-edge threshold for slope normals (fine cells): a
/// neighbouring column whose surface sits more than this far
/// from the face's own surface is a deliberate cliff, not a
/// slope — corners sampling it keep the axis normal, so table
/// edges, panel ends and other hard silhouettes stay crisp.
/// 8 fine cells = a quarter tile.
pub const SLOPE_EDGE_THRESHOLD: i32 = 8;

/// Columns sampled on each side of a corner vertex by the
/// slope plane fit (docs/fine-slope-normals.md S3): centres
/// at +-0.5 .. +-2.5 cells, a 6x6 window — wide enough to
/// span the step period of a quantised shallow slope
/// (gradient ~0.3 steps every ~3.5 columns), narrow enough
/// that features a few cells wide keep their shape.
const SLOPE_FIT_COLS: i32 = 3;

/// The top height (absolute fine z of the first air cell) of
/// the surface continuous with the cell at `(fx, fy, fz)` in
/// the neighbouring column `(fx, fy)`: from `fz`, walk up
/// while solid or down while air. `None` when the surface
/// steps away by more than `limit` cells in either direction
/// (a cliff or a void — not this face's sheet). Occupancy is
/// `!is_air` via the sampler, so coarse-expanded columns
/// resolve exactly like stamped ones.
fn surface_top(get: CellGet, fx: i32, fy: i32, fz: i32, limit: i32) -> Option<i32> {
    let solid = |z: i32| !get(fx, fy, z).is_air();
    if solid(fz) {
        let mut z = fz;
        while solid(z + 1) {
            z += 1;
            if z - fz > limit {
                return None;
            }
        }
        Some(z + 1)
    } else {
        let mut z = fz;
        while !solid(z - 1) {
            z -= 1;
            if fz - z > limit {
                return None;
            }
        }
        Some(z)
    }
}

/// Per-corner normal (world space) for the +Z face of the
/// stamped cell at `(fx, fy, fz)`, at the face corner offset
/// `(dx, dy)` in {0,1}^2 (docs/fine-slope-normals.md S1, S3).
/// The gradient is a least-squares plane fit over the
/// columns around the grid vertex `(fx + dx, fy + dy)`;
/// columns whose tops are missing or further than
/// [`SLOPE_EDGE_THRESHOLD`] from the face's own top are
/// excluded from the fit, and too few samples falls the
/// corner back to the axis normal.
/// [`top_corner_normal`] keyed by the grid vertex `(vx, vy)`
/// and the face's top height `h0` (= cell fz + 1): the form
/// the greedy path caches per shared vertex.
fn top_corner_normal_at(get: CellGet, vx: i32, vy: i32, h0: i32) -> [f32; 3] {
    let fz = h0 - 1;
    // Least-squares plane over the 6x6 columns around the
    // vertex (centres at +-0.5 .. +-2.5). A 1-cell difference
    // oscillates between 0 and the full step on any slope
    // shallower than 1:1, because the integer heightfield
    // steps in whole cells with flat rests between steps
    // (gradient 0.84 quantises to runs of 1s and 0s); the fit
    // averages the rests and steps back out to the true
    // gradient. Samples past the hard-edge threshold are
    // excluded, so a cliff contributes only its own side and
    // the fit stays flat there; too few samples (volume
    // border, void) falls back to the axis normal.
    let mut samples = [(0.0f64, 0.0f64, 0.0f64); 36];
    let mut n = 0usize;
    let (mut su, mut sv, mut sh) = (0.0f64, 0.0f64, 0.0f64);
    for cx in (vx - SLOPE_FIT_COLS)..=(vx + SLOPE_FIT_COLS - 1) {
        for cy in (vy - SLOPE_FIT_COLS)..=(vy + SLOPE_FIT_COLS - 1) {
            let Some(h) = surface_top(get, cx, cy, fz, SLOPE_EDGE_THRESHOLD) else {
                continue;
            };
            if (h - h0).abs() > SLOPE_EDGE_THRESHOLD {
                continue;
            }
            let u = (cx - vx) as f64 + 0.5;
            let v = (cy - vy) as f64 + 0.5;
            samples[n] = (u, v, h as f64);
            su += u;
            sv += v;
            sh += h as f64;
            n += 1;
        }
    }
    if n < 12 {
        return [0.0, 1.0, 0.0];
    }
    let nf = n as f64;
    let (mu, mv, mh) = (su / nf, sv / nf, sh / nf);
    let (mut sxx, mut syy, mut sxy, mut sxh, mut syh) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for &(u, v, h) in &samples[..n] {
        let (du, dv, dh) = (u - mu, v - mv, h - mh);
        sxx += du * du;
        syy += dv * dv;
        sxy += du * dv;
        sxh += du * dh;
        syh += dv * dh;
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() < 1e-6 {
        return [0.0, 1.0, 0.0];
    }
    let dhdx = ((syy * sxh - sxy * syh) / det) as f32;
    let dhdy = ((sxx * syh - sxy * sxh) / det) as f32;
    let inv_len = 1.0 / (dhdx * dhdx + dhdy * dhdy + 1.0).sqrt();
    let g = [-dhdx * inv_len, -dhdy * inv_len, inv_len];
    // Grid -> world, the normal_to_world rotation for a
    // non-axis vector: (x, y_south, z_up) -> (x, z_up, -y_south).
    [g[0], g[2], -g[1]]
}

/// Per-corner normals for a SIDE face of the stamped cell at
/// `(fx, fy, fz)` when the face is a slope RISER: the
/// neighbouring column's surface is lower than this cell's
/// top by 1..=[`SLOPE_EDGE_THRESHOLD`] cells, so the face is
/// one step of a heightfield staircase and takes the sheet's
/// plane normal — top-edge corners from this cell's gradient
/// (as [`top_corner_normal`]), bottom-edge corners from the
/// lower neighbour cell's gradient at the same vertex. Any
/// other side face (wall, cliff, same-height neighbour)
/// returns `None` and keeps the axis normal.
fn riser_corner_normals(
    get: CellGet,
    fx: i32,
    fy: i32,
    fz: i32,
    dir: [i32; 3],
    di: usize,
    top_normal: &mut dyn FnMut(i32, i32, i32) -> [f32; 3],
) -> Option<[[f32; 3]; 4]> {
    let hn = surface_top(get, fx + dir[0], fy + dir[1], fz, SLOPE_EDGE_THRESHOLD)?;
    let h0 = fz + 1;
    if hn >= h0 || h0 - hn > SLOPE_EDGE_THRESHOLD {
        return None;
    }
    // Top-edge corners take this cell's gradient at the
    // corner vertex (height h0); bottom-edge corners the
    // lower neighbour sheet's gradient at the same vertex
    // (height fz) — the vertex form of the original
    // cell+offset calls, identical by construction.
    let mut out = [[0.0f32; 3]; 4];
    for (i, c) in FACE_CORNERS[di].iter().enumerate() {
        let (vx, vy) = (fx + c[0] as i32, fy + c[1] as i32);
        out[i] = if c[2] > 0.5 {
            top_normal(vx, vy, h0)
        } else {
            top_normal(vx, vy, fz)
        };
    }
    Some(out)
}

/// Mesh one chunk column at fine resolution (Phase 9, 9.4):
/// the chunk's coarse cells naively (one quad per visible
/// face, exactly as `mesh_naive` emits them, with the fine
/// boundary rule of the module docs applied to faces against
/// fine tiles) plus every stamped fine cell of every volume
/// whose tile lies in this chunk, at fine scale (cell edge
/// `scale.block_size / FINE`), greedy-merged into rectangles
/// of identical rendered attributes (perf Slice 1, see
/// `mesh_volume_greedy` — image-identical to the naive
/// per-cell mesh by construction).
///
/// The two passes append into one [`PassMeshes`], coarse
/// first, then fine volumes in ascending tile order (and
/// ascending `z0` within a tile), so the output order is
/// deterministic. Fine quads are textured from the stamped
/// cell's `tex_layers` with world-anchored UVs (the
/// `mesh_naive` `quad_uvs` / `layer_for_dir` behaviour at
/// fine-cell scale; stamped prop cells carry palette words,
/// whose solid texel makes UVs unobservable).
///
/// Returns `None` iff the chunk is absent from `coarse`.
/// This function does NOT check `Chunk::has_fine`: the
/// dispatch contract (module docs) is the caller's — flagged
/// chunks take this path, unflagged chunks take
/// `ChunkMap::mesh_chunk`.
pub fn mesh_chunk_fine(
    coarse: &ChunkMap,
    layer: &FineLayer,
    coord: [i32; 2],
    scale: WorldScale,
    slope_normals: bool,
) -> Option<PassMeshes> {
    let chunk = coarse.chunks.get(&coord)?;
    let origin = chunk.origin();
    let size = chunk.grid.size;
    let mut out = PassMeshes::default();

    // -- Coarse pass (naive, per-cell) ---------------------------
    for z in 0..size[2] as i32 {
        for y in 0..size[1] as i32 {
            for x in 0..size[0] as i32 {
                let (gx, gy, gz) = (origin[0] + x, origin[1] + y, origin[2] + z);
                let block = coarse.block_at(gx, gy, gz);
                if block.is_air() {
                    continue;
                }
                let mesh = &mut out.meshes[block.pass.index()];
                for (di, dir) in FACE_DIRS.iter().enumerate() {
                    let n = [gx + dir[0], gy + dir[1], gz + dir[2]];
                    let visible = match coarse_face_cull_by_fine(coarse, layer, n, *dir) {
                        Some(culled) => !culled,
                        None => face_visible(block, coarse.block_at(n[0], n[1], n[2])),
                    };
                    if !visible {
                        continue;
                    }
                    let grid_corners = FACE_CORNERS[di]
                        .map(|c| [gx as f32 + c[0], gy as f32 + c[1], gz as f32 + c[2]]);
                    let corners = grid_corners.map(|g| to_world(g, scale));
                    let normal = normal_to_world(*dir);
                    match layer_for_dir(block, di) {
                        Some(tex_layer) => {
                            let quad_min = [gx as f32, gy as f32, gz as f32];
                            let uvs = quad_uvs(
                                di,
                                &grid_corners,
                                quad_min,
                                scale.blocks_per_z_level as f32,
                                tex_layer,
                            );
                            mesh.push_quad_textured(corners, normal, block.color, uvs, tex_layer);
                        }
                        None => mesh.push_quad(corners, normal, block.color),
                    }
                }
            }
        }
    }

    // -- Fine pass (greedy, perf Slice 1) ------------------------
    // Each volume's visible faces merge into rectangles of
    // identical rendered attributes (see `mesh_volume_greedy`
    // for the exactness argument). Volumes the dense grid
    // cannot represent exactly (overlapping volumes on one
    // tile) and the `CDDA_VOXEL_FINE_GREEDY=0` kill switch
    // take the naive per-cell path, byte-identical to the
    // pre-greedy mesher.
    let sampler = FineSampler::new(coarse, layer);
    for tile in layer.tiles_in_chunk(coord) {
        let mut volumes: Vec<&FineVolume> = layer.volumes_for_tile(tile).iter().collect();
        volumes.sort_by_key(|v| v.z0);
        for vol in volumes {
            let quads = if fine_greedy_enabled() {
                match FineGrid::build(coarse, layer, vol) {
                    Some(grid) => mesh_volume_greedy(&grid, vol, scale, slope_normals),
                    None => mesh_volume_naive(&sampler, vol, slope_normals),
                }
            } else {
                mesh_volume_naive(&sampler, vol, slope_normals)
            };
            for quad in &quads {
                emit_fine_quad(&mut out, quad, scale);
            }
        }
    }
    Some(out)
}

/// Kill switch for greedy fine meshing (assistant default,
/// Joey's call): `CDDA_VOXEL_FINE_GREEDY=0`/`off` restores
/// the naive per-cell fine mesher for A/B captures. Read
/// once per process; unset means greedy (the shipped path —
/// image-identical by construction, see
/// [`mesh_volume_greedy`]).
pub fn fine_greedy_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        !matches!(
            std::env::var("CDDA_VOXEL_FINE_GREEDY").as_deref(),
            Ok("0") | Ok("off")
        )
    })
}

/// One fine quad ready to emit: a single cell face or a
/// merged rectangle. Corners are fine-grid vertex
/// coordinates in `FACE_CORNERS[di]` order.
struct FineQuad {
    pass: Pass,
    di: usize,
    /// Legacy emission order key `(fz, ly, lx, di)` of the
    /// quad's minimum cell, so merged and single quads
    /// interleave in the naive mesher's order (transparent
    /// blending order stays as close to legacy as a merged
    /// rectangle allows).
    order: (i32, i32, i32, usize),
    corners: [[i32; 3]; 4],
    /// Minimum fine cell of the quad (the `quad_uvs` level
    /// base anchor).
    quad_min: [i32; 3],
    normals: [[f32; 3]; 4],
    colors: [[f32; 4]; 4],
    /// Recorded per-corner occlusion factors for a textured
    /// quad under the slope opt-in (fine-slope-normals §14);
    /// `None` emits the plain textured/flat variants exactly
    /// as the naive mesher did.
    occ_rec: Option<[f32; 4]>,
    layer: Option<u32>,
}

fn emit_fine_quad(out: &mut PassMeshes, quad: &FineQuad, scale: WorldScale) {
    let inv = 1.0 / FINE as f32;
    // Grid corners in BLOCK units (fine coordinate / FINE),
    // so `to_world` at the coarse scale and the world-anchored
    // UVs both fall out of the naive mesher's own helpers.
    let grid_corners = quad
        .corners
        .map(|c| [c[0] as f32 * inv, c[1] as f32 * inv, c[2] as f32 * inv]);
    let corners = grid_corners.map(|g| to_world(g, scale));
    let mesh = &mut out.meshes[quad.pass.index()];
    match quad.layer {
        Some(tex_layer) => {
            let quad_min = [
                quad.quad_min[0] as f32 * inv,
                quad.quad_min[1] as f32 * inv,
                quad.quad_min[2] as f32 * inv,
            ];
            let uvs = quad_uvs(
                quad.di,
                &grid_corners,
                quad_min,
                scale.blocks_per_z_level as f32,
                tex_layer,
            );
            match quad.occ_rec {
                Some(rec) => mesh.push_quad_textured_per_corner_colors_occ(
                    corners,
                    quad.normals,
                    quad.colors,
                    rec,
                    uvs,
                    tex_layer,
                ),
                None => mesh.push_quad_textured_per_corner_colors(
                    corners,
                    quad.normals,
                    quad.colors,
                    uvs,
                    tex_layer,
                ),
            }
        }
        None => mesh.push_quad_per_corner_colors(corners, quad.normals, quad.colors),
    }
}

/// Per-face rendered attributes of one visible fine face,
/// computed exactly as the naive mesher computed them
/// (slope normals, corner/flat occlusion shading).
struct FaceAttrs {
    normals: [[f32; 3]; 4],
    colors: [[f32; 4]; 4],
    /// Uniform occlusion factor when all four corners share
    /// one (always true with the slope opt-in off); `None`
    /// when the corners differ — such a face never merges,
    /// because a rectangle would interpolate the factor
    /// linearly where the naive mesh interpolates per cell.
    uniform_occ: Option<f32>,
    occ_rec: Option<[f32; 4]>,
    layer: Option<u32>,
}

fn face_attrs(
    get: CellGet,
    cell: Block,
    fx: i32,
    fy: i32,
    fz: i32,
    di: usize,
    slope_normals: bool,
    top_normal: &mut dyn FnMut(i32, i32, i32) -> [f32; 3],
) -> FaceAttrs {
    let dir = FACE_DIRS[di];
    let normal = normal_to_world(dir);
    // Slope normals (docs/fine-slope-normals.md S1): with the
    // opt-in, a stamped cell's +Z face carries per-corner
    // gradient normals and a side face that is a slope riser
    // takes the sheet's plane normal. Every other face (and
    // every face with the opt-in off) keeps the axis normal.
    let corner_normals: Option<[[f32; 3]; 4]> = if !slope_normals {
        None
    } else if di == 4 {
        Some(FACE_CORNERS[di].map(|c| top_normal(fx + c[0] as i32, fy + c[1] as i32, fz + 1)))
    } else if di <= 3 {
        riser_corner_normals(get, fx, fy, fz, dir, di, top_normal)
    } else {
        None
    };
    // Geometric occlusion (Stage H, 8c-A): darken the face by
    // the stamped geometry around it; per-corner under the
    // slope opt-in (§13), flat per-face otherwise. A face in
    // the open keeps factor 1.0 — its colour is the cell's
    // own, byte-identical to the pre-pass mesher.
    let shade = |occ: f32| {
        if occ >= 1.0 {
            cell.color
        } else {
            [
                cell.color[0] * occ,
                cell.color[1] * occ,
                cell.color[2] * occ,
                cell.color[3],
            ]
        }
    };
    let corner_occs: Option<[f32; 4]> = if slope_normals {
        Some(FACE_CORNERS[di].map(|c| corner_occlusion_get(get, fx, fy, fz, dir, c)))
    } else {
        None
    };
    let (colors, uniform_occ) = match corner_occs {
        Some(occs) => {
            let uniform = if occs.iter().all(|o| *o == occs[0]) {
                Some(occs[0])
            } else {
                None
            };
            (occs.map(|o| shade(o)), uniform)
        }
        None => {
            let occ = face_occlusion_get(get, fx, fy, fz, dir);
            ([shade(occ); 4], Some(occ))
        }
    };
    let normals = corner_normals.unwrap_or([normal; 4]);
    let layer = layer_for_dir(cell, di);
    // §14/§15: a textured face under the opt-in records its
    // corner factors in `tex_occlusion` (the light bake
    // discards a textured vertex's RGB); a corner whose
    // shading normal is TILTED records 1.0 — the fitted
    // normal already shades its step.
    let occ_rec = match (layer, corner_occs) {
        (Some(_), Some(occs)) => Some([0, 1, 2, 3].map(|i| {
            if normals[i] == normal {
                occs[i]
            } else {
                1.0
            }
        })),
        _ => None,
    };
    FaceAttrs {
        normals,
        colors,
        uniform_occ,
        occ_rec,
        layer,
    }
}

fn single_quad(
    cell: Block,
    fx: i32,
    fy: i32,
    fz: i32,
    di: usize,
    attrs: FaceAttrs,
) -> FineQuad {
    FineQuad {
        pass: cell.pass,
        di,
        order: (fz, fy, fx, di),
        corners: FACE_CORNERS[di].map(|c| [fx + c[0] as i32, fy + c[1] as i32, fz + c[2] as i32]),
        quad_min: [fx, fy, fz],
        normals: attrs.normals,
        colors: attrs.colors,
        occ_rec: attrs.occ_rec,
        layer: attrs.layer,
    }
}

/// The naive per-cell fine mesher for one volume — the
/// pre-greedy behaviour, kept as the exact fallback for
/// volumes the dense grid cannot represent and for the
/// `CDDA_VOXEL_FINE_GREEDY=0` A/B switch.
fn mesh_volume_naive(
    sampler: &FineSampler,
    vol: &FineVolume,
    slope_normals: bool,
) -> Vec<FineQuad> {
    let get = |x: i32, y: i32, z: i32| sampler.block_at_fine(x, y, z);
    let mut top_normal = |vx: i32, vy: i32, h0: i32| top_corner_normal_at(&get, vx, vy, h0);
    let mut quads = Vec::new();
    for fz in vol.z0..vol.z0 + vol.depth_z {
        for ly in 0..FINE {
            for lx in 0..FINE {
                let Some(cell) = vol.get(lx, ly, fz) else {
                    continue;
                };
                if cell.is_air() {
                    continue;
                }
                let (fx, fy) = (vol.tile.0 * FINE + lx, vol.tile.1 * FINE + ly);
                for (di, dir) in FACE_DIRS.iter().enumerate() {
                    let neighbor = get(fx + dir[0], fy + dir[1], fz + dir[2]);
                    if !face_visible(cell, neighbor) {
                        continue;
                    }
                    let attrs =
                        face_attrs(&get, cell, fx, fy, fz, di, slope_normals, &mut top_normal);
                    quads.push(single_quad(cell, fx, fy, fz, di, attrs));
                }
            }
        }
    }
    quads
}

/// Dense sampler-equivalent grid over one volume plus the
/// margin every mesher query can reach: stamped cells of
/// the 3x3 tiles around the volume, coarse-expanded blocks
/// elsewhere — exactly [`FineSampler::block_at_fine`] for
/// every cell in the box, at array-lookup cost instead of
/// BTreeMap + run-scan cost (the naive mesher's dominant
/// expense: ~25 sampler lookups per visible face).
///
/// Margins: x/y 4 (slope fit columns reach 3 cells past a
/// face cell, occlusion 2, neighbour 1); z 10 (surface-top
/// walks reach 9 past the face cell, riser bottom-corner
/// fits start one lower).
struct FineGrid {
    origin: [i32; 3],
    dims: [usize; 3],
    cells: Vec<u32>,
    palette: Vec<Block>,
}

impl FineGrid {
    fn intern(&mut self, block: Block) -> u32 {
        match self.palette.iter().position(|b| *b == block) {
            Some(i) => i as u32,
            None => {
                self.palette.push(block);
                (self.palette.len() - 1) as u32
            }
        }
    }

    fn index(&self, fx: i32, fy: i32, fz: i32) -> usize {
        let x = (fx - self.origin[0]) as usize;
        let y = (fy - self.origin[1]) as usize;
        let z = (fz - self.origin[2]) as usize;
        debug_assert!(x < self.dims[0] && y < self.dims[1] && z < self.dims[2]);
        (z * self.dims[1] + y) * self.dims[0] + x
    }

    fn get(&self, fx: i32, fy: i32, fz: i32) -> Block {
        self.palette[self.cells[self.index(fx, fy, fz)] as usize]
    }

    /// Build the grid for `vol`, or `None` when a tile in the
    /// 3x3 neighbourhood holds z-overlapping volumes — the
    /// sampler resolves those first-volume-wins with coarse
    /// fallthrough on unstamped cells, which a single dense
    /// grid cannot represent; the caller takes the naive
    /// path for that volume.
    fn build(coarse: &ChunkMap, layer: &FineLayer, vol: &FineVolume) -> Option<FineGrid> {
        for ty in vol.tile.1 - 1..=vol.tile.1 + 1 {
            for tx in vol.tile.0 - 1..=vol.tile.0 + 1 {
                let vols = layer.volumes_for_tile((tx, ty));
                for (i, a) in vols.iter().enumerate() {
                    for b in &vols[i + 1..] {
                        if a.z0 < b.z0 + b.depth_z && b.z0 < a.z0 + a.depth_z {
                            return None;
                        }
                    }
                }
            }
        }
        let origin = [
            vol.tile.0 * FINE - 4,
            vol.tile.1 * FINE - 4,
            vol.z0 - 10,
        ];
        let dims = [
            (FINE + 8) as usize,
            (FINE + 8) as usize,
            (vol.depth_z + 20) as usize,
        ];
        let mut grid = FineGrid {
            origin,
            dims,
            cells: vec![0; dims[0] * dims[1] * dims[2]],
            palette: Vec::new(),
        };
        // Coarse-expanded fill: one coarse block covers a
        // 32^3 fine box; fill each intersecting box.
        let lo = [
            origin[0].div_euclid(FINE),
            origin[1].div_euclid(FINE),
            origin[2].div_euclid(FINE),
        ];
        let hi = [
            (origin[0] + dims[0] as i32 - 1).div_euclid(FINE),
            (origin[1] + dims[1] as i32 - 1).div_euclid(FINE),
            (origin[2] + dims[2] as i32 - 1).div_euclid(FINE),
        ];
        for bz in lo[2]..=hi[2] {
            for by in lo[1]..=hi[1] {
                for bx in lo[0]..=hi[0] {
                    let idx = grid.intern(coarse.block_at(bx, by, bz));
                    let x0 = (bx * FINE).max(origin[0]);
                    let x1 = (bx * FINE + FINE).min(origin[0] + dims[0] as i32);
                    let y0 = (by * FINE).max(origin[1]);
                    let y1 = (by * FINE + FINE).min(origin[1] + dims[1] as i32);
                    let z0 = (bz * FINE).max(origin[2]);
                    let z1 = (bz * FINE + FINE).min(origin[2] + dims[2] as i32);
                    for fz in z0..z1 {
                        for fy in y0..y1 {
                            let row = grid.index(x0, fy, fz);
                            grid.cells[row..row + (x1 - x0) as usize].fill(idx);
                        }
                    }
                }
            }
        }
        // Stamped cells of the 3x3 tiles overwrite the coarse
        // expansion (a stamped air cell overwrites too — the
        // sampler returns it verbatim).
        for ty in vol.tile.1 - 1..=vol.tile.1 + 1 {
            for tx in vol.tile.0 - 1..=vol.tile.0 + 1 {
                for v in layer.volumes_for_tile((tx, ty)) {
                    for ly in 0..FINE {
                        let fy = ty * FINE + ly;
                        if fy < origin[1] || fy >= origin[1] + dims[1] as i32 {
                            continue;
                        }
                        for lx in 0..FINE {
                            let fx = tx * FINE + lx;
                            if fx < origin[0] || fx >= origin[0] + dims[0] as i32 {
                                continue;
                            }
                            let col = &v.columns[FineVolume::column_index(lx, ly)];
                            let mut off = 0i32;
                            for run in col {
                                let z_start = v.z0 + off;
                                off += run.len as i32;
                                let Some(block) = run.block else {
                                    continue;
                                };
                                let idx = grid.intern(block);
                                let z0 = z_start.max(origin[2]);
                                let z1 = (v.z0 + off).min(origin[2] + dims[2] as i32);
                                for fz in z0..z1 {
                                    let i = grid.index(fx, fy, fz);
                                    grid.cells[i] = idx;
                                }
                            }
                        }
                    }
                }
            }
        }
        Some(grid)
    }
}

/// Light-bake zone pattern of one face: per corner, the
/// inputs `lighting::bake_pass_meshes` derives its sample
/// from — the solid tile behind the vertex and the vertex's
/// tile-corner rounding (see the bake: side faces average
/// around the rounded horizontal corner of the air tile in
/// front, top/bottom around the rounded corner of the own
/// tile; the sky-factor refine samples the quad centre's
/// tile). Two faces may merge only when their patterns are
/// identical: then every per-cell vertex in the rectangle
/// bakes to the same sample the rectangle's corners bake
/// to (constant region), or the sample varies along one
/// axis only and the rectangle is one cell wide along it
/// (gradient column/row stacked the other way) — either
/// way interpolation over the rectangle equals the naive
/// per-cell interpolation exactly. Identical patterns also
/// keep the rectangle inside one tile and one z-level, so
/// the sky refine's centre sample and the side-face UV
/// level base agree with every constituent cell.
type BakeZone = [[i32; 5]; 4];

fn bake_zone(cell: [i32; 3], di: usize, per: i32) -> BakeZone {
    let dir = FACE_DIRS[di];
    let inv = 1.0 / FINE as f32;
    FACE_CORNERS[di].map(|c| {
        let vf = [
            cell[0] + c[0] as i32,
            cell[1] + c[1] as i32,
            cell[2] + c[2] as i32,
        ];
        // Mirror the bake's f32 arithmetic: grid position in
        // block units, solid point half a block behind the
        // face plane.
        let gp = [vf[0] as f32 * inv, vf[1] as f32 * inv, vf[2] as f32 * inv];
        let sp = [
            gp[0] - dir[0] as f32 * 0.5,
            gp[1] - dir[1] as f32 * 0.5,
            gp[2] - dir[2] as f32 * 0.5,
        ];
        [
            sp[0].floor() as i32,
            sp[1].floor() as i32,
            (sp[2].floor() as i32).div_euclid(per),
            gp[0].round() as i32,
            gp[1].round() as i32,
        ]
    })
}

/// Merge key for one uniform face: every rendered attribute
/// a fragment can observe. Colour carries the alpha
/// markers (emissive codes 1-4, dormant source code 3,
/// translucent codes 5/6 real opacity, water/cut-stub), the
/// layer word carries palette slot / texture layer, the
/// normal and occlusion factor are the uniform per-corner
/// values. Block id is not rendered and is not in the key.
#[derive(Clone, Copy, PartialEq)]
struct FaceKey {
    pass: Pass,
    color: [u32; 4],
    layer: Option<u32>,
    normal: [u32; 3],
    occ: u32,
}

/// One direction/plane mask of mergeable faces.
struct FaceMask {
    di: usize,
    axis: usize,
    u_ax: usize,
    v_ax: usize,
    plane: i32,
    u0: i32,
    v0: i32,
    u_len: usize,
    v_len: usize,
    cells: Vec<Option<FaceKey>>,
    /// Interned bake-zone id per mask position.
    zone_ids: Vec<u32>,
}

impl FaceMask {
    fn new(vol: &FineVolume, di: usize, plane: i32, per: i32) -> FaceMask {
        let dir = FACE_DIRS[di];
        let axis = (0..3).find(|&a| dir[a] != 0).unwrap();
        let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
        let (u_ax, v_ax) = (others[0], others[1]);
        let origin_of = |a: usize| {
            if a == 2 {
                vol.z0
            } else if a == 0 {
                vol.tile.0 * FINE
            } else {
                vol.tile.1 * FINE
            }
        };
        let len_of = |a: usize| {
            if a == 2 {
                vol.depth_z as usize
            } else {
                FINE as usize
            }
        };
        let (u0, v0) = (origin_of(u_ax), origin_of(v_ax));
        let (u_len, v_len) = (len_of(u_ax), len_of(v_ax));
        // Intern the bake-zone pattern of every position
        // once; patterns repeat across the mask (a handful
        // of distinct zones per plane).
        let mut patterns: Vec<BakeZone> = Vec::new();
        let mut zone_ids = Vec::with_capacity(u_len * v_len);
        for v in 0..v_len {
            for u in 0..u_len {
                let mut cell = [0i32; 3];
                cell[axis] = plane;
                cell[u_ax] = u0 + u as i32;
                cell[v_ax] = v0 + v as i32;
                let zone = bake_zone(cell, di, per);
                let id = match patterns.iter().position(|p| *p == zone) {
                    Some(i) => i as u32,
                    None => {
                        patterns.push(zone);
                        (patterns.len() - 1) as u32
                    }
                };
                zone_ids.push(id);
            }
        }
        FaceMask {
            di,
            axis,
            u_ax,
            v_ax,
            plane,
            u0,
            v0,
            u_len,
            v_len,
            cells: vec![None; u_len * v_len],
            zone_ids,
        }
    }

    fn extract(&self, slope_normals: bool, out: &mut Vec<FineQuad>) {
        let mut used = vec![false; self.u_len * self.v_len];
        for v in 0..self.v_len {
            for u in 0..self.u_len {
                let at = v * self.u_len + u;
                let Some(key) = self.cells[at] else {
                    continue;
                };
                if used[at] {
                    continue;
                }
                let zone = self.zone_ids[at];
                let matches = |uu: usize, vv: usize| {
                    let i = vv * self.u_len + uu;
                    !used[i] && self.cells[i] == Some(key) && self.zone_ids[i] == zone
                };
                // Expand along u, then along v while the
                // whole strip matches (the coarse greedy
                // mesher's rectangle extraction).
                let mut w = 1;
                while u + w < self.u_len && matches(u + w, v) {
                    w += 1;
                }
                let mut h = 1;
                'grow: while v + h < self.v_len {
                    for uu in u..u + w {
                        if !matches(uu, v + h) {
                            break 'grow;
                        }
                    }
                    h += 1;
                }
                for vv in v..v + h {
                    for uu in u..u + w {
                        used[vv * self.u_len + uu] = true;
                    }
                }
                let mut cell_min = [0i32; 3];
                cell_min[self.axis] = self.plane;
                cell_min[self.u_ax] = self.u0 + u as i32;
                cell_min[self.v_ax] = self.v0 + v as i32;
                let mut extents = [1i32; 3];
                extents[self.u_ax] = w as i32;
                extents[self.v_ax] = h as i32;
                let color = key.color.map(f32::from_bits);
                let occ = f32::from_bits(key.occ);
                let shaded = if occ >= 1.0 {
                    color
                } else {
                    [color[0] * occ, color[1] * occ, color[2] * occ, color[3]]
                };
                let normal = key.normal.map(f32::from_bits);
                let axis_normal = normal_to_world(FACE_DIRS[self.di]);
                out.push(FineQuad {
                    pass: key.pass,
                    di: self.di,
                    order: (cell_min[2], cell_min[1], cell_min[0], self.di),
                    corners: FACE_CORNERS[self.di].map(|c| {
                        [
                            cell_min[0] + c[0] as i32 * extents[0],
                            cell_min[1] + c[1] as i32 * extents[1],
                            cell_min[2] + c[2] as i32 * extents[2],
                        ]
                    }),
                    quad_min: cell_min,
                    normals: [normal; 4],
                    colors: [shaded; 4],
                    // §14/§15 record, exactly when the
                    // naive path writes one: textured face
                    // under the slope opt-in, factor 1.0
                    // for a tilted shading normal.
                    occ_rec: if slope_normals && key.layer.is_some() {
                        Some([if normal == axis_normal { occ } else { 1.0 }; 4])
                    } else {
                        None
                    },
                    layer: key.layer,
                });
            }
        }
    }
}

/// Greedy fine meshing for one volume (perf Slice 1,
/// 2026-12-29): merge coplanar adjacent visible faces into
/// rectangles when every rendered attribute is identical —
/// colour incl. alpha markers, texture/palette layer word,
/// uniform normal, uniform occlusion factor — and the
/// light-bake zone pattern matches ([`bake_zone`]).
///
/// Why the image is preserved exactly:
/// - geometry: rectangles tile exactly the naive unit
///   faces (same plane, same union, no overlap);
/// - colour/normal/occlusion are constant over the
///   rectangle and equal to every constituent cell's, so
///   interpolation is identical; faces whose corner
///   normals or occlusion factors vary (slope treads,
///   pocket edges) never enter a mask and emit as naive
///   singles with their exact per-corner values;
/// - texture: stamped prop cells carry a palette word
///   (one solid texel, `textureLoad` at mip 0 — UVs are
///   never sampled) or no layer (flat); a real texture
///   layer's UVs are world-anchored affine functions of
///   position, so rectangle-corner UVs interpolate to the
///   per-cell values (the zone rule keeps side faces
///   inside one z-level, so the UV level base agrees);
/// - light bake + sky-factor refine: the zone rule (see
///   [`bake_zone`]);
/// - RT (software treebuild and HW RT) never consumes
///   this mesh — it builds from the fine layer directly —
///   so only the raster image is at stake.
/// - transparent-pass rectangles keep legacy order by
///   minimum cell; blending against other translucent
///   surfaces can differ from naive only where the naive
///   order itself interleaved the rectangle's cells with
///   the other surface (a pre-existing view-dependent
///   artifact of unsorted alpha blending).
fn mesh_volume_greedy(
    grid: &FineGrid,
    vol: &FineVolume,
    scale: WorldScale,
    slope_normals: bool,
) -> Vec<FineQuad> {
    let get = |x: i32, y: i32, z: i32| grid.get(x, y, z);
    // Slope plane fits are per grid vertex; adjacent faces
    // share vertices, so cache by (vx, vy, h0).
    let mut normal_cache: std::collections::HashMap<(i32, i32, i32), [f32; 3]> =
        std::collections::HashMap::new();
    let per = scale.blocks_per_z_level.max(1) as i32;
    let mut masks: BTreeMap<(usize, i32), FaceMask> = BTreeMap::new();
    let mut quads: Vec<FineQuad> = Vec::new();

    for ly in 0..FINE {
        for lx in 0..FINE {
            let (fx, fy) = (vol.tile.0 * FINE + lx, vol.tile.1 * FINE + ly);
            let col = &vol.columns[FineVolume::column_index(lx, ly)];
            let mut off = 0i32;
            for run in col {
                let z_start = vol.z0 + off;
                off += run.len as i32;
                let Some(cell) = run.block else {
                    continue;
                };
                if cell.is_air() {
                    continue;
                }
                for fz in z_start..vol.z0 + off {
                    for (di, dir) in FACE_DIRS.iter().enumerate() {
                        let neighbor = get(fx + dir[0], fy + dir[1], fz + dir[2]);
                        if !face_visible(cell, neighbor) {
                            continue;
                        }
                        let attrs = {
                            let mut top_normal = |vx: i32, vy: i32, h0: i32| {
                                *normal_cache
                                    .entry((vx, vy, h0))
                                    .or_insert_with(|| top_corner_normal_at(&get, vx, vy, h0))
                            };
                            face_attrs(&get, cell, fx, fy, fz, di, slope_normals, &mut top_normal)
                        };
                        let uniform_normal =
                            attrs.normals.iter().all(|n| *n == attrs.normals[0]);
                        let uniform_color =
                            attrs.colors.iter().all(|c| *c == attrs.colors[0]);
                        match (uniform_normal, uniform_color, attrs.uniform_occ) {
                            (true, true, Some(occ)) => {
                                let axis = (0..3).find(|&a| dir[a] != 0).unwrap();
                                let plane = [fx, fy, fz][axis];
                                let mask = masks
                                    .entry((di, plane))
                                    .or_insert_with(|| FaceMask::new(vol, di, plane, per));
                                let cell3 = [fx, fy, fz];
                                let u = (cell3[mask.u_ax] - mask.u0) as usize;
                                let v = (cell3[mask.v_ax] - mask.v0) as usize;
                                mask.cells[v * mask.u_len + u] = Some(FaceKey {
                                    pass: cell.pass,
                                    color: cell.color.map(f32::to_bits),
                                    layer: attrs.layer,
                                    normal: attrs.normals[0].map(f32::to_bits),
                                    occ: occ.to_bits(),
                                });
                            }
                            _ => quads.push(single_quad(cell, fx, fy, fz, di, attrs)),
                        }
                    }
                }
            }
        }
    }
    for mask in masks.values() {
        mask.extract(slope_normals, &mut quads);
    }
    quads.sort_by_key(|q| q.order);
    quads
}
