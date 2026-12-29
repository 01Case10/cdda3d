//! Snapshot-column world building (Phase 8 wiring): turn
//! per-tile terrain ids — the shape a Phase 3 Snapshot carries —
//! into the mesher's block world, applying the game's open-air
//! rule through `hardcases::floor_at` (gate 8.4b's engine half,
//! previously only proven at model level).
//!
//! The rule, per column:
//! - a terrain id that emits a block (`Floor::Solid` in
//!   `floor_at`'s classification) fills its z-level per the
//!   FILL RULE (2026-11-30, Joey's decision): standing
//!   terrain (walls, windows, doors, trees, fences) fills
//!   the WHOLE level with its own block — the bottom block
//!   is the floor you stand on, the blocks above are the
//!   tile's standing volume; ground/floor terrain
//!   (`hardcases::openair::is_ground_slab` — grass, floors,
//!   pavement, water) stamps ONLY the floor slab, the
//!   fixture path's `TileShape::FloorSlab` treatment. Before
//!   Phase 11 Lane G only the floor slab was stamped for
//!   everything, which left standing terrain invisible in
//!   the wire world; Lane G then filled EVERYTHING, which
//!   made wall columns exactly as tall as the neighbouring
//!   ground columns and buildings rendered as flat tops
//!   (Joey's 2026-11-25 screenshot) — the fill rule is the
//!   classification Lane G lacked. A fine model that
//!   replaces the tile (Ground terrain via [`stamp_terrain`],
//!   furniture via [`stamp_furniture`]) airs the coarse
//!   column it replaces, so the fill never pollutes a
//!   modelled tile;
//! - `t_open_air` (and the reserved id 0) emit **nothing** — the
//!   floor at that level, if any, is the `roof` of the terrain
//!   below (`Floor::RoofOf`), stamped as that level's floor slab
//!   in the roof material (a roof stays a slab: it is the
//!   ceiling of the level below, not a standing tile);
//! - open air over a roof-less terrain, or over more open air,
//!   stamps nothing: a hole / shaft, never a fabricated slab.
//!
//! One builder feeds both renderers: the returned `ChunkMap`
//! meshes on the raster path and converts to the RT tree's
//! `VoxelWorld` unchanged, so a phantom floor (or a missing one)
//! would show in both. Block choice per def id is the caller's
//! (`block_for`): real scenes resolve ids through TileDefs +
//! the voxelizer materials; the gates use the fake-data blocks.
//!
//! Phase 9 (plan §11b) adds furniture stamping on top of the
//! columns this module builds: [`stamp_furniture`] stamps
//! prop models into a `mesher::fine::FineLayer` over the built
//! map (see that module for the fine-grid terms). `build_columns`
//! never writes a FURNITURE block — that absence IS the 9.0
//! suppression contract (below); since Lane G it fills solid
//! TERRAIN levels, and `stamp_furniture` airs that fill above
//! the floor slab wherever a placement resolves to a model,
//! so the contract's observable behaviour is unchanged.
//!
//! Terrain wiring (2026-11-18) adds the terrain counterpart:
//! [`stamp_terrain`] seats the terrain materials' own prop
//! models (the voxelizer's terrain drive) in the same fine
//! layer, resolved by game id through the TileDefs — the
//! snapshot-path counterpart of `scene_prep`'s fixture-scene
//! terrain extension, which scans a built map for fake tile
//! ids instead.

use std::collections::{BTreeMap, BTreeSet};

use hardcases::{floor_at, Column, DefTable, Floor};
use mesher::block::{Block, Pass};
use mesher::chunk::ChunkMap;
use mesher::fine::{FineLayer, FineVolume, ModelCells, StampError, StampReport, FINE};
use mesher::scale::WorldScale;

use crate::materials::{ModelKind, ModelSurface, PropModelData};
use crate::textures::PropColorSet;

/// One vertical column of terrain def ids, bottom first:
/// `terrain[i]` is the tile at game z `z_min + i`.
#[derive(Debug, Clone)]
pub struct ColumnSpec {
    pub x: i32,
    pub y: i32,
    pub z_min: i32,
    pub terrain: Vec<u32>,
}

/// Build the block world for a set of terrain columns. Chunk
/// columns are created on demand for every column position;
/// levels run 0-based from each column's `z_min` (all columns in
/// one build must share a `z_min` — a Snapshot's columns do).
pub fn build_columns(
    table: &DefTable,
    columns: &[ColumnSpec],
    scale: WorldScale,
    block_for: &dyn Fn(u32) -> Block,
) -> ChunkMap {
    let mut map = ChunkMap::new(scale);
    if columns.is_empty() {
        return map;
    }
    let z_min = columns[0].z_min;
    let levels = columns.iter().map(|c| c.terrain.len()).max().unwrap_or(0);
    // Create every needed chunk column up front (stamp_vehicle's
    // contract is the same: chunks outside the map render
    // nothing, so the builder owns chunk creation).
    let mut coords: Vec<[i32; 2]> = columns
        .iter()
        .map(|c| {
            [
                c.x.div_euclid(mesher::chunk::CHUNK_W as i32),
                c.y.div_euclid(mesher::chunk::CHUNK_H as i32),
            ]
        })
        .collect();
    coords.sort_unstable();
    coords.dedup();
    for coord in coords {
        if !map.chunks.contains_key(&coord) {
            map.add_chunk(coord, levels);
        }
    }
    let per = scale.blocks_per_z_level as i32;
    for c in columns {
        debug_assert_eq!(c.z_min, z_min, "snapshot columns share one z_min");
        let column = Column {
            z_min: c.z_min,
            terrain: c.terrain.clone(),
        };
        for (i, &ter) in c.terrain.iter().enumerate() {
            let z = c.z_min + i as i32;
            let base = scale.level_base_block(i as u32) as i32;
            if hardcases::openair::emits_block(table, ter) {
                // Solid tile (Lane G, amended by the fill
                // rule, 2026-11-30, Joey's decision): standing
                // terrain fills the whole level — the slab-height
                // prefix is the floor; the rest is the tile's
                // standing volume. GROUND/FLOOR terrain
                // (`hardcases::openair::is_ground_slab`: grass,
                // floors, pavement, water...) stamps ONLY its
                // floor slab, exactly like the fixture path's
                // `TileShape::FloorSlab`. Lane G's original
                // fill-everything rule made wall columns exactly
                // as tall as the grass/floor columns touching
                // them, so walls had no exposed side faces and
                // buildings rendered as flat tops (Joey's
                // 2026-11-25 Launch-Sim screenshot).
                let block = block_for(ter);
                let height = if hardcases::openair::is_ground_slab(table, ter) {
                    (scale.floor_slab_blocks.min(scale.blocks_per_z_level)).max(1) as i32
                } else {
                    per.max(1)
                };
                for bz in base..base + height {
                    map.set_global_block(c.x, c.y, bz, block);
                }
            } else if let Floor::RoofOf(_, roof_id) = floor_at(table, &column, z) {
                // Open air over a roofed tile: the roof slab
                // only (Solid is unreachable here — emits_block
                // was false; None = no floor at this level).
                let block = block_for(roof_id);
                let slab = scale.floor_slab_blocks.min(per as u32) as i32;
                for bz in base..base + slab.max(1) {
                    map.set_global_block(c.x, c.y, bz, block);
                }
            }
        }
    }
    map.clear_dirty();
    map
}

