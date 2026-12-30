//! Phase 2c engine integration: the ray-traced renderer behind
//! `--renderer rt` (raster stays the default until the 2c gate's
//! target-hardware frame-time evidence exists — see
//! docs/phase2c-rt.md).
//!
//! The RT world is built from the *same* cutaway-filtered chunk map
//! as the raster path (`world::filtered_map`), so cutaway selection
//! is identical by construction (gate 2c.6). The camera is the same
//! `CameraMode` the raster path frames with (orbit, or first-person
//! since Phase 0): its shared eye/target are converted world -> grid
//! inside `treebuild::render::RtCamera::from_world`, with the raster
//! path's 60-degree vertical FOV.

use std::time::Instant;

use mesher::grid::VoxelSampler as _;
use treebuild::build::{build_tree, BuildConfig, BuiltTree};
use treebuild::render::{dispatch_cap_for_adapter, RtCamera, RtRenderer, SOFTWARE_DISPATCH_CAP};
use treebuild::world::VoxelWorld;

use crate::capture::{CaptureArgs, CaptureError};
use crate::cutaway::CutawayMode;
use crate::frustum::{ChunkAabb, Frustum};
use crate::scene_policy::ScenePolicy;
use crate::world;

// ---------------------------------------------------------------------
// RT measurement logs (frustum follow-ups 2+3, slice 0; Joey
// 2026-12-09: "Add logs that do this measurement for us in the
// console").
//
// `build_ms` alone cannot decide the quantized-cache (D8) or
// per-chunk-tree questions: it covers world build + variant /
// shore / blend prep + lit rewrite + prune + tree build in one
// number, and there was no trace-only number at all. With
// `CDDA_VOXEL_RT_MEASURE=1` in the environment, every RT scene
// build and every traced frame prints one parseable console line:
//
//   [rt-measure] build builder=wire_props world_ms=.. prep_ms=..
//     prune_ms=.. tree_ms=.. renderer_ms=.. textures_ms=..
//     build_ms=.. leaves=.. nodes=.. fine_leaves=.. fine_nodes=..
//     culled_chunks=..
//   [rt-measure] frame cached=false size=2560x1440 leaves=..
//     nodes=.. fine_leaves=.. fine_nodes=.. culled_chunks=..
//     build_ms=.. trace_wall_ms=.. target=(x,y) yaw=.. pitch=..
//     distance=..
//
// `build_ms` keeps its historical definition (world through tree
// build, before renderer creation and texture attach) so existing
// reports stay comparable; the phase fields split it, and
// `renderer_ms` / `textures_ms` cover what `build_ms` never did.
// `trace_wall_ms` is wall time around the trace dispatch plus the
// device poll wait — on hardware that is the GPU trace time plus
// submission overhead, labelled wall because it is not a GPU
// timestamp query. Camera fields are on the frame line so a PC
// run can match full-tree (live, `cached=true`, `culled_chunks=0`)
// against pruned-tree (capture, `culled_chunks>0`) trace times at
// the same camera, and count frames dwelled per camera bucket —
// the three terms of the D8 decision rule
// (quantized-rt-cache-plan §2.3). Off by default; when off, the
// only cost is one cached bool check per build/frame and the
// `Instant` reads the builders already did for `build_ms`.
// ---------------------------------------------------------------------

/// Parse the `CDDA_VOXEL_RT_MEASURE` value: unset, empty and
/// `"0"` are off (the `CDDA_VOXEL_KEY_DEBUG` convention in
/// main.rs); anything else is on.
fn parse_rt_measure_env(value: Option<&str>) -> bool {
    matches!(value, Some(v) if !v.is_empty() && v != "0")
}

/// Whether RT measurement console logs are enabled. Read once.
pub fn rt_measure_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        parse_rt_measure_env(std::env::var("CDDA_VOXEL_RT_MEASURE").ok().as_deref())
    })
}

/// Phase timer for one RT scene build. Marks are recorded whether
/// or not logging is enabled (a handful of `Instant` reads next
/// to a multi-second build); only the console line is gated.
struct RtPhaseTimer {
    start: Instant,
    last: Instant,
    phases: Vec<(&'static str, f64)>,
}

impl RtPhaseTimer {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            phases: Vec::new(),
        }
    }

    /// Close the phase that just finished under `name`.
    fn mark(&mut self, name: &'static str) {
        let now = Instant::now();
        self.phases
            .push((name, now.duration_since(self.last).as_secs_f64() * 1000.0));
        self.last = now;
    }

    /// Milliseconds since construction — the historical
    /// `build_ms` when read right after the tree build.
    fn elapsed_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    fn phase_ms(&self, name: &str) -> f64 {
        self.phases
            .iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, ms)| *ms)
            .sum()
    }

    /// Print the `[rt-measure] build ...` line if enabled.
    /// `build_ms` is passed in (historical definition, read by
    /// the caller right after the tree build) rather than
    /// recomputed, so the log and `BuiltRtScene::build_ms` can
    /// never disagree.
    #[allow(clippy::too_many_arguments)]
    fn log_build(
        &self,
        builder: &str,
        build_ms: f64,
        leaves: usize,
        nodes: usize,
        fine_leaves: usize,
        fine_nodes: usize,
        culled_chunks: usize,
    ) {
        if rt_measure_enabled() {
            eprintln!(
                "{}",
                format_rt_measure_build(
                    builder,
                    self.phase_ms("world"),
                    self.phase_ms("prep"),
                    self.phase_ms("prune"),
                    self.phase_ms("tree"),
                    self.phase_ms("renderer"),
                    self.phase_ms("textures"),
                    build_ms,
                    leaves,
                    nodes,
                    fine_leaves,
                    fine_nodes,
                    culled_chunks,
                )
            );
        }
    }
}

/// The `[rt-measure] build ...` console line. Pure, so the
/// format is unit-tested without a GPU or an environment.
#[allow(clippy::too_many_arguments)]
fn format_rt_measure_build(
    builder: &str,
    world_ms: f64,
    prep_ms: f64,
    prune_ms: f64,
    tree_ms: f64,
    renderer_ms: f64,
    textures_ms: f64,
    build_ms: f64,
    leaves: usize,
    nodes: usize,
    fine_leaves: usize,
    fine_nodes: usize,
    culled_chunks: usize,
) -> String {
    format!(
        "[rt-measure] build builder={builder} world_ms={world_ms:.2} \
         prep_ms={prep_ms:.2} prune_ms={prune_ms:.2} tree_ms={tree_ms:.2} \
         renderer_ms={renderer_ms:.2} textures_ms={textures_ms:.2} \
         build_ms={build_ms:.2} leaves={leaves} nodes={nodes} \
         fine_leaves={fine_leaves} fine_nodes={fine_nodes} \
         culled_chunks={culled_chunks}"
    )
}

/// The `[rt-measure] frame ...` console line. Pure, as above.
#[allow(clippy::too_many_arguments)]
fn format_rt_measure_frame(
    cached: bool,
    width: u32,
    height: u32,
    leaves: usize,
    nodes: usize,
    fine_leaves: usize,
    fine_nodes: usize,
    culled_chunks: usize,
    build_ms: f64,
    trace_wall_ms: f64,
    target: (f32, f32),
    yaw_deg: f32,
    pitch_deg: f32,
    distance: f32,
) -> String {
    format!(
        "[rt-measure] frame cached={cached} size={width}x{height} \
         leaves={leaves} nodes={nodes} fine_leaves={fine_leaves} \
         fine_nodes={fine_nodes} culled_chunks={culled_chunks} \
         build_ms={build_ms:.2} trace_wall_ms={trace_wall_ms:.2} \
         target=({:.1},{:.1}) yaw={yaw_deg:.1} pitch={pitch_deg:.1} \
         distance={distance:.1}",
        target.0, target.1
    )
}

/// Fake-data material resolution: mesher fake tile id -> UltiCa
/// game id whose voxelizer material stands in for it. Every id here
/// was verified present in the real UltiCa `materials.json`
/// (2026-11-15). Real scenes resolve through TileDefs instead —
/// this table exists so the fake house can exercise the texture
/// path end to end.
pub fn fake_material_ids() -> std::collections::HashMap<u32, String> {
    use mesher::block::*;
    [
        (TILE_FLOOR_WOOD, "t_floor_primitive"), // rough plank floor
        (TILE_WALL, "t_wall"),
        (TILE_DOOR, "t_door_c"),
        (TILE_WINDOW, "t_window"),
        (TILE_ROOF, "t_shingle_flat_roof"),
        (TILE_GROUND, "t_grass"),
        (TILE_FENCE, "t_chainfence"),
        (TILE_WATER, "t_water_dp"),
        (TILE_FOLIAGE, "t_tree"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_string()))
    .collect()
}

/// Phase 2d, world half: rewrite the fake house's multitile voxels
/// in `world` to virtual material ids for their connection masks
/// (same-material adjacency — the fake-data rule). Which numeric
/// ids are multitile comes from the voxelizer table in `dir`
/// through the same fake id map the spec builder uses, so the two
/// halves can never disagree about a material. Must run *before*
/// `build_tree`: the virtual ids ride into the tree's side-table.
/// Returns the assignments the spec builder must emit variants for.
///
/// Materials carrying a shore set (water) are NOT rewritten here:
/// the shore system is water's connection system — an 8-neighbor
/// superset of the cardinal multitile rule — and
/// [`prepare_fake_shore_variants`] recognizes water cells by their
/// base id. Rewriting water to multitile virtual ids first left
/// no cell carrying the base id, so the shore pass silently
/// matched nothing and every water tile kept its plain top.
pub fn prepare_fake_variants(
    world: &mut VoxelWorld,
    dir: &std::path::Path,
) -> Result<Vec<treebuild::connect::VariantAssignment>, CaptureError> {
    prepare_variants_with(world, dir, &fake_material_ids())
}

/// [`prepare_fake_variants`] keyed by a caller-supplied id
/// map (numeric block id -> game string id) — the wire
/// world's form (Lane H), where the numeric ids are wire
/// terrain ids and the map is the scene's
/// [`crate::wire::WireScene::material_ids`].
pub fn prepare_variants_with(
    world: &mut VoxelWorld,
    dir: &std::path::Path,
    id_map: &std::collections::HashMap<u32, String>,
) -> Result<Vec<treebuild::connect::VariantAssignment>, CaptureError> {
    let table = crate::materials::MaterialTable::load_cached(dir)
        .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
    let multitile_ids: std::collections::HashSet<u32> = id_map
        .iter()
        .filter(|(_, game_id)| {
            table
                .get(game_id)
                .is_some_and(|m| m.multitile && m.shore_layers.is_empty())
        })
        .map(|(num, _)| *num)
        .collect();
    Ok(treebuild::connect::assign_variants(
        world,
        |id| multitile_ids.contains(&id),
        treebuild::connect::same_material,
    ))
}

/// Stage F part 2, world half: rewrite the world's shore water
/// voxels to virtual material ids for their 8-neighbor water
/// masks. Which numeric ids are water comes from the voxelizer
/// table in `dir` (materials carrying a shore set) through the
/// same fake id map the spec builder uses. Must run *after*
/// [`prepare_fake_variants`] (shore virtual ids allocate above
/// the multitile ones) and *before* `build_tree`. Water cells
/// still carry their base ids at this point because
/// `prepare_fake_variants` excludes shore materials from its
/// rewrite. Returns the assignments the spec builder must emit
/// shore entries for.
pub fn prepare_fake_shore_variants(
    world: &mut VoxelWorld,
    dir: &std::path::Path,
) -> Result<Vec<crate::shore::ShoreAssignment>, CaptureError> {
    prepare_shore_variants_with(world, dir, &fake_material_ids())
}

/// [`prepare_fake_shore_variants`] keyed by a caller-supplied
/// id map — the wire world's form (Lane H).
pub fn prepare_shore_variants_with(
    world: &mut VoxelWorld,
    dir: &std::path::Path,
    id_map: &std::collections::HashMap<u32, String>,
) -> Result<Vec<crate::shore::ShoreAssignment>, CaptureError> {
    let table = crate::materials::MaterialTable::load_cached(dir)
        .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
    let water_ids: std::collections::HashSet<u32> = id_map
        .iter()
        .filter(|(_, game_id)| {
            table
                .get(game_id)
                .is_some_and(|m| !m.shore_layers.is_empty())
        })
        .map(|(num, _)| *num)
        .collect();
    Ok(crate::shore::assign_shore_variants(world, &|id| {
        water_ids.contains(&id)
    }))
}

/// Stage F part 2 (border height-blending), world half: rewrite
/// the world's macro-border voxels to virtual material ids for
/// their `(base, neighbor, dir)` blend triples. Which numeric
/// ids carry a macro (and its span) comes from the voxelizer
/// table in `dir` through the same fake id map the spec builder
/// uses. Must run *after* [`prepare_fake_shore_variants`] (blend
/// virtual ids allocate above the shore ones) and *before*
/// `build_tree`. Returns the assignments the spec builder must
/// emit blend entries for.
pub fn prepare_fake_blend_variants(
    world: &mut VoxelWorld,
    dir: &std::path::Path,
) -> Result<Vec<crate::blend::BlendAssignment>, CaptureError> {
    prepare_blend_variants_with(world, dir, &fake_material_ids())
}

/// [`prepare_fake_blend_variants`] keyed by a caller-supplied
/// id map — the wire world's form (Lane H).
pub fn prepare_blend_variants_with(
    world: &mut VoxelWorld,
    dir: &std::path::Path,
    id_map: &std::collections::HashMap<u32, String>,
) -> Result<Vec<crate::blend::BlendAssignment>, CaptureError> {
    let table = crate::materials::MaterialTable::load_cached(dir)
        .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
    let macro_spans: std::collections::HashMap<u32, u32> = id_map
        .iter()
        .filter_map(|(num, game_id)| {
            table
                .get(game_id)
                .and_then(|m| m.macro_)
                .map(|mc| (*num, mc.span_tiles))
        })
        .collect();
    Ok(crate::blend::assign_blend_variants(world, &|id| {
        macro_spans.get(&id).copied()
    }))
}

/// Attach voxelizer textures from `dir` to `scene`, resolving the
/// fake house's material ids. `assignments` are the Phase 2d
/// variants [`prepare_fake_variants`] rewrote the world with and
/// `shore_assignments` the Stage F part 2 shore variants
/// [`prepare_fake_shore_variants`] rewrote it with (both empty
/// for an unprepared world — the spec is then exactly the
/// pre-2d base spec). Returns the build stats.
pub fn attach_fake_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &mut treebuild::render::RtScene,
    dir: &std::path::Path,
    assignments: &[treebuild::connect::VariantAssignment],
    shore_assignments: &[crate::shore::ShoreAssignment],
    blend_assignments: &[crate::blend::BlendAssignment],
    veh_mats: Option<&crate::scene_prep::VehicleMaterials>,
) -> Result<
    (
        crate::textures::TextureStats,
        treebuild::render::TextureSpec,
    ),
    CaptureError,
> {
    attach_textures_with(
        device,
        queue,
        scene,
        dir,
        &fake_material_ids(),
        assignments,
        shore_assignments,
        blend_assignments,
        veh_mats,
    )
}

/// [`attach_fake_textures`] keyed by a caller-supplied id
/// map — the wire world's form (Lane H).
#[allow(clippy::too_many_arguments)]
pub fn attach_textures_with(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &mut treebuild::render::RtScene,
    dir: &std::path::Path,
    base_id_map: &std::collections::HashMap<u32, String>,
    assignments: &[treebuild::connect::VariantAssignment],
    shore_assignments: &[crate::shore::ShoreAssignment],
    blend_assignments: &[crate::blend::BlendAssignment],
    veh_mats: Option<&crate::scene_prep::VehicleMaterials>,
) -> Result<
    (
        crate::textures::TextureStats,
        treebuild::render::TextureSpec,
    ),
    CaptureError,
> {
    let table = crate::materials::MaterialTable::load_cached(dir)
        .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
    let mut id_map = base_id_map.clone();
    if let Some(vm) = veh_mats {
        id_map.extend(vm.id_map.iter().map(|(k, v)| (*k, v.clone())));
    }
    let state_assignments: &[crate::textures::StateVariantAssignment] = match veh_mats {
        Some(vm) => &vm.state_assignments,
        None => &[],
    };
    let (spec, stats) = crate::textures::build_texture_spec_all(
        &table,
        dir,
        &id_map,
        assignments,
        shore_assignments,
        blend_assignments,
        state_assignments,
        false,
    )
    .map_err(CaptureError::Device)?;
    scene
        .attach_textures(device, queue, &spec)
        .map_err(CaptureError::Device)?;
    Ok((stats, spec))
}

/// The fake-house voxel world for a set of visible game z-levels.
pub fn world_for_levels(visible_levels: &[i32]) -> VoxelWorld {
    world_for_levels_v(visible_levels, None)
}

/// [`world_for_levels`] with a vehicle scene stamped into the
/// filtered map before conversion (Phase 8 wiring — the RT path
/// consumes the same stamped blocks the raster path meshes).
pub fn world_for_levels_v(
    visible_levels: &[i32],
    vehicles: Option<&crate::frame::VehicleScene>,
) -> VoxelWorld {
    world_for_levels_sv(visible_levels, vehicles, false)
}

/// [`world_for_levels_v`] over the sample scene instead of the
/// fake house.
pub fn world_for_levels_sv(
    visible_levels: &[i32],
    vehicles: Option<&crate::frame::VehicleScene>,
    sample: bool,
) -> VoxelWorld {
    world_for_levels_svm(visible_levels, vehicles, sample, None)
}

/// [`world_for_levels_sv`] with resolved vehicle materials: the
/// vehicles stamp with their per-vpart material block ids, so
/// the tree carries them and the attached texture spec shades
/// them with the vparts' sprites.
pub fn world_for_levels_svm(
    visible_levels: &[i32],
    vehicles: Option<&crate::frame::VehicleScene>,
    sample: bool,
    veh_mats: Option<&crate::scene_prep::VehicleMaterials>,
) -> VoxelWorld {
    let scale = mesher::scale::WorldScale::default();
    let map = if sample {
        world::build_sample_scene(scale)
    } else {
        world::build_fake_house(scale)
    };
    let mut filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
    if let Some(v) = vehicles {
        crate::scene_prep::stamp_vehicles_mapped(&mut filtered, v, veh_mats);
    }
    let mut world = VoxelWorld::from_chunk_map(&filtered);
    stamp_top_open(&mut world, &map);
    world
}

