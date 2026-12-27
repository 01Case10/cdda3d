//! The tree builder's world model: a sparse set of voxel cells in grid
//! space `(x = east, y = south, z = up block)` carrying everything the
//! ray tracer needs that the tree's `GpuNode64.color` cannot: a
//! material id, the game's `lit_level`, an alpha, and flags.
//!
//! `lit_level` values are the protocol's `LitLevel` enum verbatim
//! (schema/cdda_ipc.fbs): the game is the source of truth for
//! visibility. `LIT_BLANK` (never seen) cells are *excluded* from the
//! tree at build time (gate 2c.8); `LIT_MEMORIZED` cells are included
//! and flagged so the shader can desaturate them.

use std::collections::HashMap;

use mesher::block::Pass;
use mesher::chunk::ChunkMap;

pub const LIT_DARK: u8 = 0;
pub const LIT_LOW: u8 = 1;
pub const LIT_BRIGHT_ONLY: u8 = 2;
pub const LIT_LIT: u8 = 3;
pub const LIT_BRIGHT: u8 = 4;
pub const LIT_MEMORIZED: u8 = 5;
pub const LIT_BLANK: u8 = 6;

/// Side-table / cell flag bits.
pub const FLAG_TRANSPARENT: u32 = 1 << 0;
pub const FLAG_CUTOUT: u32 = 1 << 1;
pub const FLAG_EMISSIVE: u32 = 1 << 2;
pub const FLAG_MEMORIZED: u32 = 1 << 3;
/// Water surface (terrain item 2 follow-up, 2026-11-23):
/// the cell is a marked water-surface cell (its block
/// carries `mesher::block::WATER_ALPHA`); the RT shader
/// gives its up faces the water treatment. The WGSL
/// tests bit 4 (16u) -- keep in sync.
pub const FLAG_WATER: u32 = 1 << 4;
/// Phase 10 (10.4, §3.4): the cell's tile is exposed to the sky
/// (`s = 1`); the RT shade scales its directional sun/moon terms
/// by this factor. Roofed / underground cells carry 0. The WGSL
/// tests bit 5 (32u) -- keep in sync. (Bit 4 was claimed by
/// FLAG_WATER on main while 10.4 was in flight; the Wave 2
/// merge moved sky exposure to bit 5.)
pub const FLAG_SKY_EXPOSED: u32 = 1 << 5;
/// Top-face sun override (2026-11-30, Joey's call): the cell is
/// the highest occupied cell of its (x, y) column in the
/// unfiltered world, so its up face is open to the sky even when
/// its tile's `outside` verdict is sheltered (a wall tile stamped
/// indoors by the game's build_outside_cache Chebyshev-1 rule).
/// The RT shade gives an up-facing face of such a cell the full
/// sky factor for the direct sun/moon term only; every other
/// term keeps the tile verdict. The WGSL tests bit 6 (64u) --
/// keep in sync.
pub const FLAG_TOP_OPEN: u32 = 1 << 6;
/// Sheltered shell (2026-12-24, Joey's call): the cell's tile is
/// sheltered (`outside == false` — a roof covers it, explicit or
/// implicit roof_result, cut away visually only) and occluding
/// (a wall shell tile, whose game lit value is its sunlit
/// exterior face's BRIGHT). The RT shade clamps an up-facing
/// face of such a cell to the enclosed LOW band for its
/// interior floor and cap, so the cutaway wall-top rim follows
/// the room's tile light instead of glowing. Side faces keep
/// the tile verdict (the exterior face really is sunlit). The
/// WGSL tests bit 7 (128u) -- keep in sync.
pub const FLAG_SHELTERED_SHELL: u32 = 1 << 7;
/// Wall-cutaway stub (Joey 2026-12-24): surviving bottom
/// block of a stubbed foreground wall (block carries
/// `mesher::block::CUT_STUB_ALPHA`); RT shade darkens its
/// up (cut) face. WGSL tests bit 8 (256u) -- keep in sync
/// across treebuild render + hwrt shader.
pub const FLAG_CUT_STUB: u32 = 1 << 8;
/// Card-reader slot light (Joey 2026-12-25): stronger
/// emissive than FLAG_EMISSIVE's badge window (bit 2,
/// albedo x1.6 unlit); slot shades albedo x2.2 unlit.
/// WGSL tests bit 9 (512u) -- keep in sync across
/// treebuild render + hwrt shader.
pub const FLAG_EMISSIVE_SLOT: u32 = 1 << 9;
/// Active depicted light source (Joey 2026-12-26): the
/// model's own source voxels recoloured to the emitter
/// colour. Shades flat cell colour x2.2 unlit, bypassing
/// the palette texel (depicted glass != light colour).
/// WGSL tests bit 10 (1024u) -- keep in sync across
/// treebuild render + hwrt shader.
pub const FLAG_EMISSIVE_SOURCE: u32 = 1 << 10;