// ---------------------------------------------------------------------
// Wire ingestion: proto Snapshot -> columns -> block world
// ---------------------------------------------------------------------

/// Turn a wire `Snapshot` (the fork exporter's shape: one
/// `SubmapBlock` per submap per z-level, 12x12 row-major terrain
/// arrays) into per-column specs for [`build_columns`].
///
/// Live blocks only: `memory_blocks` are a separate presentation
/// layer (terrain/furniture memory, never live state — the same
/// split `lighting::grid_from_snapshot` enforces), so they never
/// contribute columns here.
///
/// Every column spans the snapshot's full z range (the exporter's
/// window is rectangular: every submap in it is sent at every z),
/// with id 0 ("none") filling any z a column is absent at — all
/// columns therefore share one `z_min`, as `build_columns`
/// requires. Columns come out sorted by (x, y).
pub fn columns_from_snapshot(snapshot: &proto::SnapshotT) -> Vec<ColumnSpec> {
    let empty: Vec<proto::SubmapBlockT> = Vec::new();
    let blocks = snapshot.blocks.as_ref().unwrap_or(&empty);
    if blocks.is_empty() {
        return Vec::new();
    }
    let mut z_min = i32::MAX;
    let mut z_max = i32::MIN;
    for b in blocks {
        let z = b.origin.as_ref().map(|o| o.z).unwrap_or(0);
        z_min = z_min.min(z);
        z_max = z_max.max(z);
    }
    let mut by_tile: BTreeMap<(i32, i32), BTreeMap<i32, u32>> = BTreeMap::new();
    for b in blocks {
        let o = b
            .origin
            .as_ref()
            .map(|v| (v.x, v.y, v.z))
            .unwrap_or((0, 0, 0));
        let Some(terrain) = b.terrain.as_ref() else {
            continue;
        };
        for (i, &ter) in terrain.iter().take(144).enumerate() {
            let x = o.0 + (i % 12) as i32;
            let y = o.1 + (i / 12) as i32;
            by_tile.entry((x, y)).or_default().insert(o.2, ter);
        }
    }
    by_tile
        .into_iter()
        .map(|((x, y), levels)| {
            let mut terrain = vec![0u32; (z_max - z_min + 1) as usize];
            for (z, ter) in levels {
                terrain[(z - z_min) as usize] = ter;
            }
            ColumnSpec {
                x,
                y,
                z_min,
                terrain,
            }
        })
        .collect()
}

/// Build the block world directly from the two messages the fork
/// sends at connect: `TileDefs` (which carry each terrain's
/// `roof_result`) plus a `Snapshot`. This is [`build_columns`]
/// with its def table and columns derived from the wire data
/// instead of hand-built by the caller.
pub fn build_snapshot_world(
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    scale: WorldScale,
    block_for: &dyn Fn(u32) -> Block,
) -> ChunkMap {
    let table = DefTable::from_tiledefs(defs);
    let columns = columns_from_snapshot(snapshot);
    build_columns(&table, &columns, scale, block_for)
}

// ---------------------------------------------------------------------
// Phase 9 (plan §11b, 9.2): furniture prop-model stamping
// ---------------------------------------------------------------------

/// One furniture placement to stamp: the game tile `(x, y)` at
/// 0-based z-level index `level` (the same indexing
/// `build_columns` feeds to `WorldScale::level_base_block`)
/// carries furniture id `furn_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FurniturePlacement {
    /// Game tile x (east).
    pub x: i32,
    /// Game tile y (south).
    pub y: i32,
    /// 0-based z-level index of the tile.
    pub level: u32,
    /// Furniture def id, resolved to a prop model by the
    /// caller's resolver.
    pub furn_id: u32,
    /// Facing in quarter turns (plan §11b, 9.7): the stamped
    /// model is rotated by `quarter_turns % 4` steps inside
    /// its tile (0 = front south, 1 = west, 2 = north,
    /// 3 = east — see `mesher::fine::stamp_model_rotated`).
    /// Callers with no facing information supply 0, which is
    /// exactly the pre-9.7 unrotated stamp. Multitile
    /// furniture stays per-tile: each tile's placement
    /// carries its own model and its own facing, and a stamp
    /// never writes outside its tile.
    pub quarter_turns: u8,
}

/// The absolute fine-z origin a level's prop volume starts
/// at: the level's floor-slab top, per plan 9.0 —
/// `(level_base_block(level) + floor_slab_blocks) * FINE`.
pub fn fine_z_origin(scale: WorldScale, level: u32) -> i32 {
    (scale.level_base_block(level) + scale.floor_slab_blocks) as i32 * FINE
}

/// The `mesher::fine::ModelCells` adapter over a
/// [`PropModelData`] plus a colour->Block resolver: `cell`
/// reads the model's RGB at `(x, y, z)` and hands it to the
/// resolver (see [`prop_block_for`] for the synthetic-material
/// resolver built on `textures::PropColorSet`).
pub struct PropModelCells<'a> {
    /// The furniture material's prop model.
    pub model: &'a PropModelData,
    /// One stamped block per palette entry, resolved once
    /// in `new`. The resolver linear-searches the scene
    /// colour set, so resolving per CELL made wall-density
    /// stamping quadratic in colour-set size (W1 dense-city
    /// measurement, 2026-12-28: ~41k cells per composed
    /// wall tile against a several-hundred-entry set).
    /// Emissive codes are per palette entry, so the cached
    /// block carries the marker too -- byte-identical to
    /// the per-cell resolution it replaces.
    palette_blocks: Vec<Block>,
}

impl<'a> PropModelCells<'a> {
    /// An adapter for `model` resolving colours via
    /// `block_for`.
    pub fn new(model: &'a PropModelData, block_for: &'a dyn Fn([u8; 3]) -> Block) -> Self {
        let palette_blocks = model
            .palette
            .iter()
            .enumerate()
            .map(|(i, &rgb)| {
                let mut block = block_for(rgb);
                // Card-reader emissive: stamp the alpha
                // marker both renderers key on.
                match model.emissive_palette.get(i).copied().unwrap_or(0) {
                    1 => block.color[3] = mesher::block::EMISSIVE_ALPHA,
                    2 => block.color[3] = mesher::block::EMISSIVE_SLOT_ALPHA,
                    // Dormant light source (code 3): marker
                    // only; apply_emitter_source_glow
                    // recolours it when a live emitter seats.
                    3 => block.color[3] = mesher::block::SOURCE_POTENTIAL_ALPHA,
                    // Translucent model voxels (flat-quality
                    // pass 2): real opacity in the
                    // transparent pass -- water / glass.
                    5 => {
                        block.pass = Pass::Transparent;
                        block.color[3] = mesher::block::TRANSLUCENT_VOLUME_ALPHA;
                    }
                    6 => {
                        block.pass = Pass::Transparent;
                        block.color[3] = mesher::block::TRANSLUCENT_GLASS_ALPHA;
                    }
                    _ => {}
                }
                block
            })
            .collect();
        Self {
            model,
            palette_blocks,
        }
    }
}