/// Phase 10 (§3.4): the RT sky-exposure feed — option (a),
/// the game's own test (`is_outside && !is_roofed`), exported
/// per tile on the wire since 10.1 and carried into the engine
/// by the light grid's `outside` field since 10.6 wired the
/// proto adapter through. A cell is sky-exposed iff its
/// containing game tile is outside.
///
/// Wave 2's interim feed was an engine-side column scan over
/// a reference world (§3.4 option (b)): exposed iff no opaque
/// cell sits above in the column. It disagreed with the game
/// exactly where geometry and exposure part ways — perimeter
/// wall tiles (a roof slab sits above the wall column, but
/// the game calls the wall tile exposed) and cover the world
/// geometry does not model (a bridge overhead). 10.6 retired
/// the scan; this feed is the wire's only. Exposure is a
/// property of the game world, not of the view, so no
/// reference world is needed: a cutaway cannot un-roof a
/// room because the grid never knew about the cutaway.
pub struct SkyExposure {
    tiles: crate::frame::SkyExposure,
    min_game_z: i32,
    per: i32,
}

impl SkyExposure {
    /// The feed from a scene's light grid (whose tiles carry
    /// the wire `outside` verdicts) at the scene's minimum
    /// game z.
    pub fn from_grid(grid: &lighting::LightGrid, min_game_z: i32) -> Self {
        Self {
            tiles: crate::frame::SkyExposure::from_grid(grid),
            min_game_z,
            per: mesher::scale::WorldScale::default()
                .blocks_per_z_level
                .max(1) as i32,
        }
    }

    /// Exposed iff the containing game tile of block coords
    /// (`x`, `y`, `z`) is outside.
    pub fn exposed(&self, x: i32, y: i32, z: i32) -> bool {
        let tile = [x, y, self.min_game_z + z.div_euclid(self.per)];
        self.tiles.factor(tile) > 0.0
    }

    /// Stamp the feed onto every cell of `world` (coarse coords).
    pub fn apply(&self, world: &mut VoxelWorld) {
        let cells: Vec<([i32; 3], treebuild::world::VoxelCell)> =
            world.iter().map(|(p, c)| (*p, *c)).collect();
        for (pos, mut cell) in cells {
            cell.sky_exposed = self.exposed(pos[0], pos[1], pos[2]);
            world.set(pos, cell);
        }
    }
}

/// Top-face sun override (2026-11-30, Joey's call): stamp each
/// cell's `top_open` from the UNFILTERED map — a cell is
/// top-open iff it is the highest occupied cell of its (x, y)
/// column there. Judged pre-cutaway on purpose: a roof the
/// cutaway filter removed must not make the floor below "open"
/// (and when the roof is in the world, the RT shader's sun
/// shadow ray gates the light anyway). The shader reads the
/// stamp as FLAG_TOP_OPEN and gives an up-facing face the full
/// sky factor for the direct sun/moon term only, so a wall
/// tile the game's outside cache stamped indoors no longer
/// renders its sky-facing top in pure zenith light.
pub fn stamp_top_open(world: &mut VoxelWorld, unfiltered: &mesher::chunk::ChunkMap) {
    let col_max = column_tops(unfiltered);
    let cells: Vec<([i32; 3], treebuild::world::VoxelCell)> =
        world.iter().map(|(p, c)| (*p, *c)).collect();
    for (pos, mut cell) in cells {
        cell.top_open = match col_max.get(&(pos[0], pos[1])) {
            Some(&m) => pos[2] >= m,
            None => true,
        };
        world.set(pos, cell);
    }
}

/// Highest occupied block z per (x, y) column of the
/// UNFILTERED map — the shared input to both top-open
/// stamps (coarse and fine).
fn column_tops(
    unfiltered: &mesher::chunk::ChunkMap,
) -> std::collections::HashMap<(i32, i32), i32> {
    let mut col_max: std::collections::HashMap<(i32, i32), i32> =
        std::collections::HashMap::new();
    for chunk in unfiltered.chunks.values() {
        let origin = chunk.origin();
        for z in 0..chunk.grid.size[2] as i32 {
            for y in 0..chunk.grid.size[1] as i32 {
                for x in 0..chunk.grid.size[0] as i32 {
                    if chunk.grid.get(x, y, z).is_air() {
                        continue;
                    }
                    let wx = origin[0] + x;
                    let wy = origin[1] + y;
                    let wz = origin[2] + z;
                    let e = col_max.entry((wx, wy)).or_insert(wz);
                    if wz > *e {
                        *e = wz;
                    }
                }
            }
        }
    }
    col_max
}

/// [`stamp_top_open`] for the fine (prop) world, whose cells
/// are in fine coordinates (`mesher::fine::FINE` per block):
/// a fine cell is top-open iff its containing coarse block
/// reaches the unfiltered column top — a prop under a roof
/// the cutaway removed stays closed, a prop outdoors (its
/// cells at or above the column's highest coarse block, the
/// furniture block it replaced included) stays open. The
/// props builders originally never stamped either world, so
/// every cell kept `from_chunk_map` / `from_fine_layer`'s
/// `top_open: true` default and interior top faces took
/// direct sun in the props path only (the phase9 blank-tile
/// gate's 26,073 px: placements were masked correctly, the
/// coarse world around them was sunlit where the stamped
/// coarse-only frame was not).
pub fn stamp_top_open_fine(world: &mut VoxelWorld, unfiltered: &mesher::chunk::ChunkMap) {
    let col_max = column_tops(unfiltered);
    let cells: Vec<([i32; 3], treebuild::world::VoxelCell)> =
        world.iter().map(|(p, c)| (*p, *c)).collect();
    for (pos, mut cell) in cells {
        let tile = (
            pos[0].div_euclid(mesher::fine::FINE),
            pos[1].div_euclid(mesher::fine::FINE),
        );
        let coarse_z = pos[2].div_euclid(mesher::fine::FINE);
        cell.top_open = match col_max.get(&tile) {
            Some(&m) => coarse_z >= m,
            None => true,
        };
        world.set(pos, cell);
    }
}

/// Phase 2h.3: the lit form of [`world_for_levels`] — the Phase 7
/// wiring contract (docs/phase7-lighting.md §12, RT half) applied
/// before the tree build:
///
/// 1. A voxel whose tile the shared `VisibilityMask` marks
///    `Hidden` (`BLANK` / never seen) is **skipped entirely** — a
///    BLANK voxel never enters the tree, so no primary, shadow or
///    AO ray can reveal it (the same predicate the raster mask
///    uses; one contract, two renderers).
/// 2. A `MEMORIZED` voxel carries Phase 7's pinned presentation
///    in its color (`lighting::present_color`: 0.30
///    saturation-keep × 0.45 brightness) and `LIT_MEMORIZED` as
///    its side-table lit value — the tracer's scalar shading
///    (sun × `lit_factor` × AO) preserves that saturation, and
///    `FLAG_MEMORIZED` is deliberately *not* set, so the tracer
///    does not apply its own second desaturation on top.
/// 3. A visible voxel keeps its albedo; its side-table lit value
///    is the game's own `LitLevel` (the schema numbering is the
///    treebuild `LIT_*` numbering), so the tracer's per-tile
///    output stays capped by the game's visibility truth via
///    `lit_factor` (Phase 7 §12.3).
pub fn world_for_levels_lit(
    visible_levels: &[i32],
    lit: &crate::frame::LightingScene,
) -> VoxelWorld {
    world_for_levels_lit_v(visible_levels, lit, None)
}

/// [`world_for_levels_lit`] with a vehicle scene: the vehicles
/// are stamped into the base world first, so the visibility
/// contract below governs their voxels exactly like terrain
/// (a part on a BLANK tile never enters the tree).
pub fn world_for_levels_lit_v(
    visible_levels: &[i32],
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
) -> VoxelWorld {
    world_for_levels_lit_sv(visible_levels, lit, vehicles, false)
}

/// [`world_for_levels_lit_v`] over the sample scene.
pub fn world_for_levels_lit_sv(
    visible_levels: &[i32],
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    sample: bool,
) -> VoxelWorld {
    world_for_levels_lit_svm(visible_levels, lit, vehicles, sample, None)
}

/// [`world_for_levels_lit_sv`] with resolved vehicle materials
/// (see [`world_for_levels_svm`]).
pub fn world_for_levels_lit_svm(
    visible_levels: &[i32],
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    sample: bool,
    veh_mats: Option<&crate::scene_prep::VehicleMaterials>,
) -> VoxelWorld {
    let base = world_for_levels_svm(visible_levels, vehicles, sample, veh_mats);
    apply_lit_contract(base, lit)
}


/// Material id of the FP unseen fill: no material. Both
/// tracers bounds-check `material_id` against the texture
/// spec and fall back to the flat cell colour (black), so
/// the fill can never sample a real tile's texture. It is
/// stamped AFTER variant/shore/blend preparation, whose
/// virtual-id allocation keys on the world's max material
/// id and must never see this sentinel.
const FP_UNSEEN_MATERIAL_ID: u32 = u32::MAX;

/// First-person Phase 1, item 3 spike — what data actually
/// distinguishes above/below cases at build time:
/// - The light grid carries per tile: lit/seen (=> Visibility),
///   `outside` (the game's `is_outside && !is_roofed`), and
///   `occluding` (full-height opaque terrain). It carries NO
///   terrain id, so "ground vs open air vs water vs furniture"
///   at a Hidden tile is indistinguishable here.
/// - The built map carries blocks, but a roof slab (the
///   `roof_result` slab at the base of the level above) and an
///   upper storey's floor slab are the same shape: one slab
///   block at a level's base. Both are the ceiling of the
///   tile below, so the policy treats them as one case.
/// Chosen assistant defaults from that data:
/// - Above (player z + 1) Hidden + outside: unseen outdoor
///   air — left empty, sky shows (background grid passes it).
/// - Above Hidden + not outside: enclosed unseen volume —
///   no fill above the ceiling slab; the slab itself is kept
///   (below) and the background class blackens escapes.
/// - The ceiling slab over a seen tile is kept even when the
///   level above is Hidden, presented with the tile below's
///   light (the room it ceilings), not the unseen level's.
///   Without this, the visibility contract drops the slab
///   with its Hidden level and the FP camera sees sky through
///   the ceiling — the Phase 0 black-ceiling defect's twin.
/// - Below (player z - 1) Hidden: a black floor slab at that
///   level's base (ground-slab height), whatever it really
///   is — ground, shaft or basement ceiling space all read
///   as unseen black one level down, never as real contents.
/// - At player z Hidden: the full-storey black volume
///   (item 2), outside or not — at eye level an unseen tile
///   is a wall of unknown, and the game marking it Hidden
///   means it is beyond sight, not open air the player can
///   see across (that tile would be Visible).
fn fp_ceiling_slab_presentation(
    tile: [i32; 3],
    block_z: i32,
    per: i32,
    lit: &crate::frame::LightingScene,
    policy: ScenePolicy,
) -> Option<(lighting::TileLight, lighting::Visibility)> {
    let player = policy.player_tile()?;
    if tile[2] != player[2] + 1 || block_z.rem_euclid(per) != 0 {
        return None;
    }
    let below = [tile[0], tile[1], player[2]];
    let below_light = lit.grid.get(below[0], below[1], below[2]);
    let below_vis = below_light.visibility();
    if below_vis == lighting::Visibility::Hidden {
        return None;
    }
    Some((below_light, below_vis))
}

/// Stamp the FP unseen fill into a coarse world (items 2-3):
/// storey-height black volumes on Hidden tiles at the
/// player's z, black floor slabs on Hidden tiles below.
/// Above the player nothing is stamped (outside air stays
/// empty; enclosed above is ceiling slab + background).
/// Call AFTER variant/shore/blend preparation (see
/// `FP_UNSEEN_MATERIAL_ID`) and before frustum prune/tree
/// build, so the fill occludes primary/shadow/AO rays and
/// writes depth like real geometry. Orbit: no-op.
fn stamp_fp_unseen(
    world: &mut VoxelWorld,
    lit: &crate::frame::LightingScene,
    policy: ScenePolicy,
) {
    let Some(player) = policy.player_tile() else {
        return;
    };
    let per = mesher::scale::WorldScale::default()
        .blocks_per_z_level
        .max(1) as i32;
    let black = treebuild::world::VoxelCell {
        color: [0.0, 0.0, 0.0],
        alpha: 1.0,
        material_id: FP_UNSEEN_MATERIAL_ID,
        // LIT_BLANK: lit_factor 0 in both tracers — plain
        // unlit black even if a future shade term reads the
        // albedo differently.
        lit: treebuild::world::LIT_BLANK,
        flags: 0,
        sky_exposed: false,
        top_open: false,
        sheltered_shell: false,
    };
    for (tile, t) in lit.grid.iter_tiles() {
        if t.visibility() != lighting::Visibility::Hidden {
            continue;
        }
        // Phase 5 build bound: no black volume beyond the
        // radius (background rule covers it, nothing leaks).
        if !crate::scene_policy::within_fp_build_radius(player, tile[0], tile[1]) {
            continue;
        }
        let height = if tile[2] == player[2] {
            per // storey-height volume at eye level
        } else if tile[2] == player[2] - 1 {
            1 // black floor slab below
        } else {
            continue;
        };
        let base = (tile[2] - lit.min_game_z) * per;
        for bz in base..base + height {
            world.set([tile[0], tile[1], bz], black);
        }
    }
}

/// Omit the fine model on the player's own tile (item 5):
/// remove every fine cell whose containing tile is the
/// player tile. Post-stamp removal (not a placement filter)
/// so the coarse tile the model suppressed stays suppressed
/// — a stair tile keeps its floor slab, not its full-height
/// coarse column. The player's own entity sprite is Phase 2
/// and is NOT removed here. Orbit: no-op.
fn remove_own_tile_fine(
    fine_world: &mut VoxelWorld,
    min_game_z: i32,
    policy: ScenePolicy,
) {
    let Some(player) = policy.player_tile() else {
        return;
    };
    let per = mesher::scale::WorldScale::default()
        .blocks_per_z_level
        .max(1) as i32;
    let cells: Vec<[i32; 3]> = fine_world
        .iter()
        .map(|(pos, _)| *pos)
        .filter(|pos| {
            let tile = [
                pos[0].div_euclid(mesher::fine::FINE),
                pos[1].div_euclid(mesher::fine::FINE),
                min_game_z + pos[2].div_euclid(per * mesher::fine::FINE),
            ];
            tile == player
        })
        .collect();
    for pos in cells {
        fine_world.remove(pos);
    }
}

/// The Phase 7 §12 RT contract applied to an already-built
/// base world (sky exposure from the grid, BLANK voxels dropped,
/// MEMORIZED presentation pinned, visible voxels carrying the
/// game's lit level) — source-agnostic: the fixture worlds
/// above and the wire-fed world below both take it.
fn apply_lit_contract(base: VoxelWorld, lit: &crate::frame::LightingScene) -> VoxelWorld {
    apply_lit_contract_policy(base, lit, ScenePolicy::Orbit)
}

/// [`apply_lit_contract`] under a scene policy. Orbit is the
/// contract verbatim; FP additionally keeps ceiling slabs
/// over seen tiles (item 3, see
/// [`fp_ceiling_slab_presentation`]). The black unseen fill
/// is stamped separately, after variant preparation
/// ([`stamp_fp_unseen`]).
fn apply_lit_contract_policy(
    mut base: VoxelWorld,
    lit: &crate::frame::LightingScene,
    policy: ScenePolicy,
) -> VoxelWorld {
    // Phase 10 (10.6): sky exposure from the scene's light
    // grid — the wire outside[] feed (see SkyExposure).
    SkyExposure::from_grid(&lit.grid, lit.min_game_z).apply(&mut base);
    let mask = lighting::VisibilityMask::new(&lit.grid);
    let per = mesher::scale::WorldScale::default().blocks_per_z_level.max(1) as i32;
    let mut out = VoxelWorld::new();
    for (pos, cell) in base.iter() {
        // VoxelWorld coords are block coords: x/y are tile units
        // (1 block per tile horizontally), z is blocks.
        let tile = [pos[0], pos[1], lit.min_game_z + pos[2] / per];
        let mut vis = mask.visibility(tile[0], tile[1], tile[2]);
        let mut tile_light = lit.grid.get(tile[0], tile[1], tile[2]);
        if !lighting::include_in_tree(vis) {
            // FP ceiling slab over a seen tile: kept, with
            // the room below's presentation (item 3).
            match fp_ceiling_slab_presentation(tile, pos[2], per, lit, policy) {
                Some((below_light, below_vis)) => {
                    tile_light = below_light;
                    vis = below_vis;
                }
                None => continue, // BLANK: never enters the tree
            }
        }
        let mut cell = *cell;
        // Sheltered top (2026-12-24, Joey's call): a roof covers
        // every sheltered tile's column — explicit level above
        // or the implicit roof_result roof — and cutaway removes
        // it visually only, so no sheltered cell's up face is
        // open to the sky. This retires the Nov-30 top-sun
        // override for sheltered tiles (genuinely open tops are
        // outside=true and already take full sky factor); the
        // stamp_top_open column judgment still governs fake
        // scenes with no outside data. A sheltered occluding
        // (shell) cell additionally carries the sheltered-shell
        // stamp so the shade clamps its up face to the enclosed
        // LOW band instead of the shell tile's BRIGHT.
        if !tile_light.outside {
            cell.top_open = false;
            if tile_light.occluding {
                cell.sheltered_shell = true;
            }
        }
        match vis {
            lighting::Visibility::Memorized => {
                cell.color = lighting::present_color(cell.color, tile_light);
                cell.lit = treebuild::world::LIT_MEMORIZED;
                cell.flags &= !treebuild::world::FLAG_MEMORIZED;
            }
            lighting::Visibility::Visible => {
                cell.lit = tile_light.lit.0;
            }
            lighting::Visibility::Hidden => unreachable!("filtered above"),
        }
        out.set(*pos, cell);
    }
    out
}

/// Wire-fed scene source (Phase 11 follow-up, Lane A): the RT
/// world for a [`crate::wire::WireScene`] — the same cutaway
/// filter + vehicle stamping the fixture worlds take, over the
/// caller's wire-built map instead of a fixture builder. The
/// lit form is this plus [`apply_lit_contract`], exactly as
/// the fixture pair (`world_for_levels_svm` /
/// `world_for_levels_lit_svm`) composes.
pub fn world_from_wire(
    visible_levels: &[i32],
    wire: &crate::wire::WireScene,
    vehicles: Option<&crate::frame::VehicleScene>,
) -> VoxelWorld {
    world_from_wire_mapped(visible_levels, wire, vehicles, None, [1, -1], true)
}