/// One occupied voxel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoxelCell {
    /// Albedo (linear-ish, matches the mesher's flat block colors).
    pub color: [f32; 3],
    /// Opacity 0..=1 (1 for opaque/cutout; <1 for the transparent pass).
    pub alpha: f32,
    /// Material key for the side-table. On the fake-data path this is
    /// the mesher tile id; with real TileDefs it is the material index
    /// the Phase 5 texture story resolves (see docs/phase2c-rt.md).
    pub material_id: u32,
    /// Protocol `LitLevel` (0..=6).
    pub lit: u8,
    /// FLAG_* bits.
    pub flags: u32,
    /// Phase 10 (10.4, §3.4): per-tile sky exposure for the RT
    /// directional GI terms. Defaults to `true`: fake/unlit data
    /// has no game truth about roofed-ness, and pre-10.4 the
    /// directional term was global — the lit engine path
    /// (`engine::rt::world_for_levels_lit`) clears it for roofed
    /// cells via its column-scan feed.
    pub sky_exposed: bool,
    /// Top-face sun override (2026-11-30): `true` when this cell
    /// is the highest occupied cell of its (x, y) column in the
    /// unfiltered world, i.e. its up face is open to the sky.
    /// Defaults to `true` (fake/unlit data has no column truth,
    /// and pre-fix the direct term was the only thing the tile
    /// verdict gated); the engine stamps the real verdict on
    /// coarse worlds built from a ChunkMap
    /// (`engine::rt::stamp_top_open`), judged on the unfiltered
    /// map so a roof the cutaway hides does not make the floor
    /// below "open" — and when the roof is in the world, the
    /// shader's sun shadow ray still gates the light.
    pub top_open: bool,
    /// Sheltered shell stamp (see FLAG_SHELTERED_SHELL).
    /// Defaults to `false`: fake/unlit data has no game truth
    /// about roofed-ness; the lit engine path stamps it from
    /// the grid's outside/occluding verdicts.
    pub sheltered_shell: bool,
}

impl VoxelCell {
    pub fn new(color: [f32; 3], material_id: u32) -> Self {
        Self {
            color,
            alpha: 1.0,
            material_id,
            lit: LIT_LIT,
            flags: 0,
            sky_exposed: true,
            top_open: true,
            sheltered_shell: false,
        }
    }

    /// The color as the tree stores it: `[u8; 3]`, round-to-nearest.
    pub fn color_u8(&self) -> [u8; 3] {
        self.color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    pub fn is_transparent(&self) -> bool {
        self.flags & FLAG_TRANSPARENT != 0
    }
}

/// A sparse voxel world: occupied cells only, keyed by grid coord.
#[derive(Debug, Clone, Default)]
pub struct VoxelWorld {
    cells: HashMap<[i32; 3], VoxelCell>,
}

impl VoxelWorld {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, pos: [i32; 3], cell: VoxelCell) {
        self.cells.insert(pos, cell);
    }

    pub fn get(&self, pos: [i32; 3]) -> Option<&VoxelCell> {
        self.cells.get(&pos)
    }

    pub fn remove(&mut self, pos: [i32; 3]) -> Option<VoxelCell> {
        self.cells.remove(&pos)
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&[i32; 3], &VoxelCell)> {
        self.cells.iter()
    }

    /// Axis-aligned subset `[min, max)` per axis — the per-chunk-column
    /// rebuild unit for gate 2c.5's delta path: rebuilding one column
    /// is this subset fed through the same builder, not a second code
    /// path.
    pub fn subset_box(&self, min: [i32; 3], max: [i32; 3]) -> VoxelWorld {
        let mut out = VoxelWorld::new();
        for (pos, cell) in &self.cells {
            if (0..3).all(|a| pos[a] >= min[a] && pos[a] < max[a]) {
                out.set(*pos, *cell);
            }
        }
        out
    }