impl ModelCells for PropModelCells<'_> {
    fn size(&self) -> [u32; 3] {
        self.model.size
    }

    fn cell(&self, x: u32, y: u32, z: u32) -> Option<Block> {
        let [w, h, d] = self.model.size;
        if x >= w || y >= h || z >= d {
            return None;
        }
        let idx = self.model.voxels[((y * d + z) * w + x) as usize];
        if idx == PropModelData::EMPTY {
            None
        } else {
            self.palette_blocks.get(idx as usize).copied()
        }
    }
}

/// The synthetic-material colour resolver for
/// [`PropModelCells`]: a palette RGB becomes a `Block` whose
/// id is the colour's synthetic material id in `colors`
/// (under `base_id`), whose flat colour is the RGB itself,
/// opaque pass, with all three texture layers set to the
/// colour's packed palette word (`first_layer` is the value
/// of `spec.layers.len()` before
/// `textures::extend_texture_spec_with_props` appended the
/// palette — see `PropColorSet::palette_word`).
///
/// A colour whose palette slot is at/past
/// `textures::PALETTE_CAPACITY` has no palette word: its
/// block keeps the synthetic id and the exact RGB as flat
/// colour with no texture layers — the renderers' flat path
/// shades that byte-identically to the palette sample.
///
/// A colour missing from the set (the set was not built from
/// this model — a caller bug) yields the magenta unknown-id
/// placeholder at `base_id` with no texture layers, the same
/// fallback convention as `mesher::block_for_tile`.
pub fn prop_block_for<'a>(
    colors: &'a PropColorSet,
    base_id: u32,
    first_layer: u32,
) -> impl Fn([u8; 3]) -> Block + 'a {
    move |rgb: [u8; 3]| match (
        colors.id_of(base_id, rgb),
        colors.palette_word(first_layer, rgb),
    ) {
        (Some(id), Some(word)) => Block {
            id,
            color: [
                rgb[0] as f32 / 255.0,
                rgb[1] as f32 / 255.0,
                rgb[2] as f32 / 255.0,
                1.0,
            ],
            pass: Pass::Opaque,
            tex_layers: Some([word, word, word, word]),
        },
        (Some(id), None) => Block {
            id,
            color: [
                rgb[0] as f32 / 255.0,
                rgb[1] as f32 / 255.0,
                rgb[2] as f32 / 255.0,
                1.0,
            ],
            pass: Pass::Opaque,
            tex_layers: None,
        },
        _ => Block {
            id: base_id,
            color: [1.0, 0.0, 1.0, 1.0],
            pass: Pass::Opaque,
            tex_layers: None,
        },
    }
}

/// Stamp a batch of furniture placements into `layer` over
/// the coarse world `map` (built by [`build_columns`]).
///
/// For each placement whose `furn_id` resolves to a model
/// (via `resolve`), the model is stamped at the tile's fine
/// volume with origin [`fine_z_origin`] (floor-slab top, plan
/// 9.0) — or, when the tile's ground is a stamped Ground
/// model, on that model's measured top (fix 5b, 2026-11-23;
/// see the seating code) — through
/// `mesher::fine::stamp_model_rotated` with the
/// placement's `quarter_turns` facing (9.7; 0 = the pre-9.7
/// unrotated stamp), and the owning chunk's `has_fine` flag
/// is recomputed from the layer.
///
/// SUPPRESSION contract (9.0): a modelled furniture gets NO
/// coarse block of its own, and the prop exists only in the
/// fine layer. Since Lane G, `build_columns` fills a
/// STANDING tile's whole level with its TERRAIN block (the
/// fill rule, 2026-11-30: ground tiles stamp slab-only, so
/// on a ground tile there is no fill to air), so this
/// function airs that standing fill above the floor slab
/// wherever a placement resolves to a model (furniture wins
/// the tile's standing slot — the multi-object rule: standing
/// terrain + furniture share the slot, last stamp wins).
/// The floor slab itself stays (furniture seats on it), and
/// a placement with NO model airs nothing — its tile keeps
/// the terrain's coarse column, mirroring the fine layer's
/// posture of never fabricating a replacement. Placements
/// with no model are skipped and counted in the report's
/// `skipped`.
///
/// RESTAMP semantics (the 9.0 Deltas paragraph, at layer
/// level): every placement first drops the tile's existing
/// volume in its level's z-range, so re-running this for a
/// tile whose furniture changed replaces the old model —
/// and drops the volume entirely when the new furniture has
/// no model. Other levels' volumes on the tile survive.
///
/// Errors: any placement resolving to an out-of-tile model
/// fails the whole batch with [`StampError::ExceedsTile`]
/// BEFORE anything is stamped (all models are validated up
/// front), leaving `layer` and `map` unchanged.
pub fn stamp_furniture<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    placements: &[FurniturePlacement],
    scale: WorldScale,
    resolve: &dyn Fn(u32) -> Option<&'m dyn ModelCells>,
) -> Result<StampReport, StampError> {
    // Validate first: a build error must not half-stamp a
    // batch (stamp_model's own unchanged-on-error contract,
    // extended to the batch).
    for p in placements {
        if let Some(model) = resolve(p.furn_id) {
            let size = model.size();
            if size[0] > FINE as u32 || size[2] > FINE as u32 || size[1] > layer.depth_z as u32 {
                return Err(StampError::ExceedsTile { size });
            }
        }
    }
    let mut report = StampReport::default();
    let mut touched: BTreeSet<[i32; 2]> = BTreeSet::new();
    for p in placements {
        let tile = (p.x, p.y);
        // Fix 5b (2026-11-23, Joey's option B — measure,
        // don't publish): if the tile's ground at this level
        // is a stamped Ground model, seat the furniture on
        // that model's measured top instead of the slab-top
        // origin. A Ground model airs the coarse slab and
        // tops out at its own height (10, or 16 for a mound),
        // so slab-top seating (32) left furniture floating
        // over the modelled floor. A Ground volume is the
        // SHALLOW volume seated at the level base (depth <
        // the level depth) — a full-depth base volume is a
        // tall Standing model (fix 5a), not ground. No such
        // volume: the coarse slab is really there, and the
        // slab-top origin stands. This requires terrain to
        // be stamped before furniture on the combined path.
        let base = scale.level_base_block(p.level) as i32 * FINE;
        let ground_top = layer
            .volumes_for_tile(tile)
            .iter()
            .find(|v| v.z0 == base && v.depth_z < layer.depth_z)
            .map(|v| v.z0 + v.depth_z);
        let z0 = ground_top.unwrap_or_else(|| fine_z_origin(scale, p.level));
        // Restamp: drop the tile's old volume at this level.
        layer.remove_tile_in_z_range(tile, z0, z0 + layer.depth_z);
        match resolve(p.furn_id) {
            Some(model) => {
                // Suppression contract (above): air the
                // coarse standing fill over this tile's
                // floor slab — the modelled prop owns the
                // standing slot now.
                let cbase = scale.level_base_block(p.level) as i32;
                let slab = (scale.floor_slab_blocks.min(scale.blocks_per_z_level)).max(1) as i32;
                let per = (scale.blocks_per_z_level).max(1) as i32;
                for bz in cbase + slab..cbase + per {
                    map.set_global_block(p.x, p.y, bz, Block::AIR);
                }
                let r = mesher::fine::stamp_model_rotated(layer, tile, z0, model, p.quarter_turns)?;
                report.stamped_cells += r.stamped_cells;
                report.volumes += r.volumes;
                report.memory_bytes += r.memory_bytes;
            }
            None => report.skipped += 1,
        }
        touched.insert(ChunkMap::chunk_coord_of(p.x, p.y));
    }
    for coord in touched {
        map.refresh_chunk_fine(coord, layer);
    }
    Ok(report)
}