/// [`world_from_wire`] with per-vpart material block ids
/// (Lane V): the stamped vehicle blocks carry their
/// materials' allocated ids, so the texture attach shades
/// them with the vpart sprites. `mats: None` (or a part the
/// materials didn't resolve) stamps the flat vehicle id,
/// exactly the pre-Lane-V wire path. Callers rendering a
/// wire world pass the scene's OWN vehicles
/// (`wire.vehicles`) — see `build_rt_scene`.
pub fn world_from_wire_mapped(
    visible_levels: &[i32],
    wire: &crate::wire::WireScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    mats: Option<&crate::scene_prep::VehicleMaterials>,
    wall_eye: [i32; 2],
    wall_enabled: bool,
) -> VoxelWorld {
    world_from_wire_mapped_policy(
        visible_levels,
        wire,
        vehicles,
        mats,
        wall_eye,
        wall_enabled,
        ScenePolicy::Orbit,
    )
}

/// [`world_from_wire_mapped`] under a scene policy: FP
/// disables BOTH cuts (conditional roof + wall, item 1) —
/// the filtered map is the plain level filter, and the
/// caller seats `CutawayMode::All` levels. Orbit is the
/// mapped form verbatim.
fn world_from_wire_mapped_policy(
    visible_levels: &[i32],
    wire: &crate::wire::WireScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    mats: Option<&crate::scene_prep::VehicleMaterials>,
    wall_eye: [i32; 2],
    wall_enabled: bool,
    policy: ScenePolicy,
) -> VoxelWorld {
    // The wire filtered map carries the conditional cutaway
    // (Joey 2026-11-30) and the wall cutaway (2026-12-24),
    // as on the raster path. FP cuts neither.
    let cuts = policy.cuts_enabled();
    let mut filtered = wire.filtered_wire_map_cuts(
        visible_levels,
        wall_eye,
        wall_enabled && cuts,
        cuts,
    );
    if let Some(v) = vehicles {
        crate::scene_prep::stamp_vehicles_mapped(&mut filtered, v, mats);
    }
    let mut world = VoxelWorld::from_chunk_map(&filtered);
    stamp_top_open(&mut world, &wire.map);
    world
}

/// Visible levels the capture path uses for a player z (same
/// selection as the raster capture: HideAbove(0)).
pub fn capture_visible_levels(cutaway_z: i32) -> Vec<i32> {
    CutawayMode::HideAbove(0).visible_levels(cutaway_z)
}

/// Build the tree for the capture at `cutaway_z` (no textures —
/// the world keeps its base material ids).
pub fn build_capture_tree(cutaway_z: i32) -> Result<BuiltTree, CaptureError> {
    let world = world_for_levels(&capture_visible_levels(cutaway_z));
    build_tree(&world, BuildConfig::default())
        .map_err(|e| CaptureError::Device(format!("treebuild: {e}")))
}

/// The RT camera framing exactly the raster capture's frame:
/// the shared `CameraMode` eye/target (`frame::
/// capture_camera_mode` — the one seating both renderers
/// read, so the duplicated target-Y = 1.0 orbit construction
/// that used to live here cannot drift from the raster one).
pub fn capture_camera(args: &CaptureArgs, aspect: f32) -> RtCamera {
    let et = crate::frame::capture_camera_mode(args).eye_target();
    RtCamera::from_world(et.eye, et.target, crate::camera::FOV_Y_DEG, aspect)
}

/// One RT capture's full result (the PNG pixels plus the depth
/// buffer the parity gates classify silhouettes with).
pub struct RtCapture {
    pub image: image::RgbaImage,
    pub depth: Vec<f32>,
    pub max_dist: f32,
    pub size: (u32, u32),
    pub leaves: usize,
    pub nodes: usize,
    pub build_ms: f64,
    /// Slice 2 (D7): chunks the frustum prune removed from the
    /// built tree (0 on the unpruned / cached path).
    pub culled_chunks: usize,
    /// Phase 9 (9.5): fine-tree leaf/node counts when the frame
    /// carried props (0 on the coarse-only path).
    pub fine_leaves: usize,
    pub fine_nodes: usize,
    pub distinct_colors: usize,
    /// Texture hookup stats when `args.textures` was set.
    pub texture_stats: Option<crate::textures::TextureStats>,
}

/// A rendered RT frame before readback (Phase 2g.1: the fx
/// wiring composites field volumes + the post stack over these
/// textures, so it needs the frame, not just its pixels).
pub struct RtFrameOut {
    pub color: wgpu::Texture,
    /// Colour texture format: SDR `Rgba8Unorm` (encoded
    /// bytes) or HDR `Rgba16Float` (linear, highlights
    /// above 1.0). The frame copy keys on it.
    pub color_format: wgpu::TextureFormat,
    pub depth: wgpu::Buffer,
    pub max_dist: f32,
    pub camera: RtCamera,
    pub size: (u32, u32),
    /// FSR inputs and the TAA resolve's motion vectors,
    /// carried from the hwrt frame as GPU textures (Step 3
    /// handover): Rg32Float jitter-free motion vectors
    /// (render-res pixels, prev - curr) and R32Float
    /// transparent-overlay reactive alpha, plus the
    /// sub-pixel jitter applied, the mode traced for, and
    /// the history-reset flag. The software tracer produces
    /// none of these: `None` textures, zero jitter,
    /// `FsrMode::Off`, reset — which is how the frame
    /// composition knows to force the native path (FSR is
    /// hw-RT-only in v1).
    pub motion: Option<wgpu::Texture>,
    pub reactive: Option<wgpu::Texture>,
    /// This frame came from the HW pipeline (vs software
    /// fallback). Gates assert it under
    /// CDDA_VOXEL_REQUIRE_HW_RT=1.
    pub hw_traced: bool,
    pub jitter: [f32; 2],
    pub fsr_mode: hwrt::FsrMode,
    pub reset: bool,
    /// Fog gate: true only when the
    /// hardware RT pipeline produced this frame; false
    /// for the software tracer (including HW fallback).
    pub hw_ran: bool,
    pub leaves: usize,
    pub nodes: usize,
    /// Phase 9 (9.5): fine-tree leaf/node counts when the frame
    /// carried props (0 on the coarse-only path).
    pub fine_leaves: usize,
    pub fine_nodes: usize,
    pub build_ms: f64,
    /// Slice 2 (D7): chunks the frustum prune removed from the
    /// built tree (0 on the unpruned / cached path).
    pub culled_chunks: usize,
    pub texture_stats: Option<crate::textures::TextureStats>,
    /// Wall-line LOD fine set the built scene seated
    /// (empty off the wire-props builder): hysteresis
    /// feedback for the live loop, carried on the built
    /// scene so cache hits report the same set.
    pub wall_lod_fine_set: std::collections::BTreeSet<(i32, i32, i32)>,
}

/// A fully built RT scene: the renderer (compiled pipelines),
/// the GPU scene (trees uploaded, textures attached) and the
/// build's bookkeeping. Building one is the expensive half of
/// an RT frame — 64-tree builds for the coarse + fine worlds,
/// texture-spec construction (PNG layer decode + mip chains),
/// GPU uploads and compute-pipeline/shader compilation —
/// while tracing a frame from one is just a dispatch. The
/// one-shot capture path builds and drops one per call; the
/// live windowed loop reuses one through [`RtSceneCache`].
enum HwState {
    NotTried,
    /// Renderer plus the context it was built on. A frame
    /// arriving with a different context (different device)
    /// rebuilds; a frame with no seated context reuses this
    /// one (the temporary-context path below).
    Ready {
        context: std::sync::Arc<hwrt::HwContext>,
        renderer: hwrt::HwRtRenderer,
    },
    Failed,
}

/// Lock the HW state, recovering from poison (plan Step 4):
/// a panic while holding the lock must not panic every
/// later frame. The recovered state resets to `Failed`, so
/// the next frame renders in software and HW stays off for
/// this scene instead of trusting a half-updated renderer.
fn lock_hw_state(
    hw: &std::sync::Mutex<HwState>,
) -> std::sync::MutexGuard<'_, HwState> {
    match hw.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            eprintln!("[hwrt] HW state lock poisoned; HW RT off for this scene, software tracer takes over");
            let mut guard = poisoned.into_inner();
            *guard = HwState::Failed;
            guard
        }
    }
}

pub struct BuiltRtScene {
    renderer: RtRenderer,
    scene: treebuild::render::RtScene,
    /// The coarse voxel world the tree was built from, retained
    /// for the hardware RT pipeline (`hwrt`), which traces
    /// exposed-face triangles instead of the 64-tree.
    world: VoxelWorld,
    /// The fine (prop) world, retained for hwrt at 1/32 scale;
    /// `None` on the coarse-only builder.
    fine_world: Option<VoxelWorld>,
    /// The texture spec attached to the software scene,
    /// retained so hwrt shades with the same layers; `None`
    /// when the scene is untextured.
    texture_spec: Option<treebuild::render::TextureSpec>,
    /// Side-face v span (scene scale blocks per z-level).
    level_blocks: f32,
    /// Persistent hardware renderer for this scene, built
    /// lazily on the first hw frame (BLAS + texture upload
    /// once; frames are uniform write + trace, GPU handover).
    /// A failed build is cached so the software fallback does
    /// not retry GPU setup every frame.
    hw: std::sync::Mutex<HwState>,
    leaves: usize,
    nodes: usize,
    fine_leaves: usize,
    fine_nodes: usize,
    build_ms: f64,
    /// Slice 2 (D7): chunks the frustum prune removed from the
    /// built tree (0 on the unpruned / cached path).
    culled_chunks: usize,
    texture_stats: Option<crate::textures::TextureStats>,
    wall_lod_fine_set: std::collections::BTreeSet<(i32, i32, i32)>,
}

// ---------------------------------------------------------------------
// Hardware RT pipeline wiring (hwrt crate, wgpu 31)
// ---------------------------------------------------------------------
//
// Default-on in the live frame path (Joey, 2026-12-14: exposed
// alongside the software renderer, it is on by default), with
// the software 64-tree tracer as the fallback on any hwrt error
// (unsupported adapter, validation, empty scene). One-shot
// capture/gate entries keep the software path as the oracle
// unless forced. `CDDA_VOXEL_HW_RT` overrides both ways:
// `1`/`on` forces hardware everywhere, `0`/`off` forces
// software everywhere (the A/B switch until the video-options
// toggle lands). Textures and fine props ride along (same
// spec, same fine world); declared hwrt gaps: no
// billboards/emitters/sky-GI in the hw frame. Since Step 2
// of the readback-removal plan the HW pipeline runs on the
// engine's shared device (context seated in CaptureArgs);
// CPU readback + re-upload per frame remains until Step 3,
// everything else GPU-resident across frames.

/// Parse the `CDDA_VOXEL_HW_RT` override: `Some(true)` force
/// hardware, `Some(false)` force software, `None` caller default.
fn parse_hw_rt_env(value: Option<&str>) -> Option<bool> {
    match value {
        Some("1") | Some("on") | Some("true") => Some(true),
        Some("0") | Some("off") | Some("false") => Some(false),
        _ => None,
    }
}

fn hw_rt_env_override() -> Option<bool> {
    parse_hw_rt_env(std::env::var("CDDA_VOXEL_HW_RT").ok().as_deref())
}

/// AO shade mode for the RT tracers (AO-modes lane,
/// 2026-12-15): the frame's confirmed AO mode
/// (`CaptureArgs::ao_mode`, seated from the Video setting
/// with the env override above it — see
/// `video::ao_env_override`) maps to the shade term both
/// tracers compute. GTAO maps to no shade AO: the depth
/// post pass in `frame::composite_overlays` owns AO, so
/// there is no double AO.
fn ao_shade(mode: crate::video::AoMode) -> treebuild::render::AoShade {
    match mode {
        crate::video::AoMode::Base => treebuild::render::AoShade::Occupancy,
        crate::video::AoMode::Gtao => treebuild::render::AoShade::None,
        crate::video::AoMode::RayTraced => treebuild::render::AoShade::RayTraced,
    }
}

/// Log the hardware capability ladder once, at the first hw
/// attempt: summary + one line per failed rung, so a PC run's
/// console says exactly which of RT/shadows/FSR are live and
/// why the rest are not.
fn log_hw_caps_once() {
    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    match hwrt::probe_caps() {
        Ok(caps) => {
            eprintln!("[hwrt] caps: {}", caps.summary());
            for reason in &caps.reasons {
                eprintln!("[hwrt] caps: {reason}");
            }
        }
        Err(error) => eprintln!("[hwrt] caps probe failed: {error}"),
    }
}

fn log_hw_rt_fallback_once(error: &hwrt::HwRtError) {
    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("[hwrt] falling back to software RT tracer: {error}");
    }
}

/// Trace `built.world` through the hardware pipeline and upload
/// the frame into the same `RtFrameOut` shape the software
/// tracer produces (Rgba8Unorm color texture + linear depth
/// buffer, `max_dist` on miss), so fx/present/readback
/// downstream are unchanged.
#[allow(clippy::too_many_arguments)]
fn try_render_hw_rt(
    built: &BuiltRtScene,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    hw_context: Option<&std::sync::Arc<hwrt::HwContext>>,
    camera: RtCamera,
    size: (u32, u32),
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    ao: crate::video::AoMode,
    jitter: Option<[f32; 2]>,
    fsr_mode: hwrt::FsrMode,
    background: &lighting::BackgroundPolicy,
    background_grid: &std::sync::Arc<lighting::BackgroundGrid>,
    hdr: bool,
) -> Result<RtFrameOut, hwrt::HwRtError> {
    let mut config = hwrt::HwRtConfig {
        // Match the software tracer's miss depth (treebuild
        // uniforms default) so depth consumers see one contract.
        max_distance: 1000.0,
        ..Default::default()
    };
    config.ao = ao_shade(ao);
    // TAA lane: temporal jitter drives the HW ray
    // generation + motion vectors without FSR (the
    // config field is decoupled from fsr_mode, which
    // stays Off while dispatch is a stub).
    config.temporal_jitter = jitter;
    if let Some(emitters) = emitters {
        config.emitters = *emitters;
    }
    if let Some(sky) = sky {
        // Sky block is grid-space by the entry contract.
        config.sky = *sky;
    }
    // Black-unseen: primary-miss classification (the
    // renderer drains its ring on an inside/outside flip).
    config.background = *background;
    config.background_grid = background_grid.clone();
    config.hdr = hdr;
    log_hw_caps_once();
    // FSR (dispatch plan slice 1): the caller resolved the
    // mode (CaptureArgs, CDDA_VOXEL_FSR override first) and
    // the render size; trace jittered at render resolution
    // and carry MVs/reactive/jitter/reset out in RtFrameOut.
    // Real dispatch is slice 3 (PC-verified); until then the
    // frame composition upscales with the declared
    // pass-through bilinear stand-in, so an on-mode logs the
    // dispatch stub's reason once instead of silently
    // claiming FSR ran.
    config.fsr_mode = fsr_mode;
    if let Some(reason) = crate::fsr::attempt_once(fsr_mode) {
        static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!(
                "[fsr] mode={fsr_mode:?} dispatch unavailable: {reason}; \
                 tracing at render resolution with pass-through upscale"
            );
        }
    }
    let frame = {
        let mut hw = lock_hw_state(&built.hw);
        // A seated context from a different device than the
        // cached renderer's rebuilds the renderer; no seated
        // context reuses the cached one, and the first frame
        // with neither builds a temporary context on this
        // device (one-shot entries / gates that did not seat
        // one — pipeline compile included, documented in
        // hwrt::own_device_context's live-path note).
        let stale = match (&*hw, hw_context) {
            (HwState::Ready { context, .. }, Some(seated)) => context.id() != seated.id(),
            _ => false,
        };
        if stale {
            *hw = HwState::NotTried;
        }
        if matches!(*hw, HwState::NotTried) {
            let context = match hw_context {
                Some(context) => Ok(context.clone()),
                None => hwrt::HwContext::new(device.clone(), queue.clone(), None),
            };
            *hw = match context.and_then(|context| {
                hwrt::renderer_for_scene(
                    context.clone(),
                    &built.world,
                    built.fine_world.as_ref(),
                    built.texture_spec.as_ref(),
                    built.level_blocks,
                )
                .map(|renderer| (context, renderer))
            }) {
                Ok((context, renderer)) => HwState::Ready { context, renderer },
                Err(error) => {
                    log_hw_rt_fallback_once(&error);
                    HwState::Failed
                }
            };
        }
        match &mut *hw {
            HwState::Ready { renderer, .. } => {
                renderer.render(&config, &hwrt::HwRtCamera::from(camera), size)?
            }
            _ => {
                return Err(hwrt::HwRtError::Unsupported(
                    "hardware renderer unavailable for this scene".into(),
                ))
            }
        }
    };
    let (width, height) = (frame.width, frame.height);
    // GPU handover (Step 3): the hwrt outputs already live
    // on this device; composition consumes them directly.
    Ok(RtFrameOut {
        color: frame.color,
        color_format: if hdr {
            wgpu::TextureFormat::Rgba16Float
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        depth: frame.depth,
        max_dist: config.max_distance,
        camera: RtCamera {
            eye: glam::Vec3::from_array(frame.camera.eye),
            target: glam::Vec3::from_array(frame.camera.target),
            fov_y_deg: frame.camera.fov_y_deg,
            aspect: frame.camera.aspect,
        },
        size: (width, height),
        motion: frame.motion,
        reactive: frame.reactive,
        hw_traced: true,
        jitter: frame.jitter,
        fsr_mode: frame.fsr_mode,
        reset: frame.reset,
        hw_ran: true,
        leaves: built.leaves,
        nodes: built.nodes,
        fine_leaves: built.fine_leaves,
        fine_nodes: built.fine_nodes,
        build_ms: frame.stats.blas_build_ms,
        culled_chunks: built.culled_chunks,
        texture_stats: built.texture_stats.clone(),
        wall_lod_fine_set: built.wall_lod_fine_set.clone(),
    })
}

