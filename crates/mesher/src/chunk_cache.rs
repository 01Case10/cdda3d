//! Chunk mesh cache (perf programme 2026-12-29, cache
//! slice): the raster wire path re-stamps and re-meshes
//! the whole view on every publish (player move, wall
//! destruction), even though almost every chunk is
//! unchanged. This cache holds each chunk's PRE-BAKE
//! `PassMeshes` keyed by a content hash of everything
//! the chunk mesher reads, so unchanged chunks skip
//! meshing entirely; the caller still appends (copies)
//! the cached mesh and bakes per frame, because bake
//! depends on the lighting grid, not the geometry.
//!
//! Key completeness is the whole design: a key that
//! misses an input serves stale geometry (a destroyed
//! wall ghosting is the failure Joey named). The key
//! covers, for chunk coord C:
//! - coarse blocks in the chunk plus a 1-block border
//!   ring (face culling, coarse-face cull by fine,
//!   occlusion and slope reads are all neighbour-cell
//!   reads), every z in the grid plus one above/below;
//! - fine volumes on tiles in the chunk plus a 1-tile
//!   border ring (the greedy dense grid is built from
//!   the 3x3 tile neighbourhood of each volume; the
//!   naive sampler and slope/occlusion reads are
//!   neighbour-cell reads inside that ring), hashed by
//!   full run content;
//! - `has_fine` (dispatch), grid size/levels, world
//!   scale, slope-normals flag, greedy on/off, layer
//!   depth.
//! Destruction therefore invalidates exactly the chunks
//! whose expanded rect contains the destroyed tile:
//! its own chunk, plus the neighbour chunk when the
//! tile sits on a chunk border (its volume/column is
//! in that neighbour's border ring). Unchanged chunks
//! hit. The gate (`chunk_mesh_cache_destruction_invalidation`
//! in the engine) proves all three.
//!
//! 64-bit hash: a collision serves a wrong mesh. Same
//! risk class as the RT scene cache's payload hashes;
//! the alternative (storing and comparing full key
//! material) costs the memory bandwidth the cache
//! exists to save.

use std::collections::HashMap;

use crate::block::Block;
use crate::chunk::{ChunkMap, CHUNK_H, CHUNK_W};
use crate::fine::{fine_greedy_enabled, mesh_chunk_fine, FineLayer};
use crate::grid::VoxelSampler;
use crate::mesh::PassMeshes;
use crate::scale::WorldScale;

/// splitmix64-style mixer: fast, no SipHash per run.
pub fn hash_mix(state: &mut u64, v: u64) {
    let mut z = state.wrapping_add(0x9e37_79b9_7f4a_7c15).wrapping_add(v);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    *state = z ^ (z >> 31);
}

pub fn block_hash(state: &mut u64, b: &Block) {
    hash_mix(state, b.id as u64);
    for c in b.color {
        hash_mix(state, c.to_bits() as u64);
    }
    hash_mix(state, b.pass.index() as u64);
    match b.tex_layers {
        None => hash_mix(state, 0),
        Some(layers) => {
            hash_mix(state, 1);
            for l in layers {
                hash_mix(state, l as u64);
            }
        }
    }
}