/// Stamp code-3 Ground models on the live wire route
/// (ground-stamping lane, 2026-12-28): lava / ichor /
/// *_olight / utility-light tiles whose fine model carries
/// dormant source voxels (emissive code 3) stamp as a
/// shallow volume whose TOP is flush with the floor-slab
/// top — the wire world's ground surface (the fill rule;
/// the same premise as [`stamp_slab_top_standing`]).
/// Flush seating, not level-base seating as in
/// [`stamp_terrain`]'s snapshot world where every ground
/// tile stamps: here only code-3 tiles stamp, and a
/// level-base model would sit in a 22-cell pit below the
/// surrounding slabs with furniture floating at slab top.
/// Flush, the model replaces the slab's top surface,
/// furniture seats at slab top exactly as before, and
/// the pool/floor surface is continuous with its
/// neighbours. The coarse column (slab + standing fill)
/// is aired so no coarse slab z-fights the model top;
/// adjacent slabs' side faces close the gap below the
/// model. A placement whose slab block is AIR (visibility
/// mask / cutaway removed the tile) is skipped — the
/// model must not float over a hidden tile. Stamp BEFORE
/// furniture: the ground volume (z0 = slab top - h) and
/// the furniture volume (z0 = slab top) never overlap,
/// so neither restamp drops the other.
pub fn stamp_wire_ground<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    placements: &[FurniturePlacement],
    scale: WorldScale,
    resolve: &dyn Fn(u32) -> Option<&'m dyn ModelCells>,
) -> Result<StampReport, StampError> {
    use mesher::VoxelSampler as _;
    for p in placements {
        if let Some(model) = resolve(p.furn_id) {
            let size = model.size();
            if size[0] > FINE as u32 || size[2] > FINE as u32 || size[1] > FINE as u32 {
                return Err(StampError::ExceedsTile { size });
            }
        }
    }
    let mut report = StampReport::default();
    let mut touched: BTreeSet<[i32; 2]> = BTreeSet::new();
    let per = scale.blocks_per_z_level.max(1) as i32;
    for p in placements {
        let base = scale.level_base_block(p.level) as i32;
        if map.block_at(p.x, p.y, base).is_air() {
            report.skipped += 1;
            continue;
        }
        let Some(model) = resolve(p.furn_id) else {
            report.skipped += 1;
            continue;
        };
        let [w, h, d] = model.size();
        let slab_top = fine_z_origin(scale, p.level);
        let z0 = slab_top - h as i32;
        let tile = (p.x, p.y);
        let mut volume = FineVolume::new(tile, z0, h as i32);
        let mut cells = 0usize;
        for my in 0..h {
            for mz in 0..d {
                for mx in 0..w {
                    if let Some(block) = model.cell(mx, my, mz) {
                        volume.set(
                            mx as i32,
                            (FINE - d as i32) + mz as i32,
                            my as i32,
                            Some(block),
                        );
                        cells += 1;
                    }
                }
            }
        }
        report.stamped_cells += cells;
        report.volumes += 1;
        report.memory_bytes += volume.memory_bytes();
        layer.insert(volume);
        for bz in base..base + per {
            map.set_global_block(p.x, p.y, bz, Block::AIR);
        }
        touched.insert(ChunkMap::chunk_coord_of(p.x, p.y));
    }
    for coord in touched {
        map.refresh_chunk_fine(coord, layer);
    }
    Ok(report)
}

/// Stamp Standing models that stand on a wire world's floor
/// SLAB (the wire tree seating): the model seats at the
/// slab-top origin [`fine_z_origin`], the same surface
/// [`stamp_furniture`] seats at, because the fill rule
/// (2026-11-30) stamps the surrounding ground/floor tiles
/// slab-only — the ground surface of a wire world is the
/// slab top, not the level top. (This stamper's first form
/// seated at the level top, fine z `(base + per) * FINE`:
/// under Lane G's fill-everything rule the surrounding
/// ground really did present its surface there, and slab-top
/// seating put the tree in a two-block pit. That premise
/// died with the fill rule; level-top seating would now
/// stand the model on a three-block pedestal of its own
/// aired-out column's replacement.)
///
/// Per placement whose model resolves:
/// - the tile's coarse column is replaced by its ground
///   surface: with `ground: Some` (the scene's own grass
///   block on the wire path) the slab block becomes `ground`
///   and the standing fill above it is aired — the model
///   replaces the tile's standing volume, like a modelled
///   furniture tile; with `ground: None` the column is left
///   as-is and the model stamps over it;
/// - the model stamps at the slab-top origin through
///   `mesher::fine::stamp_model_rotated`.
///
/// A placement whose slab block is AIR in `map` is skipped
/// and counted (the cutaway or the visibility mask removed
/// that tile — its model must not float over the hole). A
/// placement with no model is likewise skipped. Errors: any
/// resolving model that exceeds the tile fails the whole
/// batch BEFORE anything is stamped, as in
/// [`stamp_furniture`].
pub fn stamp_slab_top_standing<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    placements: &[FurniturePlacement],
    scale: WorldScale,
    resolve: &dyn Fn(u32) -> Option<&'m dyn ModelCells>,
    ground: Option<Block>,
) -> Result<StampReport, StampError> {
    stamp_standing_impl(map, layer, placements, scale, resolve, ground, false)
}