/// Trace one frame from a built scene. Sky/emitters are
/// per-frame uniforms, (re)uploaded here every call — `None`
/// restores the renderer's defaults (neutral sky / no
/// emitters), which is also what a freshly built scene starts
/// with, so a cached scene never leaks a previous frame's sky.
fn render_built_rt(
    built: &BuiltRtScene,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    build_ms: f64,
    cached: bool,
    hw_preferred: bool,
    jitter: Option<[f32; 2]>,
) -> RtFrameOut {
    match sky {
        Some(s) => built.scene.set_sky(queue, s),
        None => built
            .scene
            .set_sky(queue, &lighting::SkyUniforms::neutral()),
    }
    match emitters {
        Some(e) => built.scene.set_emitters(queue, e),
        None => built
            .scene
            .set_emitters(queue, &lighting::EmitterUniforms::empty()),
    }
    // Black-unseen: derive once, seat on both tracers —
    // per-frame input like sky/emitters, deliberately not
    // in RtCacheKey (the built scene does not change).
    let (bg_policy, bg_grid) = crate::frame::background_for(args);
    let bg_grid = std::sync::Arc::new(bg_grid);
    built.scene.set_background(device, queue, &bg_policy, &bg_grid);
    let (width, height) = (args.size.0.max(1), args.size.1.max(1));
    let aspect = width as f32 / height as f32;
    let camera = capture_camera(args, aspect);
    // Hardware pipeline first when preferred (live path) or
    // forced; any hwrt error falls through to the software
    // tracer below. Macro-debug height is a software-only view.
    // FSR on implies the hardware path (FSR is hw-RT-only in
    // v1; the software tracer has no MVs/jitter) unless the
    // env override forces software, in which case the frame
    // below carries FsrMode::Off and the composition forces
    // the native path.
    let hw_wanted = hw_rt_env_override().unwrap_or(hw_preferred || args.fsr_mode.is_on());
    if hw_wanted && !args.macro_debug_height {
        match try_render_hw_rt(
            built,
            device,
            queue,
            args.hw_context.as_ref(),
            camera,
            (width, height),
            sky,
            emitters,
            args.effective_ao_mode(),
            jitter,
            args.fsr_mode,
            &bg_policy,
            &bg_grid,
            args.hdr(),
        ) {
            Ok(out) => return out,
            Err(error) => {
                log_hw_rt_fallback_once(&error);
                // A software frame presents instead: the next
                // HW frame must reset temporal history.
                let mut hw = lock_hw_state(&built.hw);
                if let HwState::Ready { renderer, .. } = &mut *hw {
                    renderer.note_software_fallback();
                }
            }
        }
    }
    let trace_t0 = Instant::now();
    // HDR: the macro-debug view has no HDR variant; the
    // HDR frame wins (a byte copy into the float scene
    // would be invalid), logged once.
    if args.hdr() && args.macro_debug_height {
        static LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        crate::hdr::log_once(
            &LOGGED,
            "macro-debug-height ignored in HDR (no HDR variant)",
        );
    }
    let frame = if args.macro_debug_height && !args.hdr() {
        built.renderer.render_macro_debug_height(
            device,
            queue,
            &built.scene,
            &camera,
            (width, height),
        )
    } else {
        // TAA lane: the SW tracer samples at pixel
        // centre + jitter, the HW convention.
        if args.hdr() {
            built.renderer.render_ao_jittered_hdr(
                device,
                queue,
                &built.scene,
                &camera,
                (width, height),
                true,
                ao_shade(args.effective_ao_mode()),
                jitter.unwrap_or([0.0; 2]),
            )
        } else {
            built.renderer.render_ao_jittered(
                device,
                queue,
                &built.scene,
                &camera,
                (width, height),
                true,
                ao_shade(args.effective_ao_mode()),
                jitter.unwrap_or([0.0; 2]),
            )
        }
    };
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    if rt_measure_enabled() {
        eprintln!(
            "{}",
            format_rt_measure_frame(
                cached,
                width,
                height,
                built.leaves,
                built.nodes,
                built.fine_leaves,
                built.fine_nodes,
                built.culled_chunks,
                build_ms,
                trace_t0.elapsed().as_secs_f64() * 1000.0,
                args.camera_target,
                args.yaw_deg,
                args.pitch_deg,
                args.distance,
            )
        );
    }
    RtFrameOut {
        color: frame.color,
        color_format: if args.hdr() {
            wgpu::TextureFormat::Rgba16Float
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        depth: frame.depth,
        max_dist: frame.max_dist,
        camera,
        size: (width, height),
        // Software tracer: no FSR inputs (see RtFrameOut docs).
        motion: None,
        reactive: None,
        hw_traced: false,
        jitter: [0.0, 0.0],
        fsr_mode: hwrt::FsrMode::Off,
        reset: true,
        hw_ran: false,
        leaves: built.leaves,
        nodes: built.nodes,
        fine_leaves: built.fine_leaves,
        fine_nodes: built.fine_nodes,
        build_ms,
        culled_chunks: built.culled_chunks,
        texture_stats: built.texture_stats.clone(),
        wall_lod_fine_set: built.wall_lod_fine_set.clone(),
    }
}

// ---------------------------------------------------------------------
// Live-loop scene cache (the 0 fps fix, 2026-11-24)
// ---------------------------------------------------------------------

/// Everything about `CaptureArgs` that determines the BUILT RT
/// scene (trees + attached textures). Camera, size, sky and
/// emitters are deliberately absent: they are per-frame
/// uniforms/inputs to the trace, not the build. `bake_mode` and
/// the lighting `env` are absent because the RT build never
/// reads them (the grid + `min_game_z` are what it reads; the
/// raster bake is the env's consumer). Large payloads (light
/// grids, prop model voxels) are folded in as hashes; small
/// payloads are compared exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RtCacheKey {
    snapshot: String,
    cutaway_z: i32,
    textures: Option<std::path::PathBuf>,
    fine_props: bool,
    wire_map: Option<usize>,
    wire_min_game_z: Option<i32>,
    wire_material_ids: Option<Vec<(u32, String)>>,
    wire_props: Option<u64>,
    props: Option<u64>,
    lighting: Option<(i32, u64, Option<u64>)>,
    vehicles: Option<u64>,
    // Wall cutaway (2026-12-24): eye quadrant + toggle are
    // build inputs — orbiting across a cardinal boundary
    // must rebuild, orbiting within a quadrant must not.
    wall_eye_dir: [i32; 2],
    wall_cutaway: bool,
    // First-person scene policy (Phase 1): orbit and FP
    // builds differ (levels, cuts, unseen fill, own-tile
    // omission), and FP builds differ by player tile — the
    // policy is a build input. Heading/pitch are NOT in it:
    // turning the head traces from the held scene. In FP the
    // wall-cutaway fields and cutaway_z above are normalized
    // away in `from_args` (the FP build reads none of them),
    // so a heading-driven wall-eye reseat cannot rebuild.
    scene_policy: ScenePolicy,
    // Wall panels (fine walls, 2026-12-29): the menu
    // toggle changes built geometry (fine panels vs
    // coarse columns), so it is a build input —
    // toggling the row must rebuild, not trace the
    // cached other seating.
    wall_panels: bool,
    // Wall-line LOD radius bits (2026-12-29): the radius
    // reseats the fine/coarse boundary, so it is a build
    // input. The hysteresis previous set is deliberately
    // NOT in the key: it can only change via the live
    // loop's feedback of the set the last build seated,
    // and seating with that set as previous reproduces
    // the same set (band tiles stay fine, inside-radius
    // tiles are fine regardless) -- so a hit under the
    // fed-back set serves exactly the scene a rebuild
    // would seat, and keying on it would force a second
    // rebuild after every player move. A previous set
    // from a different wire scene cannot alias: the wire
    // map identity above changes with the publish.
    wall_lod_radius: Option<u32>,
    // Source glow (2026-12-26): emitters now change built
    // geometry (depicted source voxels recolour), so the
    // active glow set is a build input — toggling lights
    // or the live-emitter switch must rebuild. Hash of
    // (kind, seat tile, colour) per frame emitter.
    source_glow: u64,
}

fn hash_prop_scene(scene: &crate::frame::PropScene) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    scene.models.len().hash(&mut h);
    for (id, m) in &scene.models {
        id.hash(&mut h);
        m.size.hash(&mut h);
        m.palette.hash(&mut h);
        m.emissive_palette.hash(&mut h);
        m.voxels.len().hash(&mut h);
        for v in &m.voxels {
            v.hash(&mut h);
        }
    }
    scene.placements.len().hash(&mut h);
    for p in &scene.placements {
        p.x.hash(&mut h);
        p.y.hash(&mut h);
        p.level.hash(&mut h);
        p.furn_id.hash(&mut h);
        p.quarter_turns.hash(&mut h);
    }
    h.finish()
}

fn hash_lighting(lit: &crate::frame::LightingScene) -> (i32, u64, Option<u64>) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lit.grid.origin.hash(&mut h);
    lit.grid.size.hash(&mut h);
    for (pos, t) in lit.grid.iter_tiles() {
        pos.hash(&mut h);
        t.lit.0.hash(&mut h);
        t.seen.hash(&mut h);
        for c in t.tint {
            c.to_bits().hash(&mut h);
        }
        t.occluding.hash(&mut h);
        t.outside.hash(&mut h);
    }
    let exposure = lit.sky_exposure.as_ref().map(|e| {
        let mut eh = std::collections::hash_map::DefaultHasher::new();
        let mut tiles: Vec<[i32; 3]> = e.sheltered.iter().copied().collect();
        tiles.sort_unstable();
        tiles.hash(&mut eh);
        eh.finish()
    });
    (lit.min_game_z, h.finish(), exposure)
}

fn hash_vehicles(v: &crate::frame::VehicleScene) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.models.len().hash(&mut h);
    for m in &v.models {
        m.id.hash(&mut h);
        m.name.hash(&mut h);
        m.face_deg.to_bits().hash(&mut h);
        m.parts.len().hash(&mut h);
        for p in &m.parts {
            p.key.vpart.hash(&mut h);
            p.key.mount.hash(&mut h);
            p.abs_pos.hash(&mut h);
            p.hp_frac.hash(&mut h);
            p.open.hash(&mut h);
            p.broken.hash(&mut h);
            p.roof.hash(&mut h);
        }
    }
    let mut names: Vec<(&u32, &String)> = v.vpart_names.iter().collect();
    names.sort_unstable();
    names.len().hash(&mut h);
    for (k, s) in names {
        k.hash(&mut h);
        s.hash(&mut h);
    }
    h.finish()
}

impl RtCacheKey {
    fn from_args(args: &CaptureArgs) -> Self {
        let scene_policy = args.scene_policy();
        Self {
            snapshot: args.snapshot.clone(),
            // FP builds at CutawayMode::All: cutaway_z is not
            // a build input there (player z rides the policy).
            cutaway_z: match scene_policy.player_tile() {
                Some(tile) => tile[2],
                None => args.cutaway_z,
            },
            textures: args.textures.clone(),
            fine_props: args.fine_props,
            wire_map: args.wire.as_ref().map(|w| std::sync::Arc::as_ptr(&w.map) as usize),
            wire_min_game_z: args.wire.as_ref().map(|w| w.min_game_z),
            wire_material_ids: args.wire.as_ref().and_then(|w| {
                w.material_ids.as_ref().map(|ids| {
                    let mut v: Vec<(u32, String)> =
                        ids.iter().map(|(k, s)| (*k, s.clone())).collect();
                    v.sort_unstable();
                    v
                })
            }),
            wire_props: args.wire.as_ref().and_then(|w| {
                match (
                    w.props.as_ref(),
                    w.trees.as_ref(),
                    w.shrubs.as_ref(),
                    w.stairs.as_ref(),
                ) {
                    (None, None, None, None) => None,
                    (p, t, s, st) => {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        p.map(hash_prop_scene).hash(&mut h);
                        t.map(hash_prop_scene).hash(&mut h);
                        s.map(hash_prop_scene).hash(&mut h);
                        st.map(hash_prop_scene).hash(&mut h);
                        Some(h.finish())
                    }
                }
            }),
            props: args.props.as_ref().map(hash_prop_scene),
            lighting: args.lighting.as_ref().map(hash_lighting),
            // Lane V: the effective vehicle scene — the wire
            // scene's own vehicles when seated, else the
            // caller's fixture scene.
            vehicles: args
                .wire
                .as_ref()
                .and_then(|w| w.vehicles.as_ref())
                .or(args.vehicles.as_ref())
                .map(hash_vehicles),
            // FP cuts no walls: the eye quadrant / toggle are
            // not build inputs, and normalizing them is what
            // makes turning (which reseats the quadrant in
            // captures) a cache hit.
            wall_eye_dir: if scene_policy.is_first_person() {
                [0, 0]
            } else {
                args.wall_eye_dir
            },
            wall_cutaway: args.wall_cutaway && scene_policy.cuts_enabled(),
            scene_policy,
            wall_panels: args.wall_panels,
            wall_lod_radius: if args.wall_panels {
                args.wall_lod.as_ref().map(|l| l.radius().to_bits())
            } else {
                None
            },
            source_glow: {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for e in crate::frame::frame_emitters(args) {
                    let Some(tile) =
                        crate::scene_prep::emitter_source_tile(&e)
                    else {
                        continue;
                    };
                    e.kind.hash(&mut h);
                    tile.hash(&mut h);
                    for c in e.color_rgb {
                        c.to_bits().hash(&mut h);
                    }
                }
                h.finish()
            },
        }
    }
}

/// A built RT scene held for reuse across live frames, with
/// the key it was built from. The windowed app owns one; a
/// frame whose key matches traces from the held scene (camera
/// moves, resizes, sky/time changes and emitter changes are
/// all per-frame uniforms), and a mismatching frame rebuilds
/// and replaces it. Without this, every live frame repaid the
/// full build — measured 2026-11-24 at ~10.5 s/frame for the
/// street_block demo (RT + textures + props + lighting) on a
/// software adapter, i.e. the title-bar 0 fps Joey hit on his
/// PC, where each build is faster but still far over a frame.
pub struct RtSceneCache {
    key: RtCacheKey,
    built: BuiltRtScene,
    builds: usize,
    /// Per-dispatch workgroup cap for the held renderer (see
    /// `treebuild::render::SOFTWARE_DISPATCH_CAP`). Defaults to
    /// the software cap; the windowed loop raises it for a
    /// hardware adapter via [`RtSceneCache::set_dispatch_cap`],
    /// and the value is preserved across scene rebuilds.
    dispatch_cap: u32,
}

impl RtSceneCache {
    /// How many scenes this cache has built (1 = every frame
    /// since the first was a reuse).
    pub fn build_count(&self) -> usize {
        self.builds
    }

    /// Set the dispatch cap on the held renderer and remember it
    /// for future rebuilds in this cache.
    pub fn set_dispatch_cap(&mut self, cap: u32) {
        self.dispatch_cap = cap;
        self.built.renderer.set_dispatch_cap(cap);
    }
}

/// [`render_rt_frame_sky_emitters`] for a caller that renders
/// many frames of a scene: the built scene is cached in
/// `cache` and rebuilt only when the scene-determining inputs
/// change. Software tracer unless `CDDA_VOXEL_HW_RT` forces
/// hardware — this is the capture/gate oracle entry; the live
/// loop uses [`render_rt_frame_cached_live`].
pub fn render_rt_frame_cached(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    cache: &mut Option<RtSceneCache>,
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_cached_inner(device, queue, args, sky, emitters, cache, false, None)
}

/// [`render_rt_frame_cached`] for the live windowed loop: the
/// hardware RT pipeline is preferred by default (Joey,
/// 2026-12-14), falling back to the software tracer on any
/// hwrt error. `CDDA_VOXEL_HW_RT=0` forces software.
pub fn render_rt_frame_cached_live(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    cache: &mut Option<RtSceneCache>,
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_cached_inner(device, queue, args, sky, emitters, cache, true, None)
}

/// [`render_rt_frame_cached_live`] with a TAA sub-pixel
/// jitter offset (pixels) seated into whichever tracer
/// runs (HW temporal jitter + MVs, or SW ray jitter).
#[allow(clippy::too_many_arguments)]
pub fn render_rt_frame_cached_live_jittered(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    cache: &mut Option<RtSceneCache>,
    jitter: [f32; 2],
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_cached_inner(
        device,
        queue,
        args,
        sky,
        emitters,
        cache,
        true,
        Some(jitter),
    )
}

/// [`render_rt_frame_cached`] with a TAA sub-pixel jitter
/// offset (pixels) — the oracle counterpart of
/// [`render_rt_frame_cached_live_jittered`]: software tracer
/// unless `CDDA_VOXEL_HW_RT` forces hardware, so a cached
/// TAA sequence is pixel-identical to the uncached sequence
/// driven through the same scratch state.
#[allow(clippy::too_many_arguments)]
pub fn render_rt_frame_cached_jittered(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    cache: &mut Option<RtSceneCache>,
    jitter: [f32; 2],
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_cached_inner(
        device,
        queue,
        args,
        sky,
        emitters,
        cache,
        false,
        Some(jitter),
    )
}

fn render_rt_frame_cached_inner(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    cache: &mut Option<RtSceneCache>,
    hw_preferred: bool,
    jitter: Option<[f32; 2]>,
) -> Result<RtFrameOut, CaptureError> {
    let key = RtCacheKey::from_args(args);
    if let Some(c) = cache.as_ref() {
        if c.key == key {
            return Ok(render_built_rt(
                &c.built,
                device,
                queue,
                args,
                sky,
                emitters,
                0.0,
                true,
                hw_preferred,
                jitter,
            ));
        }
    }
    let builds = cache.as_ref().map(|c| c.builds).unwrap_or(0) + 1;
    let dispatch_cap = cache
        .as_ref()
        .map(|c| c.dispatch_cap)
        .unwrap_or(SOFTWARE_DISPATCH_CAP);
    let built = build_rt_scene(device, queue, args, dispatch_cap, None)?;
    // fp-review fix 5: one [fp-step] line per FP rebuild
    // (a player-tile change is what invalidates the cache
    // key in FP; heading/pitch never do).
    if crate::scene_policy::fp_step_timing_enabled() {
        if let crate::scene_policy::ScenePolicy::FirstPerson { player_tile } =
            args.scene_policy()
        {
            eprintln!(
                "[fp-step] renderer=rt rebuild build_ms={:.1} leaves={} nodes={} \
                 fine_leaves={} fine_nodes={} player_tile={player_tile:?} radius={}",
                built.build_ms,
                built.leaves,
                built.nodes,
                built.fine_leaves,
                built.fine_nodes,
                crate::scene_policy::FP_BUILD_RADIUS_TILES,
            );
        }
    }
    let out = render_built_rt(
        &built,
        device,
        queue,
        args,
        sky,
        emitters,
        built.build_ms,
        false,
        hw_preferred,
        jitter,
    );
    *cache = Some(RtSceneCache {
        key,
        built,
        builds,
        dispatch_cap,
    });
    Ok(out)
}

/// Render one RT frame on an already-created device/queue,
/// returning the GPU frame (color texture + linear depth
/// buffer). [`capture_rt_with_device`] is this plus readback.
///
/// Slice 2 (D2=A): `frustum` prunes the built tree to the
/// camera frustum (`Some` = one-shot capture, `None` = the
/// full tree, which is what the live cached path builds).
pub fn render_rt_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    frustum: Option<&Frustum>,
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_inner(
        device,
        queue,
        args,
        None,
        None,
        SOFTWARE_DISPATCH_CAP,
        frustum,
        None,
    )
}