    /// Convert a mesher `ChunkMap` (already cutaway-filtered by the
    /// caller, exactly as `engine::world::mesh_world` filters for the
    /// raster path) into a voxel world. Material id = the block's tile
    /// id; lit defaults to `LIT_LIT` (fake data carries no lightmap);
    /// flags come from the block's render pass.
    pub fn from_chunk_map(map: &ChunkMap) -> VoxelWorld {
        let mut out = VoxelWorld::new();
        for chunk in map.chunks.values() {
            let origin = chunk.origin();
            for z in 0..chunk.grid.size[2] as i32 {
                for y in 0..chunk.grid.size[1] as i32 {
                    for x in 0..chunk.grid.size[0] as i32 {
                        let b = chunk.grid.get(x, y, z);
                        if b.is_air() {
                            continue;
                        }
                        let mut flags = 0;
                        match b.pass {
                            Pass::Transparent => flags |= FLAG_TRANSPARENT,
                            Pass::Cutout => flags |= FLAG_CUTOUT,
                            Pass::Opaque => {}
                        }
                        if b.is_water_surface() {
                            flags |= FLAG_WATER;
                        }
                        if b.is_cut_stub() {
                            flags |= FLAG_CUT_STUB;
                        }
                        match b.emissive_code() {
                            1 => flags |= FLAG_EMISSIVE,
                            2 => flags |= FLAG_EMISSIVE_SLOT,
                            4 => flags |= FLAG_EMISSIVE_SOURCE,
                            _ => {}
                        }
                        out.set(
                            [origin[0] + x, origin[1] + y, origin[2] + z],
                            VoxelCell {
                                color: [b.color[0], b.color[1], b.color[2]],
                                alpha: if flags & (FLAG_WATER | FLAG_CUT_STUB | FLAG_EMISSIVE | FLAG_EMISSIVE_SLOT) != 0 || matches!(b.emissive_code(), 3 | 4) { 1.0 } else { b.color[3] },
                                material_id: b.id,
                                lit: LIT_LIT,
                                flags,
                                sky_exposed: true,
                                top_open: true,
            sheltered_shell: false,
                            },
                        );
                    }
                }
            }
        }
        out
    }

    /// Phase 9 (9.5, two-tree design): the FINE tree's world —
    /// only the stamped cells of `layer`, in FINE coordinates
    /// `(fx, fy, fz)` (1 unit = 1 fine cell = 1/32 block; see
    /// `mesher::fine`). The coarse tree is built from
    /// [`VoxelWorld::from_chunk_map`] exactly as before and the
    /// two trees are composited by hit distance, so a scene
    /// with nothing stamped yields an empty fine world and no
    /// fine tree at all. Material id, colour and flags come
    /// from the stamped block (its id is the prop's synthetic
    /// material id on the engine path); `lit` defaults to
    /// `LIT_LIT` exactly as in `from_chunk_map` — a lit caller
    /// rewrites it per containing tile afterwards, the same
    /// post-pass `engine::rt::world_for_levels_lit` applies to
    /// the coarse world (the 9.6 v1 rule, docs/phase9-fine.md).
    pub fn from_fine_layer(layer: &mesher::fine::FineLayer) -> VoxelWorld {
        use mesher::fine::FINE;
        let mut out = VoxelWorld::new();
        for tile in layer.tiles() {
            for vol in layer.volumes_for_tile(tile) {
                for fz in vol.z0..vol.z0 + vol.depth_z {
                    for ly in 0..FINE {
                        for lx in 0..FINE {
                            let Some(b) = vol.get(lx, ly, fz) else {
                                continue;
                            };
                            if b.is_air() {
                                continue;
                            }
                            let mut flags = 0;
                            match b.pass {
                                Pass::Transparent => flags |= FLAG_TRANSPARENT,
                                Pass::Cutout => flags |= FLAG_CUTOUT,
                                Pass::Opaque => {}
                            }
                            if b.is_water_surface() {
                                flags |= FLAG_WATER;
                            }
                            if b.is_cut_stub() {
                                flags |= FLAG_CUT_STUB;
                            }
                            match b.emissive_code() {
                                1 => flags |= FLAG_EMISSIVE,
                                2 => flags |= FLAG_EMISSIVE_SLOT,
                            4 => flags |= FLAG_EMISSIVE_SOURCE,
                                _ => {}
                            }
                            out.set(
                                [tile.0 * FINE + lx, tile.1 * FINE + ly, fz],
                                VoxelCell {
                                    color: [b.color[0], b.color[1], b.color[2]],
                                    alpha: if flags & (FLAG_WATER | FLAG_CUT_STUB | FLAG_EMISSIVE | FLAG_EMISSIVE_SLOT) != 0 || matches!(b.emissive_code(), 3 | 4) { 1.0 } else { b.color[3] },
                                    material_id: b.id,
                                    lit: LIT_LIT,
                                    flags,
                                    sky_exposed: true,
                                    top_open: true,
            sheltered_shell: false,
                                },
                            );
                        }
                    }
                }
            }
        }
        out
    }
}