/// Content key for one chunk's mesh: everything
/// `mesh_chunk_fine` / `ChunkMap::mesh_chunk` reads
/// for this coord (see module docs).
pub fn chunk_mesh_key(
    map: &ChunkMap,
    layer: &FineLayer,
    coord: [i32; 2],
    scale: WorldScale,
    slope_normals: bool,
) -> Option<u64> {
    let chunk = map.chunks.get(&coord)?;
    let origin = chunk.origin();
    let size = chunk.grid.size;
    let mut h = 0x243f_6a88_85a3_08d3u64;
    hash_mix(&mut h, coord[0] as i64 as u64);
    hash_mix(&mut h, coord[1] as i64 as u64);
    hash_mix(&mut h, chunk.levels as u64);
    hash_mix(&mut h, chunk.has_fine as u64);
    for s in size {
        hash_mix(&mut h, s as u64);
    }
    hash_mix(&mut h, scale.block_size.to_bits() as u64);
    hash_mix(&mut h, scale.blocks_per_z_level as u64);
    hash_mix(&mut h, scale.floor_slab_blocks as u64);
    hash_mix(&mut h, scale.roof_slab_blocks as u64);
    // The coarse arm (`ChunkMap::mesh_chunk`) reads
    // `map.scale`, the fine arm the passed scale; hash
    // both so a divergence can never serve stale.
    hash_mix(&mut h, map.scale.block_size.to_bits() as u64);
    hash_mix(&mut h, map.scale.blocks_per_z_level as u64);
    hash_mix(&mut h, map.scale.floor_slab_blocks as u64);
    hash_mix(&mut h, map.scale.roof_slab_blocks as u64);
    hash_mix(&mut h, slope_normals as u64);
    hash_mix(&mut h, fine_greedy_enabled() as u64);
    hash_mix(&mut h, layer.depth_z as i64 as u64);
    // Coarse blocks: chunk + 1-block border ring, all z
    // plus one level of air reads above/below.
    for gz in -1..=(size[2] as i32) {
        for gy in (origin[1] - 1)..=(origin[1] + CHUNK_H as i32) {
            for gx in (origin[0] - 1)..=(origin[0] + CHUNK_W as i32) {
                block_hash(&mut h, &map.block_at(gx, gy, gz));
            }
        }
    }
    // Fine volumes: tiles in chunk + 1-tile border ring.
    for ty in (origin[1] - 1)..=(origin[1] + CHUNK_H as i32) {
        for tx in (origin[0] - 1)..=(origin[0] + CHUNK_W as i32) {
            let volumes = layer.volumes_for_tile((tx, ty));
            hash_mix(&mut h, volumes.len() as u64);
            for vol in volumes {
                vol.content_hash(&mut h);
            }
        }
    }
    Some(h)
}

/// Per-chunk pre-bake mesh cache, held by the live
/// loop across publishes (`FrameScratch`). One-shot
/// captures pass no cache and mesh exactly as before.
#[derive(Debug, Default)]
pub struct ChunkMeshCache {
    entries: HashMap<[i32; 2], (u64, PassMeshes)>,
    hits: usize,
    misses: usize,
}

impl ChunkMeshCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Kill switch (assistant default ON in the live
    /// loop): `CDDA_VOXEL_CHUNK_MESH_CACHE=0`/`off`
    /// restores remesh-everything for A/B. Read once
    /// per process, like the greedy switch.
    pub fn enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            !matches!(
                std::env::var("CDDA_VOXEL_CHUNK_MESH_CACHE").as_deref(),
                Ok("0") | Ok("off")
            )
        })
    }

    pub fn hits(&self) -> usize {
        self.hits
    }

    pub fn misses(&self) -> usize {
        self.misses
    }

    pub fn entries(&self) -> usize {
        self.entries.len()
    }

    /// Drop entries for chunks no longer in the map
    /// (view scrolled): the cache holds at most the
    /// current view's chunk meshes.
    pub fn retain_map(&mut self, map: &ChunkMap) {
        self.entries.retain(|coord, _| map.chunks.contains_key(coord));
    }

    /// The chunk's mesh, from cache when the content
    /// key matches, else meshed and stored. Returns a
    /// clone either way (the caller appends + bakes;
    /// bake must never mutate the cached pre-bake mesh).
    pub fn mesh_chunk(
        &mut self,
        map: &ChunkMap,
        layer: &FineLayer,
        coord: [i32; 2],
        scale: WorldScale,
        slope_normals: bool,
    ) -> Option<PassMeshes> {
        let key = chunk_mesh_key(map, layer, coord, scale, slope_normals)?;
        if let Some((cached_key, mesh)) = self.entries.get(&coord) {
            if *cached_key == key {
                self.hits += 1;
                return Some(mesh.clone());
            }
        }
        self.misses += 1;
        let chunk = &map.chunks[&coord];
        let mesh = if chunk.has_fine {
            mesh_chunk_fine(map, layer, coord, scale, slope_normals)?
        } else {
            map.mesh_chunk(coord, true)?
        };
        self.entries.insert(coord, (key, mesh.clone()));
        Some(mesh)
    }
}