/// Phase 10 (10.4): [`render_rt_frame`] with the shared sky
/// uniforms driving the RT sky background + GI. The block must
/// already be in **grid space** (east, south, up): pass either
/// `lighting::SkyUniforms::neutral()` as-is (already grid-space;
/// do NOT convert it) or
/// `lighting::SkyUniforms::from_sky_state(...).to_grid_space()`
/// — `from_sky_state` emits SkyState space (east, north, up),
/// and the conversion belongs to the caller because this entry
/// point cannot distinguish a neutral block from a converted
/// one. The frame-level plumbing that evaluates a `SkyState`
/// once per frame and hands it here is §6/10.6 integration work
/// (the 10.3 slice owns `frame.rs` / `CaptureArgs`); this entry
/// point is the RT consumption surface it will call. `None` in
/// the inner path = the renderer's default
/// `SkyUniforms::neutral()`.
pub fn render_rt_frame_sky(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: &lighting::SkyUniforms,
    frustum: Option<&Frustum>,
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_inner(
        device,
        queue,
        args,
        Some(sky),
        None,
        SOFTWARE_DISPATCH_CAP,
        frustum,
        None,
    )
}

/// Addendum 11 (emitter prototype): [`render_rt_frame`] with the
/// frame's sky and/or declared emitters. Either block may be
/// `None` (the renderer's default for that input: neutral sky /
/// empty emitter set). Both blocks must already be in **grid
/// space** — the sky per [`render_rt_frame_sky`]'s contract, the
/// emitters via `lighting::EmitterUniforms::to_grid_space`. With
/// both `None` this is exactly [`render_rt_frame`].
pub fn render_rt_frame_sky_emitters(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    frustum: Option<&Frustum>,
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_inner(
        device,
        queue,
        args,
        sky,
        emitters,
        SOFTWARE_DISPATCH_CAP,
        frustum,
        None,
    )
}

/// [`render_rt_frame_sky_emitters`] with an explicit per-dispatch
/// workgroup cap (see `treebuild::render::dispatch_cap_for_adapter`).
/// Callers that own a hardware adapter pass its uncapped verdict
/// so the frame goes out as a single dispatch; the plain entries
/// above keep the software cap, which is safe on every adapter.
pub fn render_rt_frame_sky_emitters_capped(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    dispatch_cap: u32,
    frustum: Option<&Frustum>,
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_inner(
        device,
        queue,
        args,
        sky,
        emitters,
        dispatch_cap,
        frustum,
        None,
    )
}

fn render_rt_frame_inner(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    dispatch_cap: u32,
    frustum: Option<&Frustum>,
    jitter: Option<[f32; 2]>,
) -> Result<RtFrameOut, CaptureError> {
    let built = build_rt_scene(device, queue, args, dispatch_cap, frustum)?;
    Ok(render_built_rt(
        &built,
        device,
        queue,
        args,
        sky,
        emitters,
        built.build_ms,
        false,
        false,
        jitter,
    ))
}

/// [`render_rt_frame_sky_emitters`] with a TAA sub-pixel
/// jitter offset (pixels). One-shot TAA captures render
/// through here (software tracer unless
/// `CDDA_VOXEL_HW_RT` forces hardware, as the plain
/// entry).
#[allow(clippy::too_many_arguments)]
pub fn render_rt_frame_sky_emitters_jittered(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    frustum: Option<&Frustum>,
    jitter: [f32; 2],
) -> Result<RtFrameOut, CaptureError> {
    render_rt_frame_inner(
        device,
        queue,
        args,
        sky,
        emitters,
        SOFTWARE_DISPATCH_CAP,
        frustum,
        Some(jitter),
    )
}

/// Frustum culling for RT worlds (frustum plan, slice 2, D2=A).
///
/// Removes from `world` every cell whose containing chunk column
/// fails the slice-1 `ChunkAabb` test against `frustum`, and
/// returns the number of chunks removed. Chunk granularity, not
/// per-cell: one AABB test per chunk present in the world, so a
/// 144-chunk city costs 144 tests, not one per voxel.
///
/// `levels` is the chunk column's z-level count (the same for
/// the coarse world and the fine world of one scene — the two
/// trees are pruned by the same chunk set, so a prop whose
/// coarse tile is culled cannot leave a floating fine tree
/// behind). `fine` selects the cell-to-chunk mapping: a coarse
/// cell's chunk is `pos / 12`, a fine cell's is the chunk of
/// its containing tile (`pos / FINE / 12`).
///
/// Callers prune AFTER variant / shore / blend preparation and
/// after the lit rewrite, just before `build_tree` — variant
/// prep reads neighbours across chunk borders, so pruning
/// before it would change on-screen walls at chunk edges.
/// Callers anchor the pruned build to the unpruned world's
/// origin/depth ([`tree_anchor`]) so tree space — and thus
/// every shaded pixel — is identical to the full tree's.
///
/// Empty-world rule (plan §5): if pruning would leave the world
/// empty, `allow_empty` decides. `false` (the coarse world):
/// nothing is removed and 0 is returned — `build_tree` errors
/// on an empty flatten, and an empty world must still present a
/// sky frame, not panic, so the caller builds the full tree for
/// that frame instead. `true` (the fine world): the world is
/// emptied and the culled count returned — an empty fine world
/// simply means no fine tree, which is the correct answer when
/// every prop chunk is culled.

/// The `BuildConfig` `build_tree` would derive from `world`
/// unpruned: origin = per-axis minimum over included
/// (non-`LIT_BLANK`) cells, depth = smallest whose `4^depth`
/// span covers the extent (mirrors `treebuild::build`).
///
/// Slice 5 sign-off finding: a pruned build that re-derives
/// origin/depth from the kept cells shifts the tree-space
/// coordinates the shader traces in, and textured shading
/// then differs from the full tree by one channel level on a
/// handful of gradient pixels (7 px at the lit textured city
/// default camera, each off by exactly 1 in one channel).
/// Anchoring the pruned build to the unpruned world's
/// origin/depth keeps tree space identical, so pruned and
/// full frames are pixel-identical, not just visually equal.
fn tree_anchor(world: &VoxelWorld) -> BuildConfig {
    let mut origin = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    for (pos, cell) in world.iter() {
        if cell.lit == treebuild::world::LIT_BLANK {
            continue;
        }
        for a in 0..3 {
            origin[a] = origin[a].min(pos[a]);
            max[a] = max[a].max(pos[a]);
        }
    }
    if origin[0] == i32::MAX {
        return BuildConfig::default();
    }
    let extent = (0..3)
        .map(|a| (max[a] - origin[a] + 1).max(0) as u32)
        .max()
        .unwrap_or(0);
    let mut depth = 1usize;
    while depth < 15 && 4u32.pow(depth as u32) < extent.max(1) {
        depth += 1;
    }
    BuildConfig {
        depth: Some(depth),
        origin: Some(origin),
    }
}

pub fn prune_world_to_frustum(
    world: &mut VoxelWorld,
    frustum: &Frustum,
    levels: usize,
    scale: mesher::scale::WorldScale,
    fine: bool,
    allow_empty: bool,
) -> usize {
    use std::collections::HashSet;
    // A cell's containing chunk: coarse cells are one per
    // block (`pos / 12`), fine cells one per 1/32 block, so
    // their chunk is the containing tile's chunk
    // (`pos / FINE / 12` — div_euclid composes, so a single
    // divisor of `FINE * 12` is the same mapping).
    let dx = if fine {
        mesher::fine::FINE * mesher::chunk::CHUNK_W as i32
    } else {
        mesher::chunk::CHUNK_W as i32
    };
    let dy = if fine {
        mesher::fine::FINE * mesher::chunk::CHUNK_H as i32
    } else {
        mesher::chunk::CHUNK_H as i32
    };
    // One AABB test per chunk present in the world — 144
    // tests for a city, not one per voxel.
    let mut kept: HashSet<[i32; 2]> = HashSet::new();
    let mut culled: HashSet<[i32; 2]> = HashSet::new();
    for (pos, _) in world.iter() {
        let coord = [pos[0].div_euclid(dx), pos[1].div_euclid(dy)];
        if kept.contains(&coord) || culled.contains(&coord) {
            continue;
        }
        let (min, max) = ChunkAabb::for_chunk(coord, levels, scale);
        if frustum.intersects_aabb(min, max) {
            kept.insert(coord);
        } else {
            culled.insert(coord);
        }
    }
    if kept.is_empty() && !allow_empty {
        // Empty-world rule (plan §5): pruning would leave
        // nothing for build_tree, which errors on an empty
        // flatten — keep the whole world and report 0.
        return 0;
    }
    if culled.is_empty() {
        return 0;
    }
    // Rebuild from the kept cells rather than removing the
    // culled ones one by one: a city prune removes ~29k cells
    // and keeps ~1k, so per-cell `HashMap::remove` costs more
    // than the tree-build saving it buys (measured: build_ms
    // rose 244 -> 536 with the remove loop).
    let mut kept_world = VoxelWorld::new();
    for (pos, cell) in world.iter() {
        let coord = [pos[0].div_euclid(dx), pos[1].div_euclid(dy)];
        if kept.contains(&coord) {
            kept_world.set(*pos, *cell);
        }
    }
    *world = kept_world;
    culled.len()
}

/// The chunk level count of a coarse `VoxelWorld`, derived from
/// its own highest cell: chunk columns span `levels *
/// blocks_per_z_level` blocks from z = 0 (`Chunk::origin` has
/// z = 0), so `max_z / blocks_per_z_level + 1`. 0 for an empty
/// world. The coarse world's count is the one the fine world's
/// prune takes too (same chunk set, same AABB height).
pub fn voxel_world_levels(world: &VoxelWorld) -> usize {
    let per = mesher::scale::WorldScale::default().blocks_per_z_level as i32;
    match world.iter().map(|(pos, _)| pos[2]).max() {
        Some(max_z) => (max_z.div_euclid(per) + 1) as usize,
        None => 0,
    }
}

/// Build the RT scene for `args` (dispatch + world builds +
/// tree builds + texture attach), without tracing. The
/// one-shot entry points build, trace once and drop it;
/// [`render_rt_frame_cached`] holds it in an [`RtSceneCache`].
///
/// Slice 2 (D2=A): `frustum` prunes the built tree(s) to the
/// camera frustum (`Some` = one-shot capture, `None` = the
/// full tree, which is what the live cached path builds).
fn build_rt_scene(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    dispatch_cap: u32,
    frustum: Option<&Frustum>,
) -> Result<BuiltRtScene, CaptureError> {
    // Phase 9 (9.5): the effective prop scene — an explicit
    // `props` scene wins regardless of the flag; with only
    // `--fine-props` set, the snapshot's fixture scene is used
    // (the same rule as the raster dispatch in frame.rs). With
    // neither, the coarse-only path below runs untouched.
    // D3-A (2026-12-01): textured captures seat the fixture
    // scene unconditionally, the same rule as frame.rs.
    let fixture_props: Option<crate::frame::PropScene> =
        if args.props.is_none() && (args.fine_props || args.textures.is_some()) {
            crate::frame::PropScene::fixture(&args.snapshot)
        } else {
            None
        };
    // Wire-fed source (Phase 11 follow-up, Lane A): the props
    // path builds its worlds from fixture builders, so a wire
    // frame takes the coarse path below regardless of the
    // FIXTURE prop inputs (the fixture-name dispatch is
    // untouched when no wire scene is seated). Since Lane G
    // a wire scene can carry its OWN prop scene (derived
    // from its snapshot), which takes the wire props path.
    if let Some(wire) = &args.wire {
        // The wire props path also seats the scene's tree
        // and shrub models (WireScene::trees / shrubs), so
        // a wire world with trees or shrubs but no furniture
        // props takes it too.
        // D3-A (2026-12-01): a TEXTURED wire world always
        // takes the props route — `prop_scene_for_wire`
        // returns None for furniture-free snapshots, so a
        // fence-only world otherwise fell to the coarse
        // builder and its fences never seated (the raster
        // twin is prepare_raster_wire's dispatch).
        if wire.props.is_some()
            || wire.trees.is_some()
            || wire.shrubs.is_some()
            || wire.stairs.is_some()
            || (args.textures.is_some() && wire.material_ids.is_some())
        {
            return build_rt_scene_wire_props(device, queue, args, wire, dispatch_cap, frustum);
        }
    }
    if args.wire.is_none() {
        if let Some(props) = args.props.as_ref().or(fixture_props.as_ref()) {
            return build_rt_scene_props(device, queue, args, props, dispatch_cap, frustum);
        }
    }
    let mut timer = RtPhaseTimer::new();
    // Phase 2h.3: with a lighting scene, the world is built
    // through the Phase 7 visibility contract (BLANK voxels never
    // enter the tree, MEMORIZED voxels carry the pinned
    // presentation) — before any variant preparation, so hidden
    // tiles also cannot contribute connection masks.
    // Phase 2d: with textures, the world is variant-prepared
    // *before* the tree build so the virtual material ids land in
    // the side-table; without textures the world is untouched and
    // the render is exactly the pre-2d one.
    // First-person Phase 1: the scene policy decides levels
    // and cuts (orbit: the legacy selection; FP: All levels,
    // no roof/wall cut). It is in the RtSceneCache key.
    let policy = args.scene_policy();
    let levels = policy.visible_levels(args.cutaway_z);
    let sample = args.snapshot == "sample-scene";
    // Vehicle materials: with textures and a named vehicle
    // scene, resolve the vparts once — the world stamps with
    // the material block ids and the attach below gives those
    // ids their sprite layers. Without either, veh_mats is None
    // and the vehicles render flat, byte-identical to before.
    // The fixture texture hookups (vehicle materials, variant
    // / shore / blend preparation, texture attach below) are
    // keyed to the fake tile ids. A wire world takes the same
    // hookups keyed by its own material id map (Lane H —
    // wire terrain id -> string id) when a textures dir is
    // seated; without the map it renders its resolver's flat
    // colours, exactly as in v1.
    let wire = args.wire.as_ref();
    // Lane V: a wire world renders its OWN vehicle scene
    // (derived from its snapshot) in preference to the
    // caller's fixture scene.
    let eff_vehicles = wire
        .and_then(|w| w.vehicles.as_ref())
        .or(args.vehicles.as_ref());
    let veh_mats = match (&args.textures, eff_vehicles) {
        (Some(dir), Some(v)) => {
            let table = crate::materials::MaterialTable::load_cached(dir)
                .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
            Some(crate::scene_prep::vehicle_materials(v, &table))
        }
        _ => None,
    };
    let mut voxel_world = match (wire, &args.lighting) {
        (Some(w), Some(lit)) => apply_lit_contract_policy(
            world_from_wire_mapped_policy(&levels, w, eff_vehicles, veh_mats.as_ref(), args.wall_eye_dir, args.wall_cutaway, policy),
            lit,
            policy,
        ),
        (Some(w), None) => world_from_wire_mapped_policy(&levels, w, eff_vehicles, veh_mats.as_ref(), args.wall_eye_dir, args.wall_cutaway, policy),
        (None, Some(lit)) => apply_lit_contract_policy(
            world_for_levels_svm(&levels, args.vehicles.as_ref(), sample, veh_mats.as_ref()),
            lit,
            policy,
        ),
        (None, None) => {
            world_for_levels_svm(&levels, args.vehicles.as_ref(), sample, veh_mats.as_ref())
        }
    };
    timer.mark("world");
    // Brick-face plan (2026-12-01): the wire arms of the
    // multitile and shore preparations were never wired here
    // (only blend was) — a wire world rendered every connected
    // wall with its base side layer in RT, the city-scale half
    // of the "brick does not look like vertical bricks"
    // report. The Lane H comment above has always claimed
    // these hookups; the code now matches it.
    let assignments = match (wire, &args.textures) {
        (None, Some(dir)) => prepare_fake_variants(&mut voxel_world, dir)?,
        (Some(w), Some(dir)) => match &w.material_ids {
            Some(ids) => prepare_variants_with(&mut voxel_world, dir, ids)?,
            None => Vec::new(),
        },
        _ => Vec::new(),
    };
    // Stage F part 2: shore preparation after the multitile
    // preparation (its virtual ids allocate above theirs); with
    // no textures the world is untouched, byte-for-byte the
    // pre-F2 render.
    let shore_assignments = match (wire, &args.textures) {
        (None, Some(dir)) => prepare_fake_shore_variants(&mut voxel_world, dir)?,
        (Some(w), Some(dir)) => match &w.material_ids {
            Some(ids) => prepare_shore_variants_with(&mut voxel_world, dir, ids)?,
            None => Vec::new(),
        },
        _ => Vec::new(),
    };
    // Stage F part 2 (blend): after the shore preparation (its
    // virtual ids allocate above theirs); with no textures the
    // world is untouched, byte-for-byte the pre-blend render.
    let blend_assignments = match (wire, &args.textures) {
        (None, Some(dir)) => prepare_fake_blend_variants(&mut voxel_world, dir)?,
        (Some(w), Some(dir)) => match &w.material_ids {
            Some(ids) => prepare_blend_variants_with(&mut voxel_world, dir, ids)?,
            None => Vec::new(),
        },
        _ => Vec::new(),
    };
    // Slice 2 (D2=A): one-shot captures prune the tree to the
    // camera frustum — after variant/shore/blend prep and the
    // lit rewrite, just before the tree build, so neighbour
    // reads at chunk borders are unaffected. The live cached
    // path passes `None` and builds the full tree.
    // FP unseen fill (items 2-3): after variant/shore/blend
    // prep (its material sentinel must not enter their id
    // allocation), before prune/tree. No lighting scene =
    // no visibility data = no fill (unlit fixture posture).
    if let Some(lit) = &args.lighting {
        stamp_fp_unseen(&mut voxel_world, lit, policy);
    }
    timer.mark("prep");
    let anchor = frustum.map(|_| tree_anchor(&voxel_world));
    let culled_chunks = match frustum {
        Some(f) => {
            let levels = voxel_world_levels(&voxel_world);
            prune_world_to_frustum(
                &mut voxel_world,
                f,
                levels,
                mesher::scale::WorldScale::default(),
                false,
                false,
            )
        }
        None => 0,
    };
    timer.mark("prune");
    let built = build_tree(&voxel_world, anchor.unwrap_or_default())
        .map_err(|e| CaptureError::Device(format!("treebuild: {e}")))?;
    timer.mark("tree");
    let build_ms = timer.elapsed_ms();
    let (mut renderer, mut scene) = RtRenderer::with_scene(device, queue, &built);
    renderer.set_dispatch_cap(dispatch_cap);
    // Tiling plan P1: level-relative side v from the scene scale
    // (these capture builders all use the default scale).
    scene.level_blocks = mesher::scale::WorldScale::default().blocks_per_z_level as f32;
    timer.mark("renderer");
    let (texture_stats, texture_spec) = match (wire, &args.textures) {
        (None, Some(dir)) => {
            let (stats, spec) = attach_fake_textures(
                device,
                queue,
                &mut scene,
                dir,
                &assignments,
                &shore_assignments,
                &blend_assignments,
                veh_mats.as_ref(),
            )?;
            (Some(stats), Some(spec))
        }
        (Some(w), Some(dir)) => match &w.material_ids {
            Some(ids) => {
                let (stats, spec) = attach_textures_with(
                    device,
                    queue,
                    &mut scene,
                    dir,
                    ids,
                    &assignments,
                    &shore_assignments,
                    &blend_assignments,
                    veh_mats.as_ref(),
                )?;
                (Some(stats), Some(spec))
            }
            None => (None, None),
        },
        _ => (None, None),
    };
    timer.mark("textures");
    timer.log_build(
        "coarse",
        build_ms,
        built.leaf_count(),
        built.node_count(),
        0,
        0,
        culled_chunks,
    );
    Ok(BuiltRtScene {
        renderer,
        scene,
        world: voxel_world,
        fine_world: None,
        texture_spec,
        level_blocks: mesher::scale::WorldScale::default().blocks_per_z_level as f32,
        hw: std::sync::Mutex::new(HwState::NotTried),
        leaves: built.leaf_count(),
        nodes: built.node_count(),
        fine_leaves: 0,
        fine_nodes: 0,
        build_ms,
        culled_chunks,
        texture_stats,
        wall_lod_fine_set: Default::default(),
    })
}