/// Stamp Standing models that span their whole z-level
/// (the wire stairs seating, 2026-12-23): like
/// [`stamp_slab_top_standing`] — coarse fill above the
/// floor slab aired, slab block kept or replaced per
/// `ground` — except a model taller than the band above
/// the slab seats at the LEVEL BASE instead of the slab
/// top (fix 5a's tall-Standing rule, the same seating
/// [`stamp_terrain`] gives a 96-cell wall). The stepped
/// stair model is a full storey (96 cells): slab-top
/// seating would poke its top step 32 cells into the
/// level above, where the stairwell's own tile lives.
/// Shorter models keep the slab-top origin, exactly as
/// the tree/shrub stamper seats them. The stairs caller
/// passes `ground: None` so the slab keeps the stair
/// material — the model's low steps are solid below the
/// slab top, and the kept slab fills only the gaps above
/// them, never the air over the flight (that air is the
/// point: with the coarse fill left standing, the steps
/// and the creature on them were inside a solid column).
pub fn stamp_level_standing<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    placements: &[FurniturePlacement],
    scale: WorldScale,
    resolve: &dyn Fn(u32) -> Option<&'m dyn ModelCells>,
    ground: Option<Block>,
) -> Result<StampReport, StampError> {
    stamp_standing_impl(map, layer, placements, scale, resolve, ground, true)
}

fn stamp_standing_impl<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    placements: &[FurniturePlacement],
    scale: WorldScale,
    resolve: &dyn Fn(u32) -> Option<&'m dyn ModelCells>,
    ground: Option<Block>,
    tall_at_base: bool,
) -> Result<StampReport, StampError> {
    use mesher::VoxelSampler as _;
    for p in placements {
        if let Some(model) = resolve(p.furn_id) {
            let size = model.size();
            if size[0] > FINE as u32 || size[2] > FINE as u32 || size[1] > layer.depth_z as u32 {
                return Err(StampError::ExceedsTile { size });
            }
        }
    }
    let mut report = StampReport::default();
    let mut touched: BTreeSet<[i32; 2]> = BTreeSet::new();
    let per = scale.blocks_per_z_level.max(1) as i32;
    let slab = (scale.floor_slab_blocks.min(scale.blocks_per_z_level)).max(1) as i32;
    for p in placements {
        let base = scale.level_base_block(p.level) as i32;
        if map.block_at(p.x, p.y, base).is_air() {
            report.skipped += 1;
            continue;
        }
        let Some(model) = resolve(p.furn_id) else {
            report.skipped += 1;
            continue;
        };
        if let Some(ground) = ground {
            for bz in base..base + slab {
                map.set_global_block(p.x, p.y, bz, ground);
            }
        }
        // Air above the slab unconditionally: with no ground
        // replacement available (a wire scene with no grass
        // tile), the coarse column otherwise stays and
        // occludes the fine model stamped inside it — the
        // render shows the coarse rectangle, not the model
        // (2026-12-08 shrub shape lane).
        for bz in base + slab..base + per {
            map.set_global_block(p.x, p.y, bz, Block::AIR);
        }
        // Fix 5a seating for the level-spanning caller: a
        // model taller than the band above the slab seats
        // at the level base so it fills its own level
        // exactly instead of extending into the level
        // above. The slab-top caller (trees/shrubs) never
        // takes this branch — a tree's canopy overhanging
        // the level above is intended.
        let band_above_slab = layer.depth_z - slab * FINE;
        let z0 = if tall_at_base && model.size()[1] as i32 > band_above_slab {
            base * FINE
        } else {
            fine_z_origin(scale, p.level)
        };
        let r = mesher::fine::stamp_model_rotated(layer, (p.x, p.y), z0, model, p.quarter_turns)?;
        report.stamped_cells += r.stamped_cells;
        report.volumes += r.volumes;
        report.memory_bytes += r.memory_bytes;
        touched.insert(ChunkMap::chunk_coord_of(p.x, p.y));
    }
    for coord in touched {
        map.refresh_chunk_fine(coord, layer);
    }
    Ok(report)
}

/// Restamp ONE tile after its furniture changed (a delta):
/// exactly [`stamp_furniture`] over a single placement — the
/// old volume at that tile+level is dropped first, and the
/// volume disappears entirely when the new furniture has no
/// model.
pub fn restamp_tile<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    placement: &FurniturePlacement,
    scale: WorldScale,
    resolve: &dyn Fn(u32) -> Option<&'m dyn ModelCells>,
) -> Result<StampReport, StampError> {
    stamp_furniture(map, layer, std::slice::from_ref(placement), scale, resolve)
}

// ---------------------------------------------------------------------
// Terrain models on the snapshot path (terrain wiring,
// 2026-11-18)
// ---------------------------------------------------------------------

/// Stamp the terrain models for a set of snapshot columns
/// into `layer` over the coarse world `map` (built by
/// [`build_columns`] from the same columns).
///
/// Each tile whose def emits a block resolves through the
/// TileDefs to its game id, and `resolve` supplies the
/// material's prop model + seating kind (the voxelizer
/// records the kind in the v2 `models` table — only it
/// knows which builder produced the model). Seating:
///
/// - [`ModelKind::Ground`]: the model IS the tile's floor.
///   It stamps at the level base in a volume only as deep
///   as the model, and the coarse floor slab
///   `build_columns` stamped for the tile is aired — the
///   model replaces it. (A full-depth volume at the base
///   would shadow the tile's furniture volume, whose
///   slab-top z-range overlaps it; the shallow volume
///   leaves the band above the model to the coarse grid.)
/// - [`ModelKind::Fence`]: the model is a half-segment.
///   One composed model per same-def neighbour mask (bits
///   W=1, N=2, E=4, S=8; turns W0 N1 E2 S3 — the fixture
///   path's convention) is built from rotated copies and
///   stamped at the slab-top origin, like furniture. A
///   fence tile with no same-def neighbour (mask 0) keeps
///   its coarse block and counts as skipped.
/// - [`ModelKind::Standing`]: stamped as-is at the
///   slab-top origin, like furniture — unless the model is
///   taller than the band above the slab (level depth minus
///   the slab: 64 cells at the default scale), in which
///   case it seats at the level base instead (fix 5a,
///   2026-11-23, Joey's call). A 96-cell wall then fills
///   its own level exactly (0..96) instead of extending
///   32 cells into the level above, and an 84-cell door
///   ends at 84, not 116. The coarse slab is NOT aired:
///   stamped fine cells win over the coarse grid, and the
///   slab fills the gaps of sparse tall models (a door
///   panel) instead of leaving a pit. Shorter Standing
///   models (the fixture tree, 40) keep the slab-top
///   origin unchanged. The coarse fill ABOVE the slab is
///   aired for every seated Standing/Fence model
///   (2026-12-28 pillar fix): the model replaces the
///   tile's standing volume, exactly as
///   [`stamp_standing_impl`] and furniture seating already
///   air it -- leaving it rendered short models (D3
///   machinery, fences, trees) inside a full-height
///   coarse column.
///
/// Open-air tiles follow `build_columns`' floor rule:
/// where `floor_at` resolves `Floor::RoofOf`, the roof
/// material's model is a floor slab by construction, so
/// it seats as Ground at that level whatever kind it
/// carries.
///
/// Restamp semantics: a Standing/Fence stamp first drops
/// the tile's volume in its seating range (the furniture
/// rule — terrain and furniture share a tile's standing
/// slot at a level; last stamp wins). The two Standing
/// seating ranges (slab-top and level-base) overlap, so a
/// restamp drops the other seating's volume too. A Ground stamp
/// replaces only the volume at its own base origin, so it
/// never drops a furniture volume.
///
/// Errors: any candidate model that exceeds the tile
/// fails the whole batch with [`StampError::ExceedsTile`]
/// BEFORE anything is stamped (all models are validated
/// up front), leaving `layer` and `map` unchanged.
pub fn stamp_terrain<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    table: &DefTable,
    columns: &[ColumnSpec],
    scale: WorldScale,
    resolve: &dyn Fn(&str) -> Option<(&'m PropModelData, ModelKind, ModelSurface)>,
    block_for: &dyn Fn([u8; 3]) -> Block,
) -> Result<StampReport, StampError> {
    let wall_line = crate::scene_prep::wall_line_enabled();
    // LOD env applies here too, but the snapshot path
    // carries no player position, so the centre is None
    // and seating fails OPEN to full fine (the design's
    // centre-none rule) -- an explicit exception, not a
    // silent hole: this path has no production caller
    // (gates/fixtures only), and a caller that knows the
    // player tile uses stamp_terrain_with_wall_lod. A
    // malformed radius still fails loud.
    let lod = if wall_line {
        crate::scene_prep::wall_lod_from_env()
            .unwrap_or_else(|e| panic!("{e}"))
    } else {
        None
    };
    stamp_terrain_with_wall_lod(
        map,
        layer,
        table,
        columns,
        scale,
        resolve,
        block_for,
        wall_line,
        lod.as_ref(),
        None,
    )
}