/// Geometric occlusion on the RT path (Stage H, Joey's
/// 8c-A, 2026-11-23; the raster twin is the per-face factor
/// in `mesher::fine::mesh_chunk_fine`). RT `lit` is the
/// game's categorical scale, so the continuous
/// `cell_occlusion` factor becomes a step-down: a cell
/// whose exposed faces average below 0.85 loses one lit
/// level, below 0.70 two levels, never below LIT_DARK.
/// Only game-lit cells (lit <= LIT_BRIGHT) are stepped —
/// Memorized and Blank presentations are pinned by the
/// Phase 7 contract and pass through untouched. Invented
/// lighting, like the raster form: it darkens cells
/// enclosed by or tucked behind prop volumes, which the
/// per-tile game light cannot express.
pub fn fine_occlusion_rewrite(
    world: &VoxelWorld,
    coarse: &mesher::chunk::ChunkMap,
    layer: &mesher::fine::FineLayer,
) -> VoxelWorld {
    let sampler = mesher::fine::FineSampler::new(coarse, layer);
    let mut out = VoxelWorld::new();
    for (pos, cell) in world.iter() {
        let mut cell = *cell;
        if cell.lit <= treebuild::world::LIT_BRIGHT {
            let occ = mesher::fine::cell_occlusion(&sampler, pos[0], pos[1], pos[2]);
            let step = if occ < 0.70 {
                2
            } else if occ < 0.85 {
                1
            } else {
                0
            };
            cell.lit = cell.lit.saturating_sub(step);
        }
        out.set(*pos, cell);
    }
    out
}

/// The Phase 7 visibility contract as a post-pass over an
/// already-built world (the body of [`world_for_levels_lit_sv`],
/// reusable over the fine world): `Hidden` tiles' cells are
/// dropped, `Memorized` cells take the pinned presentation,
/// `Visible` cells take their tile's `LitLevel`. With `fine`,
/// the world is in fine coordinates (`mesher::fine::FINE` cells
/// per block): a fine cell takes its CONTAINING tile's light —
/// the 9.6 v1 rule (docs/phase9-fine.md §1).
/// Lit rewrite under a scene policy: FP keeps ceiling
/// slabs over seen tiles on the coarse world (item 3) and
/// omits fine cells on the player's own tile (item 5; the
/// builders also run [`remove_own_tile_fine`] so the unlit
/// path omits it too). Orbit is the rewrite verbatim.
fn lit_rewrite_policy(
    world: &VoxelWorld,
    lit: &crate::frame::LightingScene,
    fine: bool,
    exposure: &SkyExposure,
    policy: ScenePolicy,
) -> VoxelWorld {
    let mask = lighting::VisibilityMask::new(&lit.grid);
    let per = mesher::scale::WorldScale::default().blocks_per_z_level.max(1) as i32;
    let mut out = VoxelWorld::new();
    for (pos, cell) in world.iter() {
        let tile = if fine {
            [
                pos[0].div_euclid(mesher::fine::FINE),
                pos[1].div_euclid(mesher::fine::FINE),
                lit.min_game_z + pos[2] / (per * mesher::fine::FINE),
            ]
        } else {
            [pos[0], pos[1], lit.min_game_z + pos[2] / per]
        };
        // Phase 10 (10.4): sky exposure for this cell — fine
        // cells take their containing coarse column's exposure.
        let mut cell = *cell;
        cell.sky_exposed = if fine {
            exposure.exposed(
                pos[0].div_euclid(mesher::fine::FINE),
                pos[1].div_euclid(mesher::fine::FINE),
                pos[2].div_euclid(mesher::fine::FINE),
            )
        } else {
            exposure.exposed(pos[0], pos[1], pos[2])
        };
        // FP item 5: the fine model on the player's own
        // tile never enters the tree.
        if fine && policy.player_tile() == Some(tile) {
            continue;
        }
        let mut vis = mask.visibility(tile[0], tile[1], tile[2]);
        let mut tile_light = lit.grid.get(tile[0], tile[1], tile[2]);
        if !lighting::include_in_tree(vis) {
            // FP ceiling slab over a seen tile (coarse only;
            // a fine cell is never the slab).
            let kept = if fine {
                None
            } else {
                fp_ceiling_slab_presentation(tile, pos[2], per, lit, policy)
            };
            match kept {
                Some((below_light, below_vis)) => {
                    tile_light = below_light;
                    vis = below_vis;
                }
                None => continue, // BLANK: never enters the tree
            }
        }
        // Sheltered top (2026-12-24, Joey's call): a roof covers
        // every sheltered tile's column — explicit level above
        // or the implicit roof_result roof — and cutaway removes
        // it visually only, so no sheltered cell's up face is
        // open to the sky. This retires the Nov-30 top-sun
        // override for sheltered tiles (genuinely open tops are
        // outside=true and already take full sky factor); the
        // stamp_top_open column judgment still governs fake
        // scenes with no outside data. A sheltered occluding
        // (shell) cell additionally carries the sheltered-shell
        // stamp so the shade clamps its up face to the enclosed
        // LOW band instead of the shell tile's BRIGHT.
        if !tile_light.outside {
            cell.top_open = false;
            if tile_light.occluding {
                cell.sheltered_shell = true;
            }
        }
        match vis {
            lighting::Visibility::Memorized => {
                cell.color = lighting::present_color(cell.color, tile_light);
                cell.lit = treebuild::world::LIT_MEMORIZED;
                cell.flags &= !treebuild::world::FLAG_MEMORIZED;
            }
            lighting::Visibility::Visible => {
                cell.lit = tile_light.lit.0;
            }
            lighting::Visibility::Hidden => unreachable!("filtered above"),
        }
        out.set(*pos, cell);
    }
    out
}

/// Shift every fine-world cell's material id by
/// `to_base - from_base` (both are the synthetic base ids the
/// colour set was / will be addressed at: stamped ids are
/// `from_base + 1 + i`, the attached spec's entries are
/// `to_base + 1 + i`).
fn shift_fine_ids(world: &mut VoxelWorld, from_base: u32, to_base: u32) {
    if from_base == to_base {
        return;
    }
    let delta = to_base as i32 - from_base as i32;
    let cells: Vec<([i32; 3], treebuild::world::VoxelCell)> =
        world.iter().map(|(p, c)| (*p, *c)).collect();
    for (pos, mut cell) in cells {
        cell.material_id = (cell.material_id as i32 + delta) as u32;
        world.set(pos, cell);
    }
}

/// Phase 9 (9.5): the prop-carrying form of [`render_rt_frame`].
/// Mirrors the raster fine preparation
/// (`scene_prep::prepare_raster_fine_v` /
/// `prepare_raster_lit_fine_v`) into two trees: props are
/// stamped into a `FineLayer` over the cutaway-filtered map
/// (suppressing the coarse furniture blocks), the coarse tree
/// is built from the stamped map, and the fine tree from
/// `VoxelWorld::from_fine_layer` — composited by the shader's
/// two-tree trace. With a lighting scene the visibility mask
/// is applied before stamping and placements on `Hidden`
/// tiles are skipped, exactly as on the raster lit path; the
/// fine world then takes the same per-tile lit rewrite as the
/// coarse world (9.6 v1 rule).
///
/// Texture-spec order: stamping fixes synthetic ids against
/// the base spec (or base 1000 untextured); the ATTACHED spec
/// is the variant spec the coarse-only path builds, extended
/// with the prop colours at its own end, and the fine ids are
/// shifted onto it — variant virtual ids allocate above the
/// coarse world's max id and the shift lands the synthetic
/// ids above the whole attached spec, so the namespaces
/// cannot collide.
fn build_rt_scene_props(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    props: &crate::frame::PropScene,
    dispatch_cap: u32,
    frustum: Option<&Frustum>,
) -> Result<BuiltRtScene, CaptureError> {
    let mut timer = RtPhaseTimer::new();
    // First-person Phase 1: the scene policy decides levels
    // and cuts (orbit: the legacy selection; FP: All levels,
    // no roof/wall cut). It is in the RtSceneCache key.
    let policy = args.scene_policy();
    let levels = policy.visible_levels(args.cutaway_z);
    let sample = args.snapshot == "sample-scene";
    let scale = mesher::scale::WorldScale::default();
    let map = if sample {
        world::build_sample_scene(scale)
    } else {
        world::build_fake_house(scale)
    };
    let mut filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, &levels);
    // Stage-G: vehicle fine models join the prop scene;
    // their covered tiles' coarse stamps are suppressed.
    let veh_fine = match (&args.vehicles, &args.textures) {
        (Some(v), Some(dir)) => {
            crate::scene_prep::vehicle_fine_scene(v, dir).map_err(CaptureError::Device)?
        }
        _ => None,
    };
    let combined;
    let props = match &veh_fine {
        Some((vscene, _)) => {
            combined = crate::scene_prep::merge_prop_scenes(props, vscene);
            &combined
        }
        None => props,
    };
    let covered: std::collections::HashSet<[i32; 3]> = match &veh_fine {
        Some((_, c)) => c.clone(),
        None => Default::default(),
    };
    if let Some(v) = &args.vehicles {
        crate::scene_prep::stamp_vehicles_except(&mut filtered, v, &covered);
    }
    let kept: Vec<crate::snapshot_world::FurniturePlacement>;
    let placements: &[crate::snapshot_world::FurniturePlacement] = match &args.lighting {
        Some(lit) => {
            crate::scene_prep::apply_visibility_mask_ceiling(
                &mut filtered,
                lit,
                policy.player_tile().map(|t| t[2]),
            );
            kept = props
                .placements
                .iter()
                .copied()
                .filter(|p| {
                    let slab_z = scale.level_base_block(p.level) as i32;
                    !filtered.block_at(p.x, p.y, slab_z).is_air()
                })
                .collect();
            &kept
        }
        None => &props.placements,
    };
    // Terrain models (trees, fences) join the scene;
    // their placements append to the (possibly
    // visibility-filtered) furniture placements.
    let mut all_placements: Vec<crate::snapshot_world::FurniturePlacement> = placements.to_vec();
    let extended;
    let props = match &args.textures {
        Some(dir) => {
            extended =
                crate::scene_prep::extend_prop_scene_with_terrain(&mut filtered, dir, scale, props)
                    .map_err(CaptureError::Device)?;
            all_placements.extend_from_slice(&extended.placements[props.placements.len()..]);
            &extended
        }
        None => props,
    };
    let placements: &[crate::snapshot_world::FurniturePlacement] = &all_placements;
    let mut spec_opt = match &args.textures {
        Some(dir) => {
            let table = crate::materials::MaterialTable::load_cached(dir)
                .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
            let (spec, _stats) =
                crate::textures::build_texture_spec(&table, dir, &fake_material_ids())
                    .map_err(CaptureError::Device)?;
            Some(spec)
        }
        None => None,
    };
    let prep = crate::scene_prep::prep_prop_spec(props, &mut spec_opt);
    let mut layer = crate::scene_prep::stamp_props_into(&mut filtered, placements, props, &prep, scale)
        .map_err(CaptureError::Device)?;
    crate::scene_prep::apply_emitter_source_glow(
        &mut layer,
        &crate::frame::frame_emitters(args),
    );
    let mut coarse_world = VoxelWorld::from_chunk_map(&filtered);
    let mut fine_world = VoxelWorld::from_fine_layer(&layer);
    // Top-face sun stamp (2026-11-30), judged on the
    // unfiltered map exactly as the coarse-only builder's
    // `world_for_levels_svm` does — without it every cell
    // keeps the `top_open: true` conversion default and
    // interior top faces take direct sun in this path only.
    stamp_top_open(&mut coarse_world, &map);
    stamp_top_open_fine(&mut fine_world, &map);
    if let Some(lit) = &args.lighting {
        // Phase 10 (10.6): exposure from the scene's light
        // grid (the wire outside[] feed), as in
        // world_for_levels_lit_sv.
        let exposure = SkyExposure::from_grid(&lit.grid, lit.min_game_z);
        coarse_world = lit_rewrite_policy(&coarse_world, lit, false, &exposure, policy);
        fine_world = lit_rewrite_policy(&fine_world, lit, true, &exposure, policy);
        // Geometric fine-prop occlusion (8c-A): after the
        // game's per-tile light is applied, step down fine
        // cells the stamped geometry encloses.
        fine_world = fine_occlusion_rewrite(&fine_world, &filtered, &layer);
    }
    timer.mark("world");
    let assignments = match &args.textures {
        Some(dir) => prepare_fake_variants(&mut coarse_world, dir)?,
        None => Vec::new(),
    };
    let shore_assignments = match &args.textures {
        Some(dir) => prepare_fake_shore_variants(&mut coarse_world, dir)?,
        None => Vec::new(),
    };
    let blend_assignments = match &args.textures {
        Some(dir) => prepare_fake_blend_variants(&mut coarse_world, dir)?,
        None => Vec::new(),
    };
    let mut texture_stats = None;
    let attach_spec: Option<treebuild::render::TextureSpec> = match &args.textures {
        Some(dir) => {
            let table = crate::materials::MaterialTable::load_cached(dir)
                .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
            let (mut spec, stats) = crate::textures::build_texture_spec_variants(
                &table,
                dir,
                &fake_material_ids(),
                &assignments,
                &shore_assignments,
                &blend_assignments,
            )
            .map_err(CaptureError::Device)?;
            texture_stats = Some(stats);
            if !prep.colors.is_empty() {
                let final_base = spec.material_layers.len() as u32;
                crate::textures::extend_texture_spec_with_props(
                    &mut spec,
                    &prep.colors,
                    final_base,
                );
                shift_fine_ids(&mut fine_world, prep.base_id, final_base);
            }
            Some(spec)
        }
        None => {
            // `prep_prop_spec` already built the prop-only spec
            // at the stamp-time base id — no shift needed.
            if prep.colors.is_empty() {
                None
            } else {
                spec_opt
            }
        }
    };
    // Slice 2 (D2=A): prune coarse and fine worlds by the SAME
    // chunk set (same frustum, same levels, derived from the
    // coarse world), after the lit rewrites and variant prep —
    // a prop whose coarse tile is culled cannot leave a
    // floating fine tree behind. The live cached path passes
    // `None` and builds both trees whole.
    // FP unseen fill + own-tile fine omission (items 2-3,
    // 5): after variant prep, before prune/tree. The lit
    // rewrite already omitted own-tile fine cells; this
    // covers the unlit path too (idempotent).
    if let Some(lit) = &args.lighting {
        stamp_fp_unseen(&mut coarse_world, lit, policy);
    }
    remove_own_tile_fine(&mut fine_world, world::HOUSE_MIN_GAME_Z, policy);
    timer.mark("prep");
    let coarse_anchor = frustum.map(|_| tree_anchor(&coarse_world));
    let fine_anchor = frustum.map(|_| tree_anchor(&fine_world));
    let culled_chunks = match frustum {
        Some(f) => {
            let levels = voxel_world_levels(&coarse_world);
            let scale = mesher::scale::WorldScale::default();
            let culled =
                prune_world_to_frustum(&mut coarse_world, f, levels, scale, false, false);
            prune_world_to_frustum(&mut fine_world, f, levels, scale, true, true);
            culled
        }
        None => 0,
    };
    timer.mark("prune");
    let built = build_tree(&coarse_world, coarse_anchor.unwrap_or_default())
        .map_err(|e| CaptureError::Device(format!("treebuild: {e}")))?;
    let fine_built = if fine_world.is_empty() {
        None
    } else {
        Some(
            build_tree(&fine_world, fine_anchor.unwrap_or_default())
                .map_err(|e| CaptureError::Device(format!("treebuild fine: {e}")))?,
        )
    };
    timer.mark("tree");
    let build_ms = timer.elapsed_ms();
    let (mut renderer, mut scene) =
        RtRenderer::with_scene_fine(device, queue, &built, fine_built.as_ref());
    renderer.set_dispatch_cap(dispatch_cap);
    // Tiling plan P1: level-relative side v from the scene scale.
    scene.level_blocks = scale.blocks_per_z_level as f32;
    timer.mark("renderer");
    if let Some(spec) = &attach_spec {
        scene
            .attach_textures(device, queue, spec)
            .map_err(CaptureError::Device)?;
    }
    timer.mark("textures");
    timer.log_build(
        "props",
        build_ms,
        built.leaf_count(),
        built.node_count(),
        fine_built.as_ref().map(|b| b.leaf_count()).unwrap_or(0),
        fine_built.as_ref().map(|b| b.node_count()).unwrap_or(0),
        culled_chunks,
    );
    Ok(BuiltRtScene {
        renderer,
        scene,
        world: coarse_world,
        fine_world: Some(fine_world),
        texture_spec: attach_spec,
        level_blocks: scale.blocks_per_z_level as f32,
        hw: std::sync::Mutex::new(HwState::NotTried),
        leaves: built.leaf_count(),
        nodes: built.node_count(),
        fine_leaves: fine_built.as_ref().map(|b| b.leaf_count()).unwrap_or(0),
        fine_nodes: fine_built.as_ref().map(|b| b.node_count()).unwrap_or(0),
        build_ms,
        culled_chunks,
        texture_stats,
        wall_lod_fine_set: Default::default(),
    })
}

/// The wire form of [`build_rt_scene_props`] (Lane G): the
/// same two-tree build (coarse world + fine prop world, lit
/// rewrites, fine occlusion) over the wire scene's map and
/// its own snapshot-derived prop scene. The fixture-keyed
/// steps of the fixture form do not exist here; the terrain
/// models that do seat are the scene's trees and shrubs
/// (`WireScene::trees` / `WireScene::shrubs`), stamped on
/// their tiles' floor slab into the same fine layer.
/// Vehicles stamp through the wire path's mapped form,
/// exactly as [`world_from_wire`] stamps them. Textures (Lane H): with
/// a textures dir and the scene's material id map, the
/// coarse world takes the full texture spec + variant
/// preparation keyed by wire ids (the fixture form's shape
/// with the fake id map swapped for the wire one); without
/// either, the wire world renders its resolver's flat
/// colours + the prop-only spec, exactly as Lane G left it.
fn build_rt_scene_wire_props(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    wire: &crate::wire::WireScene,
    dispatch_cap: u32,
    frustum: Option<&Frustum>,
) -> Result<BuiltRtScene, CaptureError> {
    let mut timer = RtPhaseTimer::new();
    // First-person Phase 1: the scene policy decides levels
    // and cuts (orbit: the legacy selection; FP: All levels,
    // no roof/wall cut). It is in the RtSceneCache key.
    let policy = args.scene_policy();
    let levels = policy.visible_levels(args.cutaway_z);
    let scale = mesher::scale::WorldScale::default();
    // The wire filtered map carries the conditional cutaway
    // (Joey 2026-11-30), as on the other wire paths.
    let cuts = policy.cuts_enabled();
    let mut filtered = wire.filtered_wire_map_cuts(
        &levels,
        args.wall_eye_dir,
        args.wall_cutaway && cuts,
        cuts,
    );
    let empty_props = crate::frame::PropScene {
        models: Vec::new(),
        placements: Vec::new(),
        ground_placements: Vec::new(),
    };
    // D3-A fence seating (the raster wire path's twin):
    // with textures seated, fence-kind terrain composes
    // into fine models over the filtered map, so the
    // fence placements take the same slab kept-filter as
    // the furniture placements below — previously the
    // wire paths never seated fence models at all.
    let extended_props;
    let mut lod_stats = crate::scene_prep::WallLodStats::default();
    let props: &crate::frame::PropScene = match (&args.textures, &wire.material_ids) {
        (Some(dir), Some(_)) => {
            let (scene, stats) =
                crate::scene_prep::extend_prop_scene_with_wire_terrain_mode(
                    &mut filtered,
                    wire,
                    dir,
                    scale,
                    wire.props.as_ref().unwrap_or(&empty_props),
                    crate::scene_prep::PanelCutawayMode::from_env(),
                    args.wall_panels,
                    if args.wall_panels {
                        args.wall_lod.as_ref()
                    } else {
                        None
                    },
                )
                .map_err(CaptureError::Device)?;
            crate::scene_prep::print_lod_profile(&stats);
            lod_stats = stats;
            extended_props = scene;
            &extended_props
        }
        _ => wire.props.as_ref().unwrap_or(&empty_props),
    };
    // Lane V: the wire scene's own vehicles, stamped with
    // their per-vpart material ids when textures are seated
    // (the materials join the texture spec below).
    // Stage-G on the wire (variant B, 2026-12-08): fine
    // vehicle models join the prop scene and covered
    // tiles' coarse stamps are suppressed, mirroring the
    // raster wire arm — before this, RT city cars were
    // coarse blue-roof slabs.
    let eff_vehicles = wire.vehicles.as_ref().or(args.vehicles.as_ref());
    let veh_fine = match (&args.textures, eff_vehicles) {
        (Some(dir), Some(v)) => {
            crate::scene_prep::vehicle_fine_scene(v, dir).map_err(CaptureError::Device)?
        }
        _ => None,
    };
    let combined;
    let props: &crate::frame::PropScene = match &veh_fine {
        Some((vscene, _)) => {
            combined = crate::scene_prep::merge_prop_scenes(props, vscene);
            &combined
        }
        None => props,
    };
    let covered: std::collections::HashSet<[i32; 3]> = match &veh_fine {
        Some((_, c)) => c.clone(),
        None => Default::default(),
    };
    let veh_mats = match (&args.textures, eff_vehicles) {
        (Some(dir), Some(v)) => {
            let table = crate::materials::MaterialTable::load_cached(dir)
                .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
            Some(crate::scene_prep::vehicle_materials(v, &table))
        }
        _ => None,
    };
    if let Some(v) = eff_vehicles {
        crate::scene_prep::stamp_vehicles_except_mapped(
            &mut filtered,
            v,
            &covered,
            veh_mats.as_ref(),
        );
    }
    let color_scene = crate::scene_prep::wire_color_scene(
        Some(props),
        wire.trees.as_ref(),
        wire.shrubs.as_ref(),
        wire.stairs.as_ref(),
    );
    let kept: Vec<crate::snapshot_world::FurniturePlacement>;
    let placements: &[crate::snapshot_world::FurniturePlacement] = match &args.lighting {
        Some(lit) => {
            crate::scene_prep::apply_visibility_mask_ceiling(
                &mut filtered,
                lit,
                policy.player_tile().map(|t| t[2]),
            );
            kept = props
                .placements
                .iter()
                .copied()
                .filter(|p| {
                    let slab_z = scale.level_base_block(p.level) as i32;
                    !filtered.block_at(p.x, p.y, slab_z).is_air()
                })
                .collect();
            &kept
        }
        None => &props.placements,
    };
    // Lane H texture seating: both halves (dir + id map) or
    // neither, as everywhere on the wire path.
    let tex_ids = match (&args.textures, &wire.material_ids) {
        (Some(dir), Some(ids)) => Some((dir, ids)),
        _ => None,
    };
    let mut spec_opt = match tex_ids {
        Some((dir, ids)) => {
            let table = crate::materials::MaterialTable::load_cached(dir)
                .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
            let (spec, _stats) = crate::textures::build_texture_spec(&table, dir, ids)
                .map_err(CaptureError::Device)?;
            Some(spec)
        }
        None => None,
    };
    let prep = crate::scene_prep::prep_prop_spec(&color_scene, &mut spec_opt);
    let mut layer =
        crate::scene_prep::stamp_props_into_bounded(&mut filtered, placements, props, &prep, scale, policy.player_tile())
            .map_err(CaptureError::Device)?;
    // Tree, shrub and stair seating (the raster wire
    // path's twin): the models stamp into the same fine
    // layer, after the lit mask above so a model on a
    // masked-out tile drops with its column like any prop.
    if let Some(trees) = &wire.trees {
        crate::scene_prep::stamp_wire_standing_into_bounded(
            &mut filtered,
            &mut layer,
            wire,
            trees,
            &prep,
            scale,
            crate::scene_prep::WireStandingKind::Tree,
            policy.player_tile(),
        )
        .map_err(CaptureError::Device)?;
    }
    if let Some(shrubs) = &wire.shrubs {
        crate::scene_prep::stamp_wire_standing_into_bounded(
            &mut filtered,
            &mut layer,
            wire,
            shrubs,
            &prep,
            scale,
            crate::scene_prep::WireStandingKind::Shrub,
            policy.player_tile(),
        )
        .map_err(CaptureError::Device)?;
    }
    if let Some(stairs) = &wire.stairs {
        crate::scene_prep::stamp_wire_standing_into_bounded(
            &mut filtered,
            &mut layer,
            wire,
            stairs,
            &prep,
            scale,
            crate::scene_prep::WireStandingKind::Stairs,
            policy.player_tile(),
        )
        .map_err(CaptureError::Device)?;
    }
    // Source glow from the model voxels (Joey 2026-12-26):
    // toggle-gated live emitters recolour depicted source
    // voxels; no overlay volume anywhere.
    if args.live_emitters_enabled {
        crate::scene_prep::apply_emitter_source_glow(&mut layer, &args.live_emitters);
    }
    let mut coarse_world = VoxelWorld::from_chunk_map(&filtered);
    let mut fine_world = VoxelWorld::from_fine_layer(&layer);
    // Phase 5 build bound: drop coarse/fine cells beyond the
    // radius before top-open/lit rewrites and tree build.
    // Coarse coords are tile units; fine coords are
    // tile * FINE (treebuild::world::from_fine_layer).
    if let Some(player) = policy.player_tile() {
        let r = crate::scene_policy::FP_BUILD_RADIUS_TILES;
        coarse_world = coarse_world.subset_box(
            [player[0] - r, player[1] - r, i32::MIN / 2],
            [player[0] + r + 1, player[1] + r + 1, i32::MAX / 2],
        );
        let f = mesher::fine::FINE;
        fine_world = fine_world.subset_box(
            [(player[0] - r) * f, (player[1] - r) * f, i32::MIN / 2],
            [(player[0] + r + 1) * f, (player[1] + r + 1) * f, i32::MAX / 2],
        );
    }
    // Top-face sun stamp (2026-11-30), judged on the
    // unfiltered wire map exactly as the coarse-only wire
    // builder's `world_from_wire_mapped` does — without it
    // every cell keeps the `top_open: true` conversion
    // default and interior top faces take direct sun in
    // this path only.
    stamp_top_open(&mut coarse_world, &wire.map);
    stamp_top_open_fine(&mut fine_world, &wire.map);
    if let Some(lit) = &args.lighting {
        let exposure = SkyExposure::from_grid(&lit.grid, lit.min_game_z);
        coarse_world = lit_rewrite_policy(&coarse_world, lit, false, &exposure, policy);
        fine_world = lit_rewrite_policy(&fine_world, lit, true, &exposure, policy);
        fine_world = fine_occlusion_rewrite(&fine_world, &filtered, &layer);
    }
    timer.mark("world");
    let assignments = match tex_ids {
        Some((dir, ids)) => prepare_variants_with(&mut coarse_world, dir, ids)?,
        None => Vec::new(),
    };
    let shore_assignments = match tex_ids {
        Some((dir, ids)) => prepare_shore_variants_with(&mut coarse_world, dir, ids)?,
        None => Vec::new(),
    };
    let blend_assignments = match tex_ids {
        Some((dir, ids)) => prepare_blend_variants_with(&mut coarse_world, dir, ids)?,
        None => Vec::new(),
    };
    let mut texture_stats = None;
    let attach_spec: Option<treebuild::render::TextureSpec> = match tex_ids {
        Some((dir, ids)) => {
            let table = crate::materials::MaterialTable::load_cached(dir)
                .map_err(|e| CaptureError::Device(format!("materials: {e}")))?;
            // Lane V: the vehicle materials join the spec
            // (merged id map + state assignments), as in the
            // coarse wire path's attach.
            let mut merged_map = ids.clone();
            if let Some(vm) = &veh_mats {
                merged_map.extend(vm.id_map.iter().map(|(k, v)| (*k, v.clone())));
            }
            let state_assignments: &[crate::textures::StateVariantAssignment] =
                match &veh_mats {
                    Some(vm) => &vm.state_assignments,
                    None => &[],
                };
            let (mut spec, stats) = crate::textures::build_texture_spec_all(
                &table,
                dir,
                &merged_map,
                &assignments,
                &shore_assignments,
                &blend_assignments,
                state_assignments,
                false,
            )
            .map_err(CaptureError::Device)?;
            texture_stats = Some(stats);
            if !prep.colors.is_empty() {
                let final_base = spec.material_layers.len() as u32;
                crate::textures::extend_texture_spec_with_props(
                    &mut spec,
                    &prep.colors,
                    final_base,
                );
                shift_fine_ids(&mut fine_world, prep.base_id, final_base);
            }
            Some(spec)
        }
        // Untextured: `prep_prop_spec` already built the
        // prop-only spec at the stamp-time base id — no
        // shift needed.
        None => {
            if prep.colors.is_empty() {
                None
            } else {
                spec_opt
            }
        }
    };
    // Slice 2 (D2=A): prune coarse and fine worlds by the SAME
    // chunk set (same frustum, same levels, derived from the
    // coarse world), after the lit rewrites and variant prep —
    // a prop whose coarse tile is culled cannot leave a
    // floating fine tree behind. The live cached path passes
    // `None` and builds both trees whole.
    // FP unseen fill + own-tile fine omission (items 2-3,
    // 5): after variant prep, before prune/tree. The lit
    // rewrite already omitted own-tile fine cells; this
    // covers the unlit path too (idempotent).
    if let Some(lit) = &args.lighting {
        stamp_fp_unseen(&mut coarse_world, lit, policy);
    }
    remove_own_tile_fine(&mut fine_world, wire.min_game_z, policy);
    timer.mark("prep");
    let coarse_anchor = frustum.map(|_| tree_anchor(&coarse_world));
    let fine_anchor = frustum.map(|_| tree_anchor(&fine_world));
    let culled_chunks = match frustum {
        Some(f) => {
            let levels = voxel_world_levels(&coarse_world);
            let scale = mesher::scale::WorldScale::default();
            let culled =
                prune_world_to_frustum(&mut coarse_world, f, levels, scale, false, false);
            prune_world_to_frustum(&mut fine_world, f, levels, scale, true, true);
            culled
        }
        None => 0,
    };
    timer.mark("prune");
    let built = build_tree(&coarse_world, coarse_anchor.unwrap_or_default())
        .map_err(|e| CaptureError::Device(format!("treebuild: {e}")))?;
    let fine_built = if fine_world.is_empty() {
        None
    } else {
        Some(
            build_tree(&fine_world, fine_anchor.unwrap_or_default())
                .map_err(|e| CaptureError::Device(format!("treebuild fine: {e}")))?,
        )
    };
    timer.mark("tree");
    let build_ms = timer.elapsed_ms();
    let (mut renderer, mut scene) =
        RtRenderer::with_scene_fine(device, queue, &built, fine_built.as_ref());
    renderer.set_dispatch_cap(dispatch_cap);
    // Tiling plan P1: level-relative side v from the scene scale.
    scene.level_blocks = scale.blocks_per_z_level as f32;
    timer.mark("renderer");
    if let Some(spec) = &attach_spec {
        scene
            .attach_textures(device, queue, spec)
            .map_err(CaptureError::Device)?;
    }
    timer.mark("textures");
    timer.log_build(
        "wire_props",
        build_ms,
        built.leaf_count(),
        built.node_count(),
        fine_built.as_ref().map(|b| b.leaf_count()).unwrap_or(0),
        fine_built.as_ref().map(|b| b.node_count()).unwrap_or(0),
        culled_chunks,
    );
    Ok(BuiltRtScene {
        renderer,
        scene,
        world: coarse_world,
        fine_world: Some(fine_world),
        texture_spec: attach_spec,
        level_blocks: scale.blocks_per_z_level as f32,
        hw: std::sync::Mutex::new(HwState::NotTried),
        leaves: built.leaf_count(),
        nodes: built.node_count(),
        fine_leaves: fine_built.as_ref().map(|b| b.leaf_count()).unwrap_or(0),
        fine_nodes: fine_built.as_ref().map(|b| b.node_count()).unwrap_or(0),
        build_ms,
        culled_chunks,
        texture_stats,
        wall_lod_fine_set: lod_stats.fine_set,
    })
}

/// Render one RT capture on an already-created device/queue.
pub fn capture_rt_with_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
) -> Result<RtCapture, CaptureError> {
    capture_rt_with_device_sky(device, queue, args, None)
}

/// Phase 10 (10.4): [`capture_rt_with_device`] with explicit sky
/// uniforms (`None` = the renderer's neutral default). A given
/// block must already be in grid space — see
/// [`render_rt_frame_sky`] for the conversion contract.
pub fn capture_rt_with_device_sky(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
) -> Result<RtCapture, CaptureError> {
    capture_rt_with_device_sky_emitters(device, queue, args, sky, None)
}

/// Addendum 11 (emitter prototype): [`capture_rt_with_device_sky`]
/// with the frame's declared emitters as well (`None` = the
/// empty set). Blocks must already be in grid space — see
/// [`render_rt_frame_sky_emitters`].
pub fn capture_rt_with_device_sky_emitters(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
) -> Result<RtCapture, CaptureError> {
    capture_rt_with_device_sky_emitters_capped(
        device,
        queue,
        args,
        sky,
        emitters,
        SOFTWARE_DISPATCH_CAP,
    )
}

/// [`capture_rt_with_device_sky_emitters`] with an explicit
/// per-dispatch workgroup cap (see
/// [`render_rt_frame_sky_emitters_capped`]).
pub fn capture_rt_with_device_sky_emitters_capped(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    sky: Option<&lighting::SkyUniforms>,
    emitters: Option<&lighting::EmitterUniforms>,
    dispatch_cap: u32,
) -> Result<RtCapture, CaptureError> {
    let frame = render_rt_frame_sky_emitters_capped(
        device,
        queue,
        args,
        sky,
        emitters,
        dispatch_cap,
        None,
    )?;
    let (width, height) = frame.size;

    let pixels = read_texture_rgba(device, queue, &frame.color, (width, height))?;
    let depth = read_buffer_f32(device, queue, &frame.depth, (width * height) as usize)?;
    let distinct: std::collections::HashSet<[u8; 4]> = pixels
        .chunks_exact(4)
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect();
    let image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| CaptureError::Readback("pixel buffer size mismatch".into()))?;
    Ok(RtCapture {
        image,
        depth,
        max_dist: frame.max_dist,
        size: (width, height),
        leaves: frame.leaves,
        nodes: frame.nodes,
        build_ms: frame.build_ms,
        culled_chunks: frame.culled_chunks,
        fine_leaves: frame.fine_leaves,
        fine_nodes: frame.fine_nodes,
        distinct_colors: distinct.len(),
        texture_stats: frame.texture_stats,
    })
}

/// Standalone RT capture: creates its own instance/adapter/device
/// (same clean `NoAdapter` failure as the raster capture).
pub fn capture_rt_standalone(args: &CaptureArgs) -> Result<RtCapture, CaptureError> {
    let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(instance_desc);
    // Shared-device helper (Step 2): RT device when the
    // adapter offers it, plain retry otherwise.
    let gpu = crate::gpu::create_device(&instance, None, "rt-capture-device")
        .ok_or(CaptureError::NoAdapter)?;
    // This entry owns the adapter, so it applies the
    // adapter's dispatch-cap verdict: a hardware GPU gets
    // single-dispatch frames, a software adapter keeps the
    // llvmpipe-safe cap.
    let dispatch_cap = dispatch_cap_for_adapter(&gpu.adapter.get_info());
    let mut args = args.clone();
    args.hw_context = gpu.hw_context.clone();
    capture_rt_with_device_sky_emitters_capped(
        &gpu.device,
        &gpu.queue,
        &args,
        None,
        None,
        dispatch_cap,
    )
}