/// [`stamp_terrain`] with the W1 wall-line gate explicit
/// (the menu-respecting form: callers with a setting in
/// scope pass `video::wall_panels_effective(setting)`;
/// the default form above is env-only for gate/fixture
/// callers with no setting):
/// W1 wall/door/window ids seat their pack models only
/// when `wall_line` is true. The snapshot path has no
/// orientation/cutaway logic for those models (walls would
/// compose same-def fence halves, doors/windows would seat
/// unrotated), so with the gate off -- the default, see
/// `scene_prep`'s `CDDA_VOXEL_WALL_LINE` -- a W1 tile is
/// skipped and keeps its coarse column exactly, matching
/// the wire path. Every other id seats as before.
#[allow(clippy::too_many_arguments)]
pub fn stamp_terrain_with_wall_line<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    table: &DefTable,
    columns: &[ColumnSpec],
    scale: WorldScale,
    resolve: &dyn Fn(&str) -> Option<(&'m PropModelData, ModelKind, ModelSurface)>,
    block_for: &dyn Fn([u8; 3]) -> Block,
    wall_line: bool,
) -> Result<StampReport, StampError> {
    stamp_terrain_with_wall_lod(
        map, layer, table, columns, scale, resolve, block_for, wall_line, None, None,
    )
}

/// [`stamp_terrain_with_wall_line`] plus the distance-LOD
/// seating decision (perf slice 3): a W1 tile beyond
/// `lod`'s radius from `lod_centre` (player XY) is skipped
/// and keeps its coarse column, exactly as on the wire
/// path. Fence neighbour masks stay LOD-blind (`def_at`
/// is built from every column), so a fine panel at the
/// boundary meets the coarse neighbour flush. No stub
/// exemption here: the snapshot path has no cutaway, so
/// there are no stubbed tiles. `lod_centre: None` fails
/// open to full fine.
#[allow(clippy::too_many_arguments)]
pub fn stamp_terrain_with_wall_lod<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    table: &DefTable,
    columns: &[ColumnSpec],
    scale: WorldScale,
    resolve: &dyn Fn(&str) -> Option<(&'m PropModelData, ModelKind, ModelSurface)>,
    block_for: &dyn Fn([u8; 3]) -> Block,
    wall_line: bool,
    lod: Option<&crate::scene_prep::WallLod>,
    lod_centre: Option<[i32; 2]>,
) -> Result<StampReport, StampError> {
    use std::collections::HashMap;
    // (x, y, level index) -> def id, for fence neighbour
    // masks (same def = same material = connects).
    let mut def_at: HashMap<(i32, i32, usize), u32> = HashMap::new();
    for c in columns {
        for (i, &ter) in c.terrain.iter().enumerate() {
            def_at.insert((c.x, c.y, i), ter);
        }
    }
    // Resolve and validate every candidate first: a build
    // error must not half-stamp a batch.
    struct Job {
        x: i32,
        y: i32,
        level: u32,
        def: u32,
        kind: ModelKind,
        /// The model's surface treatment (Ground
        /// models only today: puddle water).
        surface: ModelSurface,
        /// Same-def neighbour mask (Fence only).
        mask: u8,
    }
    let mut jobs: Vec<Job> = Vec::new();
    let mut skipped = 0usize;
    for c in columns {
        let column = Column {
            z_min: c.z_min,
            terrain: c.terrain.clone(),
        };
        for (i, &ter) in c.terrain.iter().enumerate() {
            let z = c.z_min + i as i32;
            let (def, roof_floor) = if hardcases::openair::emits_block(table, ter) {
                (ter, false)
            } else {
                match floor_at(table, &column, z) {
                    Floor::RoofOf(_, roof_id) => (roof_id, true),
                    // Solid is unreachable (emits_block was
                    // false); None = no floor at this level.
                    _ => continue,
                }
            };
            let Some(string_id) = table
                .def(proto::TileKind::Terrain, def)
                .and_then(|d| d.string_id.as_deref())
            else {
                skipped += 1;
                continue;
            };
            if crate::scene_prep::is_w1_id(string_id)
                && (!wall_line
                    || lod.is_some_and(|l| {
                        !l.seats_fine((c.x, c.y, z), lod_centre, false)
                    }))
            {
                // W1 default-off gate / beyond-LOD-radius
                // (see stamp_terrain_with_wall_lod): the
                // tile keeps its coarse column.
                skipped += 1;
                continue;
            }
            let Some((model, kind, surface)) = resolve(string_id) else {
                skipped += 1;
                continue;
            };
            let kind = if roof_floor { ModelKind::Ground } else { kind };
            let size = model.size;
            if size[0] > FINE as u32 || size[2] > FINE as u32 || size[1] > layer.depth_z as u32 {
                return Err(StampError::ExceedsTile { size });
            }
            let mask = if kind == ModelKind::Fence {
                let mut m = 0u8;
                if def_at.get(&(c.x - 1, c.y, i)) == Some(&def) {
                    m |= 1; // W
                }
                if def_at.get(&(c.x, c.y - 1, i)) == Some(&def) {
                    m |= 2; // N
                }
                if def_at.get(&(c.x + 1, c.y, i)) == Some(&def) {
                    m |= 4; // E
                }
                if def_at.get(&(c.x, c.y + 1, i)) == Some(&def) {
                    m |= 8; // S
                }
                if m == 0 {
                    skipped += 1;
                    continue;
                }
                m
            } else {
                0
            };
            jobs.push(Job {
                x: c.x,
                y: c.y,
                level: i as u32,
                def,
                kind,
                surface,
                mask,
            });
        }
    }
    let mut report = StampReport {
        skipped,
        ..StampReport::default()
    };
    let mut touched: BTreeSet<[i32; 2]> = BTreeSet::new();
    let mut composed: HashMap<(u32, u8), PropModelData> = HashMap::new();
    for job in &jobs {
        let tile = (job.x, job.y);
        let string_id = table
            .def(proto::TileKind::Terrain, job.def)
            .and_then(|d| d.string_id.as_deref())
            .expect("job defs resolved during validation");
        let (model, _, _) = resolve(string_id).expect("job models resolved during validation");
        match job.kind {
            ModelKind::Ground => {
                let z0 = scale.level_base_block(job.level) as i32 * FINE;
                let [w, h, d] = model.size;
                let mut volume = FineVolume::new(tile, z0, h as i32);
                let mut cells = 0usize;
                for my in 0..h {
                    for mz in 0..d {
                        for mx in 0..w {
                            if let Some(rgb) = model.get(mx, my, mz) {
                                let mut block = block_for(rgb);
                                // Emissive palette codes stamp
                                // exactly as PropModelCells
                                // does for furniture/standing:
                                // without this a Ground
                                // model's code-3 dormant
                                // source voxels (ichor, lava,
                                // *_olight) never recolour
                                // under a live emitter. The
                                // water marker below still
                                // wins on a water surface's
                                // top cell.
                                match model.emissive_code_at(mx, my, mz) {
                                    1 => block.color[3] = mesher::block::EMISSIVE_ALPHA,
                                    2 => block.color[3] = mesher::block::EMISSIVE_SLOT_ALPHA,
                                    3 => {
                                        block.color[3] =
                                            mesher::block::SOURCE_POTENTIAL_ALPHA
                                    }
                                    _ => {}
                                }
                                // Water surface (terrain
                                // item 2 follow-up): the
                                // model's top cell in each
                                // column carries the water
                                // alpha marker, so both
                                // renderers shade its up
                                // face as water. Only the
                                // top cell -- the surface --
                                // never the fill beneath.
                                if job.surface == ModelSurface::Water
                                    && model.get(mx, my + 1, mz).is_none()
                                {
                                    block.color[3] = mesher::block::WATER_ALPHA;
                                }
                                match model.emissive_code_at(mx, my, mz) {
                                    5 => {
                                        block.pass = Pass::Transparent;
                                        block.color[3] =
                                            mesher::block::TRANSLUCENT_VOLUME_ALPHA;
                                    }
                                    6 => {
                                        block.pass = Pass::Transparent;
                                        block.color[3] =
                                            mesher::block::TRANSLUCENT_GLASS_ALPHA;
                                    }
                                    _ => {}
                                }
                                volume.set(
                                    mx as i32,
                                    (FINE - d as i32) + mz as i32,
                                    my as i32,
                                    Some(block),
                                );
                                cells += 1;
                            }
                        }
                    }
                }
                report.stamped_cells += cells;
                report.volumes += 1;
                report.memory_bytes += volume.memory_bytes();
                layer.insert(volume);
                // The model replaces the tile's coarse
                // column: build_columns fills a standing
                // tile's whole level (floor slab + standing
                // fill) and a ground tile's slab only (the
                // fill rule, 2026-11-30), and the Ground
                // model IS the tile's terrain — so the whole
                // level band is aired either way, not just
                // the slab prefix.
                // (For a RoofOf floor the band holds only
                // the roof slab; the rest is already air.)
                let base = scale.level_base_block(job.level) as i32;
                let per = (scale.blocks_per_z_level).max(1) as i32;
                for bz in base..base + per {
                    map.set_global_block(job.x, job.y, bz, Block::AIR);
                }
            }
            ModelKind::Fence | ModelKind::Standing => {
                // Fix 5a (2026-11-23): a Standing model
                // taller than the band above the slab seats
                // at the level base, so it fills its own
                // level instead of extending into the level
                // above. Fences always seat at the slab top.
                let band_above_slab =
                    layer.depth_z - scale.floor_slab_blocks as i32 * FINE;
                let z0 = if job.kind == ModelKind::Standing
                    && model.size[1] as i32 > band_above_slab
                {
                    scale.level_base_block(job.level) as i32 * FINE
                } else {
                    fine_z_origin(scale, job.level)
                };
                // Restamp: drop the tile's old standing
                // volume at this level (shared with
                // furniture, see the doc comment).
                layer.remove_tile_in_z_range(tile, z0, z0 + layer.depth_z);
                let effective;
                let model_ref = if job.kind == ModelKind::Fence {
                    effective = composed
                        .entry((job.def, job.mask))
                        .or_insert_with(|| {
                            let mut c = PropModelData {
                                size: model.size,
                                palette: model.palette.clone(),
                                emissive_palette: Vec::new(),
                                voxels: vec![PropModelData::EMPTY; model.voxels.len()],
                            };
                            for (bit, turns) in [(1u8, 0u8), (2, 1), (4, 2), (8, 3)] {
                                if job.mask & bit != 0 {
                                    c.union_from(&model.rotated(turns));
                                }
                            }
                            c
                        });
                    &*effective
                } else {
                    model
                };
                // Pillar fix (2026-12-28): air the coarse
                // fill above the slab; keep the slab.
                let base = scale.level_base_block(job.level) as i32;
                let slab = (scale.floor_slab_blocks.min(scale.blocks_per_z_level)).max(1) as i32;
                let per = scale.blocks_per_z_level.max(1) as i32;
                for bz in base + slab..base + per {
                    map.set_global_block(job.x, job.y, bz, Block::AIR);
                }
                let adapter = PropModelCells::new(model_ref, block_for);
                let r = mesher::fine::stamp_model_rotated(layer, tile, z0, &adapter, 0)?;
                report.stamped_cells += r.stamped_cells;
                report.volumes += r.volumes;
                report.memory_bytes += r.memory_bytes;
            }
        }
        touched.insert(ChunkMap::chunk_coord_of(job.x, job.y));
    }
    for coord in touched {
        map.refresh_chunk_fine(coord, layer);
    }
    Ok(report)
}

/// [`stamp_terrain`] fed from the wire messages directly:
/// the TileDefs and Snapshot the fork sends at connect.
/// This is [`build_snapshot_world`]'s terrain-model half —
/// call it on the map that function built, with the same
/// scale.
pub fn stamp_snapshot_terrain<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    scale: WorldScale,
    resolve: &dyn Fn(&str) -> Option<(&'m PropModelData, ModelKind, ModelSurface)>,
    block_for: &dyn Fn([u8; 3]) -> Block,
) -> Result<StampReport, StampError> {
    stamp_snapshot_terrain_with_wall_line(
        map,
        layer,
        defs,
        snapshot,
        scale,
        resolve,
        block_for,
        crate::scene_prep::wall_line_enabled(),
    )
}