fn read_texture_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: (u32, u32),
) -> Result<Vec<u8>, CaptureError> {
    let (width, height) = size;
    let unpadded = width * 4;
    let padded = unpadded.div_ceil(256) * 256;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt-capture-staging"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("rt-capture-copy"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let map_result: Result<(), wgpu::BufferAsyncError> = rx.recv()
        .map_err(|_| CaptureError::Readback("map channel closed".into()))?;
    map_result.map_err(|e| CaptureError::Readback(e.to_string()))?;
    let mut pixels = Vec::with_capacity((unpadded * height) as usize);
    {
        let data = slice
        .get_mapped_range()
        .map_err(|e| CaptureError::Readback(e.to_string()))?;
        for row in 0..height as usize {
            let start = row * padded as usize;
            pixels.extend_from_slice(&data[start..start + unpadded as usize]);
        }
    }
    staging.unmap();
    Ok(pixels)
}

fn read_buffer_f32(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    count: usize,
) -> Result<Vec<f32>, CaptureError> {
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt-depth-staging"),
        size: (count * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("rt-depth-copy"),
    });
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, (count * 4) as u64);
    queue.submit([encoder.finish()]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let map_result: Result<(), wgpu::BufferAsyncError> = rx.recv()
        .map_err(|_| CaptureError::Readback("map channel closed".into()))?;
    map_result.map_err(|e| CaptureError::Readback(e.to_string()))?;
    let data = slice
        .get_mapped_range()
        .map_err(|e| CaptureError::Readback(e.to_string()))?;
    let out: Vec<f32> = bytemuck::cast_slice(&data).to_vec();
    drop(data);
    staging.unmap();
    Ok(out)
}

// ---------------------------------------------------------------------
// Windowed blit: present an RT storage texture on a surface.
// ---------------------------------------------------------------------

const BLIT_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var out: VsOut;
    let x = f32(i32(vi & 1u) * 4 - 1);
    let y = f32(i32(vi & 2u) * 2 - 1);
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

@fragment
fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, input.uv);
    // The RT texture holds display-ready (sRGB-encoded) values; the
    // surface pipeline treats fragment output as linear and encodes
    // on write, so pre-apply the approximate inverse transfer.
    return vec4<f32>(pow(c.rgb, vec3<f32>(2.2, 2.2, 2.2)), 1.0);
}
"#;

/// Fullscreen-triangle blit of the RT color texture onto a surface.
pub struct RtBlit {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl RtBlit {
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rt-blit-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rt-blit-shader"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rt-blit-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rt-blit-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rt-blit-sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
        }
    }

    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Texture,
        dst_view: &wgpu::TextureView,
    ) {
        let src_view = src.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rt-blit-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rt-blit-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rt-blit-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod rt_measure_tests {
    use super::*;

    #[test]
    fn rt_measure_env_parsing() {
        assert!(!parse_rt_measure_env(None));
        assert!(!parse_rt_measure_env(Some("")));
        assert!(!parse_rt_measure_env(Some("0")));
        assert!(parse_rt_measure_env(Some("1")));
        assert!(parse_rt_measure_env(Some("yes")));
    }

    #[test]
    fn rt_measure_build_line_format() {
        let line = format_rt_measure_build(
            "wire_props", 10.0, 20.0, 1.5, 30.0, 5.0, 7.0, 61.5, 3435, 3701, 100, 120, 40,
        );
        assert_eq!(
            line,
            "[rt-measure] build builder=wire_props world_ms=10.00 \
             prep_ms=20.00 prune_ms=1.50 tree_ms=30.00 \
             renderer_ms=5.00 textures_ms=7.00 build_ms=61.50 \
             leaves=3435 nodes=3701 fine_leaves=100 fine_nodes=120 \
             culled_chunks=40"
        );
    }

    #[test]
    fn rt_measure_frame_line_format() {
        let line = format_rt_measure_frame(
            true, 2560, 1440, 3435, 3701, 0, 0, 0, 0.0, 4.25, (2.0, 141.0), 0.0, 55.0, 30.0,
        );
        assert_eq!(
            line,
            "[rt-measure] frame cached=true size=2560x1440 \
             leaves=3435 nodes=3701 fine_leaves=0 fine_nodes=0 \
             culled_chunks=0 build_ms=0.00 trace_wall_ms=4.25 \
             target=(2.0,141.0) yaw=0.0 pitch=55.0 distance=30.0"
        );
    }

    #[test]
    fn rt_measure_phase_timer_splits_and_sums() {
        let mut timer = RtPhaseTimer::new();
        std::thread::sleep(std::time::Duration::from_millis(2));
        timer.mark("world");
        timer.mark("prep");
        timer.mark("tree");
        assert!(timer.phase_ms("world") >= 1.0);
        assert_eq!(timer.phase_ms("prune"), 0.0);
        let split = timer.phase_ms("world") + timer.phase_ms("prep") + timer.phase_ms("tree");
        // Phases partition the elapsed time (small slack for the
        // final Instant read).
        assert!(split <= timer.elapsed_ms() + 1.0);
        assert!(timer.elapsed_ms() >= split - 1.0);
    }
    #[test]
    fn hw_rt_env_override_parses_both_ways() {
        assert_eq!(parse_hw_rt_env(Some("1")), Some(true));
        assert_eq!(parse_hw_rt_env(Some("on")), Some(true));
        assert_eq!(parse_hw_rt_env(Some("0")), Some(false));
        assert_eq!(parse_hw_rt_env(Some("off")), Some(false));
        assert_eq!(parse_hw_rt_env(None), None);
        assert_eq!(parse_hw_rt_env(Some("banana")), None);
    }
}

/// Every WGSL module this module hands to wgpu, for the
/// naga validation gate (readback-removal Step 1). The HW RT
/// pipeline shader itself is validated in hwrt's gate.
pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![("rt-blit", BLIT_WGSL.to_string())]
}

#[cfg(test)]
mod hw_state_lock_tests {
    use super::*;

    /// Step 4 gate: a panic while holding the HW state lock
    /// poisons it; the next lock recovers with the state
    /// reset to `Failed` (software frames) instead of
    /// panicking every later frame.
    #[test]
    fn poisoned_hw_lock_recovers_to_failed() {
        let hw = std::sync::Arc::new(std::sync::Mutex::new(HwState::NotTried));
        let holder = hw.clone();
        let panicked = std::thread::spawn(move || {
            let _guard = holder.lock().expect("first lock");
            panic!("simulated panic holding the HW state lock");
        })
        .join();
        assert!(panicked.is_err(), "holder thread must panic");
        assert!(hw.lock().is_err(), "lock must be poisoned");
        let guard = lock_hw_state(&hw);
        assert!(
            matches!(*guard, HwState::Failed),
            "poisoned lock must reset HW state to Failed (software)"
        );
        drop(guard);
        // And it stays usable: later frames lock normally.
        let guard = lock_hw_state(&hw);
        assert!(matches!(*guard, HwState::Failed));
    }
}

#[cfg(test)]
mod fp_policy_tests {
    use super::*;

    /// Player at [2, 2, 0] in a 5x5x3 window (z -1..=1,
    /// min_game_z -1, so block bases are z -1 -> 0, z 0 -> 3,
    /// z 1 -> 6). Everything Visible/outside except:
    /// - [3, 2, *] Hidden at all three levels (above marked
    ///   outside: unseen outdoor air),
    /// - [1, 2, 1] Hidden enclosed above,
    /// - room tile [2, 1, 0] Visible sheltered, its ceiling
    ///   tile [2, 1, 1] Hidden sheltered.
    fn lit_scene() -> crate::frame::LightingScene {
        let visible = lighting::TileLight::new(proto::LitLevel::BRIGHT, 1).outside(true);
        let mut grid = lighting::LightGrid::filled([0, 0, -1], [5, 5, 3], visible);
        for z in [-1, 0, 1] {
            grid.set(3, 2, z, lighting::TileLight::BLANK.outside(true));
        }
        grid.set(1, 2, 1, lighting::TileLight::BLANK);
        grid.set(
            2,
            1,
            0,
            lighting::TileLight::new(proto::LitLevel::LIT, 1).outside(false),
        );
        grid.set(2, 1, 1, lighting::TileLight::BLANK);
        crate::frame::LightingScene::from_grid(
            grid,
            lighting::Environment::new(12.0, lighting::WeatherKind::Clear),
            -1,
        )
    }

    fn fp() -> ScenePolicy {
        ScenePolicy::FirstPerson {
            player_tile: [2, 2, 0],
        }
    }

    fn cell(color: [f32; 3], material_id: u32) -> treebuild::world::VoxelCell {
        treebuild::world::VoxelCell::new(color, material_id)
    }

    /// Base world: real contents on the Hidden eye-level tile
    /// (full column), a ceiling slab + upper wall over the
    /// room tile, and the player's floor slab.
    fn base_world(hidden_color: [f32; 3], hidden_material: u32) -> VoxelWorld {
        let mut w = VoxelWorld::new();
        for bz in 3..6 {
            w.set([3, 2, bz], cell(hidden_color, hidden_material));
        }
        w.set([2, 1, 6], cell([0.5, 0.5, 0.5], 7)); // ceiling slab
        w.set([2, 1, 7], cell([1.0, 0.0, 0.0], 42)); // upper wall
        w.set([2, 2, 3], cell([0.2, 0.4, 0.6], 9)); // player floor
        w
    }

    fn sorted_cells(w: &VoxelWorld) -> Vec<([i32; 3], treebuild::world::VoxelCell)> {
        let mut v: Vec<_> = w.iter().map(|(p, c)| (*p, *c)).collect();
        v.sort_by_key(|(p, _)| *p);
        v
    }

    #[test]
    fn fp_unseen_black_volume_floor_and_empty_air_above() {
        let lit = lit_scene();
        let mut w = apply_lit_contract_policy(base_world([1.0, 0.0, 0.0], 42), &lit, fp());
        // Real contents of the Hidden tile never survive.
        for bz in 3..6 {
            assert!(w.get([3, 2, bz]).is_none(), "hidden cell at z {bz}");
        }
        stamp_fp_unseen(&mut w, &lit, fp());
        // Storey-height plain unlit black volume at player z.
        for bz in 3..6 {
            let c = w.get([3, 2, bz]).expect("black volume cell");
            assert_eq!(c.color, [0.0, 0.0, 0.0]);
            assert_eq!(c.material_id, FP_UNSEEN_MATERIAL_ID);
            assert_eq!(c.lit, treebuild::world::LIT_BLANK);
            assert_eq!(c.alpha, 1.0);
            assert_eq!(c.flags, 0);
        }
        // Black floor slab below, one block at the level base.
        let floor = w.get([3, 2, 0]).expect("black floor");
        assert_eq!(floor.color, [0.0, 0.0, 0.0]);
        assert!(w.get([3, 2, 1]).is_none() && w.get([3, 2, 2]).is_none());
        // Outside air above stays empty; enclosed above gets
        // no fill either (ceiling slab + background own it).
        for bz in 6..9 {
            assert!(w.get([3, 2, bz]).is_none(), "air above at z {bz}");
            assert!(w.get([1, 2, bz]).is_none(), "enclosed above at z {bz}");
        }
    }

    #[test]
    fn fp_ceiling_slab_kept_with_room_light_orbit_drops_it() {
        let lit = lit_scene();
        let w = apply_lit_contract_policy(base_world([1.0, 0.0, 0.0], 42), &lit, fp());
        let slab = w.get([2, 1, 6]).expect("ceiling slab kept in FP");
        // Presented with the room below's lit level (LIT),
        // not the Hidden level above.
        assert_eq!(slab.lit, proto::LitLevel::LIT.0);
        assert_eq!(slab.material_id, 7);
        // The unseen upper wall above the slab still drops.
        assert!(w.get([2, 1, 7]).is_none());
        // Orbit: the slab drops with its Hidden level, and no
        // black fill is stamped.
        let mut orbit = apply_lit_contract(base_world([1.0, 0.0, 0.0], 42), &lit);
        assert!(orbit.get([2, 1, 6]).is_none());
        stamp_fp_unseen(&mut orbit, &lit, ScenePolicy::Orbit);
        assert!(orbit.get([3, 2, 3]).is_none());
    }

    #[test]
    fn fp_changing_unseen_contents_changes_nothing() {
        let lit = lit_scene();
        let build = |color, material| {
            let mut w = apply_lit_contract_policy(base_world(color, material), &lit, fp());
            stamp_fp_unseen(&mut w, &lit, fp());
            sorted_cells(&w)
        };
        assert_eq!(build([1.0, 0.0, 0.0], 42), build([0.0, 1.0, 0.0], 99));
    }

    #[test]
    fn fp_own_tile_fine_model_omitted_neighbour_kept() {
        let fine = mesher::fine::FINE;
        let mut w = VoxelWorld::new();
        // Player tile [2, 2, 0], min_game_z -1: fine z base
        // is level index 1 * 3 blocks * FINE.
        let own = [2 * fine + 3, 2 * fine + 4, 3 * fine + 5];
        let neighbour = [3 * fine + 3, 2 * fine + 4, 3 * fine + 5];
        let above = [2 * fine + 3, 2 * fine + 4, 6 * fine + 5];
        w.set(own, cell([1.0, 0.0, 0.0], 1));
        w.set(neighbour, cell([0.0, 1.0, 0.0], 2));
        w.set(above, cell([0.0, 0.0, 1.0], 3));
        remove_own_tile_fine(&mut w, -1, fp());
        assert!(w.get(own).is_none(), "own-tile model omitted");
        assert!(w.get(neighbour).is_some(), "neighbour model kept");
        assert!(w.get(above).is_some(), "model above kept");
        // Orbit removes nothing.
        let mut orbit = VoxelWorld::new();
        orbit.set(own, cell([1.0, 0.0, 0.0], 1));
        remove_own_tile_fine(&mut orbit, -1, ScenePolicy::Orbit);
        assert!(orbit.get(own).is_some());
    }

    #[test]
    fn fp_levels_keep_roof_no_cut() {
        // Fixture house: roof slabs at game z 1. Orbit capture
        // selection at cutaway 0 removes them; FP All keeps
        // the whole stored window.
        let scale = mesher::scale::WorldScale::default();
        let map = world::build_fake_house(scale);
        let count_level = |levels: &[i32]| {
            let filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, levels);
            let mut n = 0;
            for chunk in filtered.chunks.values() {
                for y in 0..chunk.grid.size[1] as i32 {
                    for x in 0..chunk.grid.size[0] as i32 {
                        if !chunk.grid.get(x, y, 3).is_air() {
                            n += 1;
                        }
                    }
                }
            }
            n
        };
        assert_eq!(count_level(&capture_visible_levels(0)), 0);
        assert_eq!(count_level(&fp().visible_levels(1)), 144);
        assert!(!fp().cuts_enabled());
    }

    #[test]
    fn fp_cache_key_turning_is_hit_orbit_and_tile_differ() {
        let mut args = CaptureArgs::default();
        args.fp = Some(crate::camera::FirstPersonCamera::new(
            glam::Vec3::new(2.5, 1.0, -2.5),
            0.0,
            0.0,
        ));
        args.fp_player_tile = Some([2, 2, 0]);
        args.cutaway_z = 1;
        args.wall_eye_dir = [1, -1];
        let key = RtCacheKey::from_args(&args);
        // Turning: heading/pitch change, wall-eye quadrant
        // reseat, even a cutaway reseat — same key, cache hit.
        let mut turned = args.clone();
        turned.fp = Some(crate::camera::FirstPersonCamera::new(
            glam::Vec3::new(2.5, 1.0, -2.5),
            179.0,
            35.0,
        ));
        turned.wall_eye_dir = [-1, 1];
        turned.wall_cutaway = false;
        turned.cutaway_z = 0;
        assert_eq!(RtCacheKey::from_args(&turned), key);
        // Orbit never collides with FP.
        let mut orbit = args.clone();
        orbit.fp = None;
        orbit.fp_player_tile = None;
        assert_ne!(RtCacheKey::from_args(&orbit), key);
        // Moving to another tile is a different build.
        let mut moved = args.clone();
        moved.fp_player_tile = Some([3, 2, 0]);
        assert_ne!(RtCacheKey::from_args(&moved), key);
    }

    #[test]
    fn wall_lod_cache_key_radius_matters_prev_set_does_not() {
        // Integration 2026-12-29: radius reseats the
        // fine/coarse boundary (build input); the
        // hysteresis previous set is excluded on the
        // fixed-point invariant (scene_prep
        // hysteresis_fixed_point gate), so feeding back
        // the seated set must stay a cache hit, not force
        // a second rebuild after every player move.
        let mut args = CaptureArgs::default();
        args.wall_panels = true;
        args.wall_lod = Some(crate::scene_prep::WallLod::new(
            16.0,
            Default::default(),
        ));
        let key = RtCacheKey::from_args(&args);
        let mut fed_back = args.clone();
        fed_back.wall_lod = Some(crate::scene_prep::WallLod::new(
            16.0,
            [(1, 2, 0), (3, 4, 0)].into_iter().collect(),
        ));
        assert_eq!(RtCacheKey::from_args(&fed_back), key);
        let mut other_radius = args.clone();
        other_radius.wall_lod = Some(crate::scene_prep::WallLod::new(
            8.0,
            Default::default(),
        ));
        assert_ne!(RtCacheKey::from_args(&other_radius), key);
        let mut lod_off = args.clone();
        lod_off.wall_lod = None;
        assert_ne!(RtCacheKey::from_args(&lod_off), key);
        // Wall panels off: LOD config is inert, key
        // normalizes it away.
        let mut panels_off = args.clone();
        panels_off.wall_panels = false;
        let mut panels_off_lod = panels_off.clone();
        panels_off_lod.wall_lod = None;
        assert_eq!(
            RtCacheKey::from_args(&panels_off),
            RtCacheKey::from_args(&panels_off_lod)
        );
    }

    #[test]
    fn fp_visibility_mask_keeps_ceiling_slab_orbit_clears_it() {
        // Regression (Phase 1 captures): the props builders
        // mask the filtered map BEFORE the lit rewrite, so
        // the mask itself needs the ceiling exemption or the
        // slab is gone before the rewrite can keep it.
        let lit = lit_scene();
        let build = || {
            let mut map =
                mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default());
            map.add_chunk([0, 0], 3);
            let blk = mesher::block::Block {
                id: 7,
                color: [0.5, 0.5, 0.5, 1.0],
                pass: mesher::block::Pass::Opaque,
                tex_layers: None,
            };
            map.set_global_block(2, 1, 6, blk); // ceiling slab
            map.set_global_block(2, 1, 7, blk); // unseen upper wall
            map
        };
        let mut fp_map = build();
        crate::scene_prep::apply_visibility_mask_ceiling(&mut fp_map, &lit, Some(0));
        assert!(!fp_map.block_at(2, 1, 6).is_air(), "FP mask keeps ceiling");
        assert!(fp_map.block_at(2, 1, 7).is_air(), "FP mask clears upper wall");
        let mut orbit_map = build();
        crate::scene_prep::apply_visibility_mask(&mut orbit_map, &lit);
        assert!(orbit_map.block_at(2, 1, 6).is_air(), "orbit mask verbatim");
    }
}