/// [`stamp_snapshot_terrain`] with the W1 wall-line gate
/// explicit (see [`stamp_terrain_with_wall_line`]).
#[allow(clippy::too_many_arguments)]
pub fn stamp_snapshot_terrain_with_wall_line<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    scale: WorldScale,
    resolve: &dyn Fn(&str) -> Option<(&'m PropModelData, ModelKind, ModelSurface)>,
    block_for: &dyn Fn([u8; 3]) -> Block,
    wall_line: bool,
) -> Result<StampReport, StampError> {
    stamp_snapshot_terrain_with_wall_lod(
        map, layer, defs, snapshot, scale, resolve, block_for, wall_line, None, None,
    )
}

/// [`stamp_snapshot_terrain_with_wall_line`] plus the
/// distance-LOD seating decision (see
/// [`stamp_terrain_with_wall_lod`]).
#[allow(clippy::too_many_arguments)]
pub fn stamp_snapshot_terrain_with_wall_lod<'m>(
    map: &mut ChunkMap,
    layer: &mut FineLayer,
    defs: &proto::TileDefsT,
    snapshot: &proto::SnapshotT,
    scale: WorldScale,
    resolve: &dyn Fn(&str) -> Option<(&'m PropModelData, ModelKind, ModelSurface)>,
    block_for: &dyn Fn([u8; 3]) -> Block,
    wall_line: bool,
    lod: Option<&crate::scene_prep::WallLod>,
    lod_centre: Option<[i32; 2]>,
) -> Result<StampReport, StampError> {
    let table = DefTable::from_tiledefs(defs);
    let columns = columns_from_snapshot(snapshot);
    stamp_terrain_with_wall_lod(
        map, layer, &table, &columns, scale, resolve, block_for, wall_line, lod,
        lod_centre,
    )
}

#[cfg(test)]
mod wall_lod_snapshot_gate {
    //! LOD + destruction on the snapshot path (perf slice
    //! 3, design 2.6): the radius decision applies in
    //! stamp_terrain_with_wall_lod, and a destroyed
    //! (absent) wall stamps nothing in either tier.
    use super::*;
    use crate::scene_prep::WallLod;
    use std::collections::BTreeSet;

    fn wall_model() -> PropModelData {
        // Fence half: west half solid, 64 tall.
        let mut voxels = vec![PropModelData::EMPTY; 32 * 64 * 32];
        for y in 0..64 {
            for z in 6..=25 {
                for x in 0..=25 {
                    voxels[(y * 32 + z) * 32 + x] = 0;
                }
            }
        }
        PropModelData {
            size: [32, 64, 32],
            palette: vec![[228, 220, 205]],
            emissive_palette: Vec::new(),
            voxels,
        }
    }

    fn run(
        cols: &[ColumnSpec],
        lod: Option<&WallLod>,
        centre: Option<[i32; 2]>,
    ) -> FineLayer {
        let defs = proto::samples::sample_terrain_tiledefs();
        let table = DefTable::from_tiledefs(&defs);
        let scale = WorldScale::default();
        let mut map = ChunkMap::new(scale);
        for cx in 0..4 {
            map.add_chunk([cx, 0], 1);
        }
        let mut layer = FineLayer::new(96);
        let model = wall_model();
        let resolve = |id: &str| {
            if id == "t_wall" {
                Some((&model, ModelKind::Fence, ModelSurface::default()))
            } else {
                None
            }
        };
        let block_for = |rgb: [u8; 3]| {
            let mut b = mesher::block::block_for_tile(mesher::block::TILE_GROUND);
            b.color = [
                rgb[0] as f32 / 255.0,
                rgb[1] as f32 / 255.0,
                rgb[2] as f32 / 255.0,
                1.0,
            ];
            b
        };
        stamp_terrain_with_wall_lod(
            &mut map,
            &mut layer,
            &table,
            cols,
            scale,
            &resolve,
            &block_for,
            true,
            lod,
            centre,
        )
        .expect("stamp");
        layer
    }

    fn col(x: i32) -> ColumnSpec {
        ColumnSpec {
            x,
            y: 5,
            z_min: 0,
            terrain: vec![proto::samples::TER_WALL],
        }
    }

    #[test]
    fn snapshot_lod_radius_and_destruction() {
        // Row x2..6 near, x20..22 far; centre (0,5), R=4.
        let cols: Vec<ColumnSpec> =
            [2, 3, 4, 5, 6, 20, 21, 22, 23].iter().map(|&x| col(x)).collect();
        let lod = WallLod::new(4.0, BTreeSet::new());
        let layer = run(&cols, Some(&lod), Some([0, 5]));
        for x in [2, 3, 4] {
            assert!(
                !layer.volumes_for_tile((x, 5)).is_empty(),
                "near x{x} seats fine on snapshot path"
            );
        }
        for x in [5, 6, 20, 21, 22, 23] {
            assert!(
                layer.volumes_for_tile((x, 5)).is_empty(),
                "beyond-R x{x} keeps coarse column (no stamp)"
            );
        }
        // Centre-none fails open (env wrapper posture).
        let layer = run(&cols, Some(&lod), None);
        assert!(
            !layer.volumes_for_tile((21, 5)).is_empty(),
            "centre-none seats everything"
        );
        // Destruction: near x3 and far x21 removed from
        // the columns; neither stamps, neighbours keep
        // their tier. Then centre moves to the far row
        // (tier flip): destroyed far wall stays absent,
        // surviving far walls now seat fine.
        let breached: Vec<ColumnSpec> = cols
            .iter()
            .filter(|c| c.x != 3 && c.x != 21)
            .cloned()
            .collect();
        let layer = run(&breached, Some(&lod), Some([0, 5]));
        assert!(layer.volumes_for_tile((3, 5)).is_empty(), "near breach absent");
        assert!(layer.volumes_for_tile((21, 5)).is_empty(), "far breach absent");
        // x4 still seats: its mask counts the coarse x5
        // (LOD-blind def_at). x2 is now an isolated fence
        // tile (mask 0) and skips -- pre-existing snapshot
        // fence semantics, not an LOD effect.
        assert!(!layer.volumes_for_tile((4, 5)).is_empty(), "near neighbour fine");
        let layer = run(&breached, Some(&lod), Some([21, 5]));
        assert!(
            layer.volumes_for_tile((21, 5)).is_empty(),
            "destroyed wall does not reappear on tier flip"
        );
        // x22 (x20 is isolated after the breach: mask 0).
        assert!(
            !layer.volumes_for_tile((22, 5)).is_empty(),
            "surviving far wall seats fine when near"
        );
        assert!(
            layer.volumes_for_tile((2, 5)).is_empty(),
            "formerly-near wall now coarse"
        );
    }
}
