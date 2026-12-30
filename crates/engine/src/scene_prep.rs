//! Shared fake-house scene preparation for the raster path
//! (Phase 2g.2): ONE implementation of "mesh the fake house,
//! optionally textured" used by both the headless capture and
//! the windowed app's remesh, so the two paths cannot drift.
//!
//! With a textures dir, the scene spec comes from the shared
//! builder (`textures::build_texture_spec` — the same one the RT
//! path uses, gate 2f.3), the cutaway-filtered map's blocks are
//! stamped with their compact texture layers, and the caller
//! installs the returned spec on its renderer
//! (`Renderer::set_textures`). Without one, the flat meshes are
//! exactly the pre-2f ones.

use std::path::Path;

use mesher::fine::{FineLayer, ModelCells, FINE};
use mesher::grid::VoxelSampler;
use mesher::mesh::PassMeshes;
use treebuild::render::TextureSpec;

use crate::frustum::{chunk_visible, Frustum};
use crate::overlay::MeshStats;
use crate::snapshot_world::FurniturePlacement;
use crate::{materials, textures, world};

/// Phase 2f: stamp each non-air block of the (already
/// cutaway-filtered) map with its material's compact texture
/// layers from `spec`, so the meshers emit textured quads for
/// it. Blocks whose material has no texture entry (present flag
/// 0, or id out of range) keep `tex_layers: None` and stay flat.
fn stamp_tex_layers(map: &mut mesher::chunk::ChunkMap, spec: &TextureSpec) {
    for chunk in map.chunks.values_mut() {
        let size = chunk.grid.size;
        for z in 0..size[2] {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let b = chunk.grid.get(x as i32, y as i32, z as i32);
                    if b.is_air() {
                        continue;
                    }
                    if let Some(ml) = spec.material_layers.get(b.id as usize) {
                        if ml[3] == 1 {
                            let mut stamped = b;
                            // Stage F: a material with a macro
                            // gets the macro-encoded layer word as
                            // its top layer — the mesher turns it
                            // into world-based UVs and the raster
                            // shader samples the macro array.
                            // Cut stub: top face takes the
                            // wall's side depiction (cut face),
                            // not the pale wall-top sprite.
                            let top = if b.is_cut_stub() {
                                ml[1]
                            } else { match spec.material_macros.get(b.id as usize) {
                                Some(mm) if mm[3] == 1 => {
                                    mesher::mesh::encode_macro_layer(mm[0], mm[2])
                                }
                                _ => ml[0],
                            } };
                            // Brick-face plan: the side slots
                            // carry the material's axis split
                            // (duplicated side for everything
                            // except multitile variants).
                            let split = spec.side_split_for(b.id as usize);
                            stamped.tex_layers = Some([top, split[0], split[1], ml[2]]);
                            chunk.grid.set(x, y, z, stamped);
                        }
                    }
                }
            }
        }
    }
    stamp_multitile_splits(map, spec);
}

/// Brick-face plan (2026-12-01): the raster half of multitile
/// variant selection. The RT path rewrites multitile voxels to
/// virtual material ids (`assign_variants`); the raster mesher
/// keys quads by block, so instead each multitile block's
/// stamped side layers are replaced by the axis split for its
/// own cardinal connection mask — computed here, from the
/// filtered map, with the same same-material rule
/// (`mesher::connect::mask_from_connects` over same-id
/// neighbours in the block's own z plane). Before this pass
/// the raster path stamped only base entries, so connected
/// walls never showed their variant depictions in raster at
/// all. Top (possibly macro-encoded) and bottom are untouched.
fn stamp_multitile_splits(map: &mut mesher::chunk::ChunkMap, spec: &TextureSpec) {
    if spec.material_multitile.iter().all(|&m| !m) {
        return;
    }
    // Collect first (the mask reads neighbours across chunk
    // borders), then apply.
    let mut stamps: Vec<([i32; 3], [u32; 2])> = Vec::new();
    for chunk in map.chunks.values() {
        let origin = chunk.origin();
        let size = chunk.grid.size;
        for z in 0..size[2] as i32 {
            for y in 0..size[1] as i32 {
                for x in 0..size[0] as i32 {
                    let b = chunk.grid.get(x, y, z);
                    if b.is_air() || b.tex_layers.is_none() {
                        continue;
                    }
                    if spec.material_multitile.get(b.id as usize) != Some(&true) {
                        continue;
                    }
                    let Some(splits) = spec.material_mask_splits.get(b.id as usize) else {
                        continue;
                    };
                    let (gx, gy, gz) = (origin[0] + x, origin[1] + y, origin[2] + z);
                    let same = |dx: i32, dy: i32| {
                        map.block_at(gx + dx, gy + dy, gz).id == b.id
                    };
                    let mask = mesher::connect::mask_from_connects(
                        same(0, -1),
                        same(1, 0),
                        same(0, 1),
                        same(-1, 0),
                    );
                    stamps.push(([gx, gy, gz], splits[mask as usize]));
                }
            }
        }
    }
    for (pos, split) in stamps {
        let b = map.block_at(pos[0], pos[1], pos[2]);
        if let Some(layers) = b.tex_layers {
            let mut stamped = b;
            stamped.tex_layers = Some([layers[0], split[0], split[1], layers[3]]);
            map.set_global_block(pos[0], pos[1], pos[2], stamped);
        }
    }
}

/// Stage F part 2: the textured scene's spec + shore + blend
/// assignments, built from the (already cutaway-filtered) map
/// both renderers derive from. Water ids are the fake ids whose
/// voxelizer material carries a shore set; with no shore set in
/// the table the assignment list is empty and the spec is
/// exactly the base spec (the pre-F2 build). Blend assignments
/// cover the map's macro-material borders (`crate::blend`); in
/// the fake scenes no two macro materials are ever adjacent (the
/// yard is one grass material), so the list is empty there and
/// the spec is again the pre-blend one.
fn textured_spec(
    dir: &Path,
    map: &mesher::chunk::ChunkMap,
    vehicles: Option<&crate::frame::VehicleScene>,
) -> Result<
    (
        TextureSpec,
        Vec<crate::shore::ShoreAssignment>,
        Vec<crate::blend::BlendAssignment>,
        VehicleMaterials,
    ),
    String,
> {
    let table = materials::MaterialTable::load_cached(dir).map_err(|e| format!("materials: {e}"))?;
    let veh_mats = vehicles.map(|v| vehicle_materials(v, &table));
    let mut id_map = crate::rt::fake_material_ids();
    if let Some(vm) = &veh_mats {
        id_map.extend(vm.id_map.iter().map(|(k, v)| (*k, v.clone())));
    }
    let water_ids: std::collections::HashSet<u32> = id_map
        .iter()
        .filter(|(_, game_id)| {
            table
                .get(game_id)
                .is_some_and(|m| !m.shore_layers.is_empty())
        })
        .map(|(num, _)| *num)
        .collect();
    let assignments = crate::shore::shore_assignments_for_map(map, &|id| water_ids.contains(&id));
    let macro_spans: std::collections::HashMap<u32, u32> = id_map
        .iter()
        .filter_map(|(num, game_id)| {
            table
                .get(game_id)
                .and_then(|m| m.macro_)
                .map(|mc| (*num, mc.span_tiles))
        })
        .collect();
    let blend_assignments =
        crate::blend::blend_assignments_for_map(map, &|id| macro_spans.get(&id).copied());
    let state_assignments: &[textures::StateVariantAssignment] = match &veh_mats {
        Some(vm) => &vm.state_assignments,
        None => &[],
    };
    let (spec, _stats) = textures::build_texture_spec_all(
        &table,
        dir,
        &id_map,
        &[],
        &assignments,
        &blend_assignments,
        state_assignments,
        true,
    )?;
    Ok((
        spec,
        assignments,
        blend_assignments,
        veh_mats.unwrap_or_default(),
    ))
}

/// Lane H: the wire form of [`textured_spec`] — the textured
/// scene's spec + shore + blend assignments for a wire world,
/// resolved by the scene's material id map (wire terrain id
/// -> string id) instead of the fake tile ids. Lane V: a
/// seated vehicle scene's vpart materials join the spec
/// exactly as in [`textured_spec`] (merged id map + state
/// assignments), and the resolved [`VehicleMaterials`] are
/// returned for the caller's mapped stamp.
fn wire_textured_spec(
    dir: &Path,
    map: &mesher::chunk::ChunkMap,
    id_map: &std::collections::HashMap<u32, String>,
    vehicles: Option<&crate::frame::VehicleScene>,
) -> Result<
    (
        TextureSpec,
        Vec<crate::shore::ShoreAssignment>,
        Vec<crate::blend::BlendAssignment>,
        VehicleMaterials,
    ),
    String,
> {
    let table = materials::MaterialTable::load_cached(dir).map_err(|e| format!("materials: {e}"))?;
    // Env-gated diagnostic (same flag as the client's snapshot
    // dump): which presented terrain ids have NO material entry
    // and therefore render as flat semantic/hash colour blocks.
    if std::env::var_os("CDDA_VOXEL_DEBUG_SNAPSHOT").is_some() {
        let mut missing: Vec<&String> = id_map
            .values()
            .filter(|game_id| table.get(game_id).is_none())
            .collect();
        missing.sort();
        missing.dedup();
        eprintln!(
            "debug-snapshot: wire materials missing from pack: {missing:?}"
        );
    }
    let veh_mats = vehicles.map(|v| vehicle_materials(v, &table));
    let mut merged_map = id_map.clone();
    if let Some(vm) = &veh_mats {
        merged_map.extend(vm.id_map.iter().map(|(k, v)| (*k, v.clone())));
    }
    let water_ids: std::collections::HashSet<u32> = merged_map
        .iter()
        .filter(|(_, game_id)| {
            table
                .get(game_id)
                .is_some_and(|m| !m.shore_layers.is_empty())
        })
        .map(|(num, _)| *num)
        .collect();
    let assignments = crate::shore::shore_assignments_for_map(map, &|id| water_ids.contains(&id));
    let macro_spans: std::collections::HashMap<u32, u32> = merged_map
        .iter()
        .filter_map(|(num, game_id)| {
            table
                .get(game_id)
                .and_then(|m| m.macro_)
                .map(|mc| (*num, mc.span_tiles))
        })
        .collect();
    let blend_assignments =
        crate::blend::blend_assignments_for_map(map, &|id| macro_spans.get(&id).copied());
    let state_assignments: &[textures::StateVariantAssignment] = match &veh_mats {
        Some(vm) => &vm.state_assignments,
        None => &[],
    };
    let (spec, _stats) = textures::build_texture_spec_all(
        &table,
        dir,
        &merged_map,
        &[],
        &assignments,
        &blend_assignments,
        state_assignments,
        true,
    )?;
    Ok((
        spec,
        assignments,
        blend_assignments,
        veh_mats.unwrap_or_default(),
    ))
}

/// Stage F part 2: stamp shore variant tops onto a filtered
/// map's water blocks. Each water block takes the compact
/// `[top, side, bottom]` of its assignment's virtual entry in
/// `spec` (top = shore texture, side/bottom = base water) —
/// the raster form of the RT path's virtual-id rewrite, driven
/// by the same assignments (`crate::shore`).
fn stamp_shore_tops(
    map: &mut mesher::chunk::ChunkMap,
    spec: &TextureSpec,
    assignments: &[crate::shore::ShoreAssignment],
) {
    if assignments.is_empty() {
        return;
    }
    let masks =
        crate::shore::shore_masks_for_map(map, &|id| assignments.iter().any(|a| a.base_id == id));
    for (pos, mask) in &masks {
        let b = map.block_at(pos[0], pos[1], pos[2]);
        if b.is_air() {
            continue;
        }
        let Some(a) = assignments
            .iter()
            .find(|a| a.base_id == b.id && a.mask == *mask)
        else {
            continue; // interior (0xFF) or unassigned: plain top
        };
        let Some(entry) = spec.material_layers.get(a.virtual_id as usize) else {
            continue;
        };
        if entry[3] != 1 {
            continue;
        }
        let mut stamped = b;
        let split = spec.side_split_for(a.virtual_id as usize);
        stamped.tex_layers = Some([entry[0], split[0], split[1], entry[2]]);
        map.set_global_block(pos[0], pos[1], pos[2], stamped);
    }
}

/// Stage F part 2 (border height-blending): stamp blend words
/// onto a filtered map's macro-border blocks. Each block whose
/// chosen border (`crate::blend::blend_neighbor_at`, the same
/// choice the assignments were allocated from) faces a different
/// same-span macro material takes the blend-encoded layer word
/// as its top: own + neighbor compact macro color layers,
/// direction, span — everything the raster shader needs for the
/// Stage D height decision. Side/bottom layers are untouched
/// (the blend is a top-face phenomenon). Blocks whose compact
/// macro indices exceed the blend word's 11-bit fields keep the
/// plain macro word (documented fallback in
/// `mesher::mesh::MACRO_BLEND_BIT`).
fn stamp_blend_tops(
    map: &mut mesher::chunk::ChunkMap,
    spec: &TextureSpec,
    assignments: &[crate::blend::BlendAssignment],
) {
    if assignments.is_empty() {
        return;
    }
    let macro_span = |id: u32| -> Option<u32> {
        spec.material_macros
            .get(id as usize)
            .filter(|mm| mm[3] == 1)
            .map(|mm| mm[2])
    };
    // Collect first (the neighbor choice reads the whole map),
    // then apply — the two phases must not alias.
    let get = |x: i32, y: i32, z: i32| map.block_at(x, y, z).id;
    let mut stamps: Vec<([i32; 3], u32)> = Vec::new();
    for chunk in map.chunks.values() {
        let origin = chunk.origin();
        let size = chunk.grid.size;
        for z in 0..size[2] as i32 {
            for y in 0..size[1] as i32 {
                for x in 0..size[0] as i32 {
                    let b = chunk.grid.get(x, y, z);
                    if b.tex_layers.is_none() {
                        continue;
                    }
                    let Some(&mm) = spec.material_macros.get(b.id as usize) else {
                        continue;
                    };
                    if mm[3] != 1 {
                        continue;
                    }
                    let pos = [origin[0] + x, origin[1] + y, origin[2] + z];
                    let Some((nbr, dir)) = crate::blend::blend_neighbor_at(&get, pos, &macro_span)
                    else {
                        continue;
                    };
                    let nbr_mm = spec.material_macros[nbr as usize];
                    if mm[0] > mesher::mesh::MACRO_BLEND_INDEX_MASK
                        || nbr_mm[0] > mesher::mesh::MACRO_BLEND_INDEX_MASK
                    {
                        continue; // documented fallback: plain macro word
                    }
                    stamps.push((
                        pos,
                        mesher::mesh::encode_macro_blend_layer(mm[0], nbr_mm[0], dir as u32, mm[2]),
                    ));
                }
            }
        }
    }
    for (pos, word) in stamps {
        let b = map.block_at(pos[0], pos[1], pos[2]);
        let Some(layers) = b.tex_layers else {
            continue;
        };
        let mut stamped = b;
        stamped.tex_layers = Some([word, layers[1], layers[2], layers[3]]);
        map.set_global_block(pos[0], pos[1], pos[2], stamped);
    }
}

/// Mesh an already-filtered map (the combine loop of
/// `world::mesh_world`, minus its filtering step — the textured
/// path filters and stamps before meshing).
///
/// Slice 3 (plan D1=A, mesh-time culling): with `Some(frustum)`
/// a chunk whose column AABB misses the frustum is never meshed
/// (counted in `MeshStats::culled_chunks`); the chunk stays in
/// the map as a neighbour for face culling. `None` = no culling,
/// old behaviour exactly. Chunk order is sorted (the coarse
/// funnel iterated a HashMap unsorted before this slice — slice
/// 0's audit — so culled and unculled runs iterate identically).
fn mesh_filtered(
    map: &mesher::chunk::ChunkMap,
    frustum: Option<&Frustum>,
) -> (PassMeshes, MeshStats) {
    let mut combined = PassMeshes::default();
    let mut n_chunks = 0;
    let mut n_culled = 0;
    let mut coords: Vec<[i32; 2]> = map.chunks.keys().copied().collect();
    coords.sort_unstable();
    for coord in coords {
        if !chunk_visible(map, coord, frustum) {
            n_culled += 1;
            continue;
        }
        if let Some(pm) = map.mesh_chunk(coord, true) {
            for (dst, src) in combined.meshes.iter_mut().zip(pm.meshes.iter()) {
                dst.append(src);
            }
            n_chunks += 1;
        }
    }
    let stats = MeshStats::from_pass_meshes(n_chunks, n_culled, &combined);
    (combined, stats)
}

/// Identity bake for the UNLIT arms (2026-12-23): a textured
/// vertex's colour RGB is the bake multiplier the raster
/// shader multiplies its whole textured term by (diffuse +
/// emitter; `lighting::bake_pass_meshes` writes the real one
/// on the lit arms). With no lighting scene seated there is
/// no bake, so the multiplier is identity — without this the
/// mesher's block albedo sitting in the colour would multiply
/// the texel a second time and every unlit textured capture
/// (the goldens included) would darken by its own albedo.
/// Alpha is preserved (sky factor / water marker / material
/// alpha ride it). Flat vertices are untouched.
fn identity_bake_textured(meshes: &mut PassMeshes) {
    for mesh in meshes.meshes.iter_mut() {
        if mesh.layers.len() != mesh.colors.len() {
            continue;
        }
        for (color, layer) in mesh.colors.iter_mut().zip(mesh.layers.iter()) {
            if *layer != mesher::mesh::FLAT_LAYER {
                color[0] = 1.0;
                color[1] = 1.0;
                color[2] = 1.0;
            }
        }
    }
}

/// Phase 9 slice 2 (9.4 dispatch contract): mesh an
/// already-filtered (and already prop-stamped) map chunk by
/// chunk — chunks flagged `has_fine` take
/// `mesher::fine::mesh_chunk_fine`, every other chunk takes
/// the existing greedy `mesh_chunk`. Chunk order is sorted
/// for determinism. With no chunk flagged (nothing stamped),
/// this produces exactly the meshes [`mesh_filtered`] would.
fn mesh_filtered_fine(
    map: &mesher::chunk::ChunkMap,
    layer: &FineLayer,
    frustum: Option<&Frustum>,
    // Live-loop chunk mesh cache (perf programme cache
    // slice): unchanged chunks skip meshing. `None`
    // (fixtures, one-shot captures) meshes exactly as
    // before. The cached mesh is pre-bake; callers
    // bake the combined mesh per frame as before.
    mut cache: Option<&mut mesher::chunk_cache::ChunkMeshCache>,
) -> (PassMeshes, MeshStats) {
    if cache
        .as_deref()
        .is_some_and(|_| !mesher::chunk_cache::ChunkMeshCache::enabled())
    {
        cache = None;
    }
    if let Some(c) = cache.as_deref_mut() {
        c.retain_map(map);
    }
    let mut combined = PassMeshes::default();
    let mut n_chunks = 0;
    let mut n_culled = 0;
    let mut coords: Vec<[i32; 2]> = map.chunks.keys().copied().collect();
    coords.sort_unstable();
    for coord in coords {
        if !chunk_visible(map, coord, frustum) {
            n_culled += 1;
            continue;
        }
        let pm = match cache.as_deref_mut() {
            Some(c) => c.mesh_chunk(map, layer, coord, map.scale, true),
            None => {
                let chunk = &map.chunks[&coord];
                if chunk.has_fine {
                    // Slope normals ON for the fine path
                    // (docs/fine-slope-normals.md S2):
                    // stamped heightfields shade as
                    // continuous planes instead of
                    // banded staircases.
                    mesher::fine::mesh_chunk_fine(
                        map, layer, coord, map.scale, true,
                    )
                } else {
                    map.mesh_chunk(coord, true)
                }
            }
        };
        if let Some(pm) = pm {
            for (dst, src) in combined.meshes.iter_mut().zip(pm.meshes.iter()) {
                dst.append(src);
            }
            n_chunks += 1;
        }
    }
    if scene_profile_enabled() {
        if let Some(c) = cache.as_deref() {
            eprintln!(
                "[scene-profile] chunk-cache hits={} misses={} entries={}",
                c.hits(),
                c.misses(),
                c.entries()
            );
        }
    }
    let stats = MeshStats::from_pass_meshes(n_chunks, n_culled, &combined);
    (combined, stats)
}

/// Phase 9 slice 2: the synthetic-material preparation for a
/// prop scene against the scene's (optional) texture spec.
/// Holds the scene-wide colour set plus the synthetic base id
/// and first appended layer the stamped blocks are resolved
/// against (`snapshot_world::prop_block_for`).
pub(crate) struct PropPrep {
    pub(crate) colors: textures::PropColorSet,
    pub(crate) base_id: u32,
    pub(crate) first_layer: u32,
}

/// Build the [`PropPrep`] for `props`, mutating `spec_opt` as
/// the task's spec order requires:
/// - a textures-dir spec exists: the synthetic base id is
///   `spec.material_layers.len()` and the spec is extended via
///   `textures::extend_texture_spec_with_props` NOW — before
///   any `stamp_tex_layers` run — with
///   `first_layer = spec.layers.len()` captured before the
///   extension, so the layers `prop_block_for` computes for
///   stamped cells match the appended layers;
/// - no textures dir: the base id is 1000 and a prop-only spec
///   (`textures::prop_only_spec`, whose first layer is 0) is
///   built and returned through `spec_opt` for `set_textures`.
///
/// An empty colour set (an empty prop scene) extends/creates
/// nothing: `spec_opt` is left exactly as it was.
pub(crate) fn prep_prop_spec(
    props: &crate::frame::PropScene,
    spec_opt: &mut Option<TextureSpec>,
) -> PropPrep {
    let colors = textures::PropColorSet::from_models(props.models.iter().map(|(_, m)| m));
    match spec_opt {
        Some(spec) => {
            let base_id = spec.material_layers.len() as u32;
            let first_layer = spec.layers.len() as u32;
            if !colors.is_empty() {
                textures::extend_texture_spec_with_props(spec, &colors, base_id);
            }
            PropPrep {
                colors,
                base_id,
                first_layer,
            }
        }
        None => {
            let base_id = 1000;
            if !colors.is_empty() {
                *spec_opt = Some(textures::prop_only_spec(&colors, base_id));
            }
            PropPrep {
                colors,
                base_id,
                first_layer: 0,
            }
        }
    }
}

/// Stamp `placements` of `props` into a fresh [`FineLayer`]
/// over `map` (which the caller has already filtered — and,
/// on the lit path, already visibility-masked), resolving
/// colours through `prep`. Refreshes every chunk's `has_fine`
/// flag from the layer afterwards (the 9.4 dispatch reads the
/// flags, so they must reflect the final layer, not only the
/// chunks `stamp_furniture` touched).
pub(crate) fn stamp_props_into(
    map: &mut mesher::chunk::ChunkMap,
    placements: &[FurniturePlacement],
    props: &crate::frame::PropScene,
    prep: &PropPrep,
    scale: mesher::scale::WorldScale,
) -> Result<FineLayer, String> {
    stamp_props_into_bounded(map, placements, props, prep, scale, None)
}

/// Phase 5: `bound` = FP player tile; placements and ground
/// placements beyond `FP_BUILD_RADIUS_TILES` are not stamped.
pub(crate) fn stamp_props_into_bounded(
    map: &mut mesher::chunk::ChunkMap,
    placements: &[FurniturePlacement],
    props: &crate::frame::PropScene,
    prep: &PropPrep,
    scale: mesher::scale::WorldScale,
    bound: Option<[i32; 3]>,
) -> Result<FineLayer, String> {
    let bounded_placements: Vec<FurniturePlacement>;
    let placements: &[FurniturePlacement] = match bound {
        Some(player) => {
            bounded_placements = placements
                .iter()
                .copied()
                .filter(|p| crate::scene_policy::within_fp_build_radius(player, p.x, p.y))
                .collect();
            &bounded_placements
        }
        None => placements,
    };
    let bounded_ground: Vec<FurniturePlacement>;
    let ground_placements: &[FurniturePlacement] = match bound {
        Some(player) => {
            bounded_ground = props
                .ground_placements
                .iter()
                .copied()
                .filter(|p| crate::scene_policy::within_fp_build_radius(player, p.x, p.y))
                .collect();
            &bounded_ground
        }
        None => &props.ground_placements,
    };
    let mut layer = FineLayer::new(scale.blocks_per_z_level as i32 * FINE);
    if (placements.is_empty() && ground_placements.is_empty()) || props.models.is_empty() {
        map.refresh_fine_flags(&layer);
        return Ok(layer);
    }
    let block_fn =
        crate::snapshot_world::prop_block_for(&prep.colors, prep.base_id, prep.first_layer);
    let adapters: Vec<(u32, crate::snapshot_world::PropModelCells<'_>)> = props
        .models
        .iter()
        .map(|(id, model)| {
            (
                *id,
                crate::snapshot_world::PropModelCells::new(model, &block_fn),
            )
        })
        .collect();
    let resolve = |id: u32| -> Option<&dyn ModelCells> {
        adapters
            .iter()
            .find(|(fid, _)| *fid == id)
            .map(|(_, a)| a as &dyn ModelCells)
    };
    // Code-3 ground models first (flush with the slab
    // top), then furniture seats at slab top on them.
    crate::snapshot_world::stamp_wire_ground(
        map,
        &mut layer,
        ground_placements,
        scale,
        &resolve,
    )
    .map_err(|e| e.to_string())?;
    crate::snapshot_world::stamp_furniture(map, &mut layer, placements, scale, &resolve)
        .map_err(|e| e.to_string())?;
    map.refresh_fine_flags(&layer);
    Ok(layer)
}

/// Tile whose stamped model carries an emitter's depicted
/// source voxels, or `None` for emitter kinds with no model
/// source to recolour (held item / fire field). This is the
/// single seating rule shared by source-glow recolouring and
/// the RT scene-cache key.
pub fn emitter_source_tile(e: &lighting::Emitter) -> Option<(i32, i32)> {
    if e.kind != 0 && e.kind != 1 {
        return None;
    }
    let (mut sx, mut sy) = (e.position[0], e.position[1]);
    if e.kind == 1 {
        let hl = (e.direction[0] * e.direction[0]
            + e.direction[1] * e.direction[1])
            .sqrt();
        if hl > 1e-6 {
            sx -= 0.9 * e.direction[0] / hl;
            sy -= 0.9 * e.direction[1] / hl;
        }
    }
    Some((sx.floor() as i32, (-sy).floor() as i32))
}

/// Light-source glow from the model itself (Joey
/// 2026-12-26, replacing the overlay glow volume he
/// rejected as a "random square"): for each declared
/// emitter that has depicted source voxels — kind 0
/// (def/scene point source: lamp, lava, LIXA floor) and
/// kind 1 (vehicle light) — recolour the dormant
/// source-marker blocks (`SOURCE_POTENTIAL_ALPHA`,
/// voxelizer emissive code 3) stamped at the emitter's
/// tile to the emitter colour at the strong emissive
/// marker. Held items (kind 2) and fire fields (kind 3)
/// have no model voxels to glow (the field volume is
/// fire's depiction) and never recolour anything — a
/// flashlight in hand must not switch a lamp on.
///
/// Seating: emitters arrive in lighting game space (x
/// east, y NORTH, z up, tiles); the tile is
/// `(floor(x), floor(-y))`. Vehicle-light origins sit
/// 0.9 tiles forward of the part centre (the RT
/// self-shadow offset), so kind 1 backs off 0.9 along
/// its horizontal direction onto the part tile whose
/// composed model carries the lens. Every volume at the
/// tile is recoloured (ground + furniture + vehicle
/// models can stack there; only marker blocks move).
/// Returns the number of blocks recoloured. Empty
/// emitter set recolours nothing — the stamped layer is
/// byte-identical to the pre-emitter one.
pub fn apply_emitter_source_glow(
    layer: &mut FineLayer,
    emitters: &[lighting::Emitter],
) -> usize {
    let mut recoloured = 0usize;
    for e in emitters {
        let Some(tile) = emitter_source_tile(e) else {
            continue;
        };
        for mut vol in layer.volumes_for_tile(tile).to_vec() {
            let mut touched = false;
            for ly in 0..FINE {
                for lx in 0..FINE {
                    for off in 0..vol.depth_z {
                        let Some(mut b) = vol.get(lx, ly, vol.z0 + off) else {
                            continue;
                        };
                        if b.emissive_code() != 3 {
                            continue;
                        }
                        b.color = [
                            e.color_rgb[0],
                            e.color_rgb[1],
                            e.color_rgb[2],
                            mesher::block::SOURCE_ACTIVE_ALPHA,
                        ];
                        // Flat albedo = emitter colour in
                        // raster; the active-source marker
                        // makes RT shade cell colour too
                        // instead of the palette texel.
                        b.tex_layers = None;
                        vol.set(lx, ly, off, Some(b));
                        recoloured += 1;
                        touched = true;
                    }
                }
            }
            if touched {
                layer.insert(vol);
            }
        }
    }
    recoloured
}

/// Terrain models: extend a prop scene with placements
/// for the map's modelled TERRAIN tiles -- trees (the
/// foliage tile's material model, stamped as-is) and
/// chain-link fences (the material's half-segment model,
/// one rotated copy per connected direction, unioned
/// into one composed model per neighbour mask). Modelled
/// tiles are suppressed in `map` (replaced by the ground
/// slab the model stands on) so the block and the model
/// never double up. A fence tile with no fence neighbour keeps its
/// block. Returns the extended scene (a clone; `props`
/// is untouched). Model ids are allocated above the
/// highest id already in `props`.
pub(crate) fn extend_prop_scene_with_terrain(
    map: &mut mesher::chunk::ChunkMap,
    textures_dir: &Path,
    scale: mesher::scale::WorldScale,
    props: &crate::frame::PropScene,
) -> Result<crate::frame::PropScene, String> {
    use std::collections::BTreeSet;
    let table =
        materials::MaterialTable::load_cached(textures_dir).map_err(|e| format!("materials: {e}"))?;
    let fake = crate::rt::fake_material_ids();
    let per = scale.blocks_per_z_level as i32;
    let mut fence: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    let mut trees: Vec<(i32, i32, i32)> = Vec::new();
    for (coord, chunk) in &map.chunks {
        for level in 0..chunk.levels as i32 {
            let bz = level * per;
            for ly in 0..mesher::chunk::CHUNK_H as i32 {
                for lx in 0..mesher::chunk::CHUNK_W as i32 {
                    let id = chunk.grid.get(lx, ly, bz).id;
                    let x = coord[0] * mesher::chunk::CHUNK_W as i32 + lx;
                    let y = coord[1] * mesher::chunk::CHUNK_H as i32 + ly;
                    if id == mesher::block::TILE_FENCE {
                        fence.insert((x, y, level));
                    } else if id == mesher::block::TILE_FOLIAGE {
                        trees.push((x, y, level));
                    }
                }
            }
        }
    }
    if fence.is_empty() && trees.is_empty() {
        return Ok(props.clone());
    }
    let mut out = props.clone();
    let mut next_id = props
        .models
        .iter()
        .map(|(id, _)| *id)
        .max()
        .map_or(0, |m| m + 1);
    let mut suppress: Vec<(i32, i32, i32)> = Vec::new();
    if !trees.is_empty() {
        if let Some(model) = fake
            .get(&mesher::block::TILE_FOLIAGE)
            .and_then(|gid| table.get(gid))
            .and_then(|m| m.model.clone())
        {
            let id = next_id;
            next_id += 1;
            out.models.push((id, model));
            for &(x, y, level) in &trees {
                out.placements.push(FurniturePlacement {
                    x,
                    y,
                    level: level as u32,
                    furn_id: id,
                    quarter_turns: 0,
                });
                suppress.push((x, y, level));
            }
        }
    }
    if !fence.is_empty() {
        if let Some(half) = fake
            .get(&mesher::block::TILE_FENCE)
            .and_then(|gid| table.get(gid))
            .and_then(|m| m.model.clone())
        {
            compose_fence_models(
                &half,
                &fence,
                &fence,
                ComposeMode::Legacy,
                &std::collections::BTreeSet::new(),
                &mut next_id,
                &mut out.models,
                &mut out.placements,
                &mut suppress,
            );
        }
    }
    // Suppression replaces the tile with the ground slab:
    // the model stands ON the ground (its fine origin is
    // the slab top), so airing the whole tile would leave
    // a pit under every tree.
    let ground = mesher::block::block_for_tile(mesher::block::TILE_GROUND);
    for (x, y, level) in suppress {
        for b in 0..per {
            let block = if b == 0 {
                ground
            } else {
                mesher::block::Block::AIR
            };
            map.set_global_block(x, y, level * per + b, block);
        }
    }
    Ok(out)
}

/// Compose the fine models for one fence material's tiles
/// from its half model: each tile's connection mask over
/// the tile set decides which rotated halves union into
/// its model, so a composed panel meets its neighbours on
/// every connected side. Direction bits: W=1 (turns 0),
/// N=2 (1), E=4 (2), S=8 (3) — one
/// [`PropModelData::rotated`] turn maps the unrotated
/// (west-running) half onto each direction. Isolated
/// tiles (mask 0) are skipped: no placement, no
/// suppression — a lone fence tile keeps its coarse
/// block. Composed models are shared per mask within the
/// call. Appends to `out_models` / `out_placements` /
/// `suppress`, allocating model ids from `next_id`.
/// How a fence-kind group's tiles compose (B3,
/// 2026-12-26). Legacy fences keep the original rule
/// (isolated tile keeps its coarse block). B3 barriers
/// (bars/guardrail/junk) seat isolated as a full E-W
/// panel -- a lone guardrail segment or bars tile is a
/// real object, not a fence fragment. B3 gate leaves
/// additionally complete their axis: a closed gate at a
/// run end is still a whole leaf, never a half leaf with
/// a walk-through gap beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComposeMode {
    Legacy,
    Barrier,
    GateLeaf,
}

fn compose_fence_models(
    half: &materials::PropModelData,
    tiles: &std::collections::BTreeSet<(i32, i32, i32)>,
    connections: &std::collections::BTreeSet<(i32, i32, i32)>,
    mode: ComposeMode,
    stub_tiles: &std::collections::BTreeSet<(i32, i32, i32)>,
    next_id: &mut u32,
    out_models: &mut Vec<(u32, materials::PropModelData)>,
    out_placements: &mut Vec<FurniturePlacement>,
    suppress: &mut Vec<(i32, i32, i32)>,
) {
    // W1 wall-line (2026-12-28): a tile the wall cutaway
    // stubbed composes the same mask model truncated to
    // the 1-block stub height with a capped cut top
    // (stub-as-fine, D4) -- shared per (mask, stub).
    let mut by_mask: std::collections::HashMap<(u8, bool), u32> = Default::default();
    for &(x, y, level) in tiles {
        // The mask reads the CONNECTION set, not the
        // material's own tiles: a gate in a fence row
        // connects to the row even though its material
        // differs (2026-12-24 — same-material masks left
        // the gate mask-0 isolated in its own group, so
        // it kept its coarse column in the middle of a
        // modelled fence row).
        let mut mask = 0u8;
        if connections.contains(&(x - 1, y, level)) {
            mask |= 1;
        }
        if connections.contains(&(x, y - 1, level)) {
            mask |= 2;
        }
        if connections.contains(&(x + 1, y, level)) {
            mask |= 4;
        }
        if connections.contains(&(x, y + 1, level)) {
            mask |= 8;
        }
        if mask == 0 {
            if mode == ComposeMode::Legacy {
                continue;
            }
            // Isolated B3 tile: full E-W panel.
            mask = 1 | 4;
        } else if mode == ComposeMode::GateLeaf && mask.count_ones() == 1 {
            // Closed gate at a run end: complete the leaf.
            mask |= match mask {
                1 => 4,
                4 => 1,
                2 => 8,
                _ => 2,
            };
        }
        let stub = stub_tiles.contains(&(x, y, level));
        let id = match by_mask.get(&(mask, stub)) {
            Some(id) => *id,
            None => {
                let mut composed = materials::PropModelData {
                    size: half.size,
                    palette: half.palette.clone(),
                    emissive_palette: Vec::new(),
                    voxels: vec![materials::PropModelData::EMPTY; half.voxels.len()],
                };
                for (bit, turns) in [(1u8, 0u8), (2, 1), (4, 2), (8, 3)] {
                    if mask & bit != 0 {
                        composed.union_from(&half.rotated(turns));
                    }
                }
                if stub {
                    composed = wall_line_stub_model(&composed);
                }
                let id = *next_id;
                *next_id += 1;
                out_models.push((id, composed));
                by_mask.insert((mask, stub), id);
                id
            }
        };
        out_placements.push(FurniturePlacement {
            x,
            y,
            level: level as u32,
            furn_id: id,
            quarter_turns: 0,
        });
        suppress.push((x, y, level));
    }
}

/// Resolved material ids whose Standing terrain model
/// seats on the wire path (2026-12-24, Joey: "add a fine
/// model for them" — the elevator-controls / paper-wall /
/// water-cube coarse blocks in the fence-row capture).
/// Keyed by RESOLVED material id, so the sibling aliases
/// (`t_elevator_control_no_roof`, `t_paper_brood`,
/// `t_saltwater_cube`) seat through their donors exactly
/// as their textures resolve. An explicit allowlist, not
/// general standing-terrain seating: walls/doors/windows
/// keep their coarse fill until that programme is
/// designed (see prepare_raster_wire's terrain note).
const STANDING_TERRAIN_MODEL_IDS: [&str; 4] = [
    "t_elevator_control",
    "t_elevator_control_off",
    "t_paper",
    "t_water_cube",
];

/// B1+B2 prototype batch (2026-12-24, Joey D1 allowlist
/// batches / D2 wall-adjacency orientation): card readers
/// (18) + gate/elevator controls and intercom (12). Every
/// id seats only with its shaped voxelizer builder in the
/// same merge (seat-now-shape-never guard). Robofac ids
/// seat the generic models their sprites literally are
/// (t_card_robofac = science reader art;
/// t_elevator_control_robofac_up/down = generic keypad
/// art, byte-identical — D5 sprite sheet flagged, no
/// invented distinction). t_card_artisans seats as the
/// plain reader its sprite depicts (emblem missing in
/// source art, flagged for Joey).
const PANEL_TERRAIN_MODEL_IDS: [&str; 30] = [
    // B1 card readers.
    "t_card_science",
    "t_card_reader_broken",
    "t_card_military",
    "t_card_science_maintenance_yellow",
    "t_card_science_security_magenta",
    "t_card_science_maintenance_green",
    "t_card_science_security_black",
    "t_card_science_maintenance_blue",
    "t_card_industrial",
    "t_card_science_mutagen_green",
    "t_card_science_security_yellow",
    "t_card_science_mutagen_cyan",
    "t_card_science_transport_1",
    "t_card_artisans",
    "t_card_fp",
    "t_card_robofac",
    "t_card_science_medical_red",
    "t_card_science_mutagen_pink",
    // B2 controls / panels.
    "t_gates_control_brick",
    "t_gates_mech_control",
    "t_gates_mech_control_lab",
    "t_palisade_pulley",
    "t_gates_control_concrete_lab",
    "t_gates_control_concrete",
    "t_gates_control_metal",
    "t_elevator_control_robofac_down",
    "t_elevator_control_robofac_up",
    "t_gates_control_brick_lab",
    "t_gates_control_metal_lab",
    "t_intercom",
];

/// B5 posts/columns batch (2026-12-25, Joey D1
/// allowlist): radial posts/columns seat shaped models
/// with identity on every side; directional members
/// (buffer stop, signal, crossbucks, pedestals) carry
/// front+back identity, fixed south facing (no track
/// inference this batch, flagged). Not panel ids: wall
/// cutaway Full/Stub/Drop does not apply to them.
const POST_TERRAIN_MODEL_IDS: [&str; 17] = [
    "t_radio_tower",
    "t_column",
    "t_nl_obelisk_0",
    "t_support_l",
    "t_buffer_stop",
    "t_little_column",
    "t_bollard",
    "t_column_halfway",
    "t_support_s",
    "t_nl_obelisk_1",
    "t_nl_obelisk_2",
    "t_nl_obelisk_3",
    "t_pedestal_temple",
    "t_pedestal_wyrm",
    "t_railroad_crossing_signal",
    "t_crossbuck_metal",
    "t_crossbuck_wood",
];

/// B4 machines/cabinets batch (2026-12-25, Joey D1
/// allowlist): shaped machine models seat by resolved
/// material id. Directional members (rack cabinets,
/// gas pump, slot/ticket machines, water pump) face
/// by the same wall-adjacency inference as panels
/// (Joey D2) but are NOT panel ids: wall cutaway
/// Full/Stub/Drop does not chop floor-standing
/// machines. Conveyor rotates to its run axis like
/// paper; transformers/breakers/arrester/vat radial.
const MACHINE_TERRAIN_MODEL_IDS: [&str; 14] = [
    "t_water_pump",
    "t_conveyor",
    "t_sai_box",
    "t_vat",
    "t_potential_trans",
    "t_gas_pump",
    "t_current_trans",
    "t_slot_machine",
    "t_lgtn_arrest",
    "t_oil_circ_brkr_l",
    "t_sai_box_damaged",
    "t_ticket_vendor",
    "t_oil_circ_brkr_s",
    "t_ticket_machine",
];

fn is_machine_directional_id(name: &str) -> bool {
    matches!(
        name,
        "t_water_pump"
            | "t_sai_box"
            | "t_sai_box_damaged"
            | "t_gas_pump"
            | "t_slot_machine"
            | "t_ticket_vendor"
            | "t_ticket_machine"
            // D3 machinery (2026-12-28): chamber/hatch/
            // cluster/trefoil faces the room.
            | "t_nanofab_body"
            | "t_cvdbody"
            | "t_milking_machine"
            | "t_nuclear_reactor"
    )
}

/// D3 machinery batch (2026-12-28, flat-terrain quality
/// rework): shaped fine models (tools/flat-terrain-donors/
/// d3_models.py, from the CDDA defs) seat by resolved
/// material id. Before this they were in NO standing
/// allowlist, so the wire path never seated or suppressed
/// them and the fill rule rendered each as a full-height
/// coarse pillar (Joey: "fix the pillar representation").
/// The four machines face by wall-adjacency inference
/// (is_machine_directional_id); the brick oven base is a
/// flat stacked-brick platform, radial. Not panel ids:
/// wall cutaway does not chop them.
const D3_TERRAIN_MODEL_IDS: [&str; 5] = [
    "t_nanofab_body",
    "t_cvdbody",
    "t_milking_machine",
    "t_nuclear_reactor",
    "t_brick_oven_base",
];

/// Flat-terrain quality integration (2026-12-28): the
/// non-D3 donor ids whose cloned/bespoke fine model must
/// seat instead of the coarse column (Joey: silhouettes
/// were full-height cubes/columns). Classes:
/// - radial: bramble door (shrub), fungus colony
///   (mound), vitrified column (bespoke round column),
///   sunken-helicopter water volumes + rotor (bespoke,
///   keep own slab like t_water_cube).
/// - panel (is_panel_terrain_id): boom-barrier controls
///   (donor t_gates_mech_control is a B2 panel), window
///   frame / windshield / shutters / curtains (window
///   plane faces the room, D6 Full cutaway default).
/// - run-axis (paper rule): layered paper wall, broken
///   bark wall (bespoke jagged), folded wall (bespoke
///   accordion; unfolded stays a plain wall column).
/// - ramp partner axis: earth ramps + low stairs
///   (bespoke wedges/steps; donor models were solid
///   blocks / ground slabs with no slope silhouette).
/// NOT here: vitrified bush/stairs + triffid slopes seat
/// via the SHRUB / GOES_UP / GOES_DOWN flag scenes
/// (wire.rs) — allowlisting would double-place them.
/// Plain walls (vitrified/nether/warped/bark-chipped)
/// keep the coarse column: full-height wall IS their
/// silhouette and the wall-line programme is not
/// started. FLAT floors keep their slab.
const FLAT_QUALITY_TERRAIN_MODEL_IDS: [&str; 19] = [
    "t_bramble_door_c",
    "t_fungus_colony",
    "t_vitrified_column",
    "t_sunkenhelicopter_floor",
    "t_sunkenhelicopter_floor_rotator",
    "t_sunkenhelicopter_roof",
    "t_sunkenhelicopter_rotor",
    "t_gates_boom_barrier",
    "t_vitrified_window_frame",
    "t_sunkenhelicopter_windshield_n",
    "t_window_boarded_shutters_closed",
    "t_vitrified_curtains",
    "t_paper_hard",
    "t_bark_wall_broken",
    "t_folded_wall",
    "t_earth_ramp_up_low",
    "t_earth_ramp_up_high",
    "t_earth_ramp_down_low",
    "t_earth_ramp_down_high",
];

/// Low stairs join the ramp partner axis (begin = low
/// section, end = high section) but are named apart
/// from the earth ramps above for the seating table.
const FLAT_QUALITY_LOW_STAIR_IDS: [&str; 2] = [
    "t_low_stairs_begin",
    "t_low_stairs_end",
];

/// Floor-surface ids whose def lacks FLAT (so the fill
/// rule columns them) but which ARE walkable surfaces:
/// broken metal floors, radiation platform, canvas
/// roof. No model placement; the coarse column above
/// the slab is aired and the tile keeps its own slab
/// texture (the surface depiction), exactly the slab a
/// FLAT floor would show.
/// Quality pass 2 lane B: warped/bone FLAT floors seat
/// low-relief models (flagstone / bone bed) over their
/// own kept slab; as plain slabs they read as featureless
/// magenta/pale sheets at 1x.
const FLAT_QUALITY_FLOOR_RELIEF_IDS: [&str; 2] = [
    "t_floor_warped",
    "t_nm_floor_bone",
];

const FLAT_QUALITY_SLAB_IDS: [&str; 4] = [
    "t_broken_metal_floor",
    "t_nl_broken_metal_floor",
    "t_rad_platform",
    "t_canvas_roof",
];

/// Ground-kind model ids whose coarse fill above the
/// slab is REAL volume, not a fill-rule artefact:
/// t_rock / t_soil / t_root_floor are WALL underground
/// fill (the cave wall IS the column) and t_lake_bed is
/// WATER_CUBE. Every other Ground-kind tile with fill
/// above its slab is a walkable surface whose def lacks
/// FLAT/SWIMMABLE/LIQUID (t_manhole, t_grate, pits,
/// railroad tracks, ramps -- the 2026-12-29 manhole
/// column in front of f_trashcan): the wire extension
/// airs that fill and keeps the tile's own slab, the
/// general form of the FLAT_QUALITY_SLAB_IDS allowlist
/// above (which stays for its model-less canvas roof).
const GROUND_FILL_IDS: [&str; 4] = [
    "t_rock",
    "t_soil",
    "t_root_floor",
    "t_lake_bed",
];

fn is_flat_quality_run_axis_id(name: &str) -> bool {
    matches!(name, "t_paper_hard" | "t_bark_wall_broken" | "t_folded_wall")
}

/// B6 vegetation/organic batch (2026-12-25, Joey D1
/// allowlist): radial organic objects seat shaped
/// models with identity on every side. Not panel ids:
/// wall cutaway Full/Stub/Drop does not apply (they
/// are not wall-mounted; in a chopped run they stand
/// full height like B5 posts). t_trunk is the fallen
/// log in its sprite's NS multitile form, fixed axis
/// (no connection inference this batch, flagged).
const VEG_TERRAIN_MODEL_IDS: [&str; 16] = [
    "t_tree_young",
    "t_fungus",
    "t_trunk",
    "t_fungus_mound",
    "t_stump",
    "t_bamboo_long",
    "t_bamboo_tall",
    "t_tree_fungal_young",
    "t_apiary_empty",
    "t_claymound",
    "t_apiary",
    "t_bamboo",
    "t_bamboo_harvested",
    "t_triffid_leaves",
    "t_bamboo_dead",
    "t_claymound_underground",
];

/// B3 gates/barriers batch (2026-12-26, Joey D1/D8):
/// run members seat as Fence-kind half models composed
/// by connection mask; open gates + backboard seat as
/// Standing full tiles (composing an open leaf by mask
/// would fill the opening and read closed). B3 groups
/// connect to barrier neighbours (walls, palisade line,
/// open-gate tiles), not only the fence family -- bars
/// in a wall opening and a palisade gate in its palisade
/// line have no fence-kind neighbours. Not panel ids:
/// wall cutaway does not chop them (D6 Full analogue --
/// a gate in a chopped run stands whole, deliberate).
const B3_FENCE_IDS: [&str; 14] = [
    "t_privacy_fencegate_c",
    "t_bars",
    "t_palisade_gate",
    "t_guardrail",
    "t_guardrail_bg_dp",
    "t_guardrail_hw_air",
    "t_junk_palisade",
    "t_retractable_gate_l",
    "t_retractable_gate_c",
    // Flat-terrain quality (2026-12-28): fence-kind
    // clones seat as barriers (indoor slab + barrier
    // connections), not legacy grass-only fences — a
    // portcullis / metal gate / glass bars indoors kept
    // its coarse column for lack of a grass block.
    "t_vitrified_bars",
    "t_portcullis",
    "t_gate_metal_c",
    "t_vitrified_fence_barbed",
    // Flat-quality pass 2 (2026-12-28): lowered boom
    // arm tiles seat their own striped fence-kind arm
    // segment (donor generator), not the t_guardrail
    // looks_like clone; barrier connections join the
    // arm to its controls housing / rest wall.
    "t_boom_barrier_lowered",
];
const B3_GATE_LEAF_IDS: [&str; 6] = [
    "t_privacy_fencegate_c",
    "t_palisade_gate",
    "t_retractable_gate_l",
    "t_retractable_gate_c",
    "t_gate_metal_c",
    // Flat-quality pass 2: a portcullis at a wall-run
    // end is a whole lowered grid, never a half leaf.
    "t_portcullis",
];
const B3_STANDING_IDS: [&str; 5] = [
    "t_privacy_fencegate_o",
    "t_palisade_gate_o",
    "t_retractable_gate_o",
    "t_backboard",
    "t_backboard_in",
];

/// W1 wall-line prototype (2026-12-28, Joey All A
/// D1-D10 + mockup set v3): house core, 21 ids. Walls
/// seat as mask-composed panel halves (Fence kind,
/// GateLeaf compose semantics: isolated/end tiles
/// complete the axis so the panel end is flush, corner/T
/// stay mask-faithful); doors/windows seat as full-tile
/// Standing models oriented by run axis + interior side.
/// Seating is allowlist by RESOLVED material id, so the
/// 45 terrain looks_like inheritors of these ids (pane-
/// glass family -> domestic/no-curtains/open, corrugated
/// metal door -> door c/o, locked alarms -> locked,
/// mdoor/secret-door-open -> frame) seat through their
/// donors exactly as their textures resolve. Default OFF
/// behind `CDDA_VOXEL_WALL_LINE=1` (D8: the default call
/// waits for the dense-city measurement + Joey's PC
/// frame-time; walls were not pre-granted a default-on
/// exception). With the gate off these ids keep their
/// coarse columns exactly as before -- in particular the
/// wall halves must never seat as legacy fences.
const W1_WALL_IDS: [&str; 13] = [
    "t_wall",
    "t_wall_w",
    "t_wall_r",
    "t_wall_b",
    "t_wall_y",
    "t_wall_p",
    "t_wall_P",
    "t_wall_g",
    "t_wall_gray",
    "t_wall_black",
    "t_wall_brown",
    "t_wall_cyan",
    "t_wall_orange",
];
const W1_OPENING_IDS: [&str; 8] = [
    "t_window_domestic",
    "t_window_no_curtains",
    "t_window_open",
    "t_window_boarded",
    "t_door_c",
    "t_door_o",
    "t_door_locked",
    "t_door_frame",
];

pub(crate) fn is_w1_wall_id(name: &str) -> bool {
    W1_WALL_IDS.contains(&name)
}

pub(crate) fn is_w1_opening_id(name: &str) -> bool {
    W1_OPENING_IDS.contains(&name)
}

/// Any W1 wall-line id (wall or opening). Shared with the
/// snapshot path (`snapshot_world::stamp_terrain`), which
/// seats pack models by kind and must honour the same
/// default-off gate as the wire path.
pub(crate) fn is_w1_id(name: &str) -> bool {
    is_w1_wall_id(name) || is_w1_opening_id(name)
}

/// Env-only W1 seating for callers with no menu setting
/// in scope (fixture/gate wrappers, the snapshot-path
/// default form): explicit `CDDA_VOXEL_WALL_LINE` wins,
/// else the D8 default OFF. The live paths seat
/// `video::wall_panels_effective(setting)` instead —
/// env > menu setting > off (wall-line menu lane,
/// 2026-12-29).
pub(crate) fn wall_line_enabled() -> bool {
    crate::video::wall_panels_effective(false)
}

/// Wall-line distance LOD (perf programme slice 3, design
/// 2026-12-29): a seating decision, not a mesher mode. A
/// W1 tile farther than `radius` (Euclidean, tile XY, z
/// ignored) from the player (`wire.wall_inputs.player`)
/// is not seated fine, so it keeps the coarse column
/// already in the filtered map -- byte-for-byte the
/// wall-line-off representation, per tile. Both render
/// paths call the one seating function, so raster, SW RT
/// and HW RT agree by construction. Default OFF overall:
/// LOD exists only inside `CDDA_VOXEL_WALL_LINE=1`.
///
/// Hysteresis (design slice 2): a tile inside the band
/// `radius < d <= radius + WALL_LOD_BAND` seats fine iff
/// it was fine in the previous build (`prev_fine`), so
/// boundary oscillation flips at most once per crossing
/// direction. The seating function is stateless; the
/// caller owns the previous set (returned in
/// [`WallLodStats::fine_set`]). Live plumbing
/// (integration 2026-12-29): the App seats
/// `CaptureArgs::wall_lod` with its held previous set,
/// raster/RT seating returns the new set in
/// `FrameOutcome::wall_lod_fine_set`, and the App feeds
/// it back next frame. Capture/fixture wrappers pass an
/// empty set (pure radius, deterministic captures).
#[derive(Debug, Clone, PartialEq)]
pub struct WallLod {
    radius: f32,
    prev_fine: std::collections::BTreeSet<(i32, i32, i32)>,
}

/// Assistant-default LOD radius in tiles (design AD:
/// player's building + immediate neighbours fine,
/// silhouette pop ~4 px at 960p default view).
pub(crate) const WALL_LOD_DEFAULT_RADIUS: f32 = 16.0;
/// Hysteresis band width in tiles beyond the radius.
pub(crate) const WALL_LOD_BAND: f32 = 2.0;

impl WallLod {
    pub fn new(
        radius: f32,
        prev_fine: std::collections::BTreeSet<(i32, i32, i32)>,
    ) -> Self {
        Self { radius, prev_fine }
    }

    /// Seat `tile` fine? `centre` is the player XY;
    /// `None` (no wall inputs) fails OPEN to full fine --
    /// LOD without a centre is undefined, and failing to
    /// coarse would make fixtures render like a W1
    /// regression. Cutaway-stubbed tiles are exempt
    /// (always fine): the stub representation must be
    /// LOD-invariant or the cut run steps mid-run.
    /// The seating radius in tiles (RT cache key /
    /// TAA scene key input: a radius change rebuilds).
    pub fn radius(&self) -> f32 {
        self.radius
    }

    pub(crate) fn seats_fine(
        &self,
        tile: (i32, i32, i32),
        centre: Option<[i32; 2]>,
        stubbed: bool,
    ) -> bool {
        if stubbed {
            return true;
        }
        let Some(c) = centre else { return true };
        let dx = (tile.0 - c[0]) as f32;
        let dy = (tile.1 - c[1]) as f32;
        let d2 = dx * dx + dy * dy;
        if d2 <= self.radius * self.radius {
            return true;
        }
        let outer = self.radius + WALL_LOD_BAND;
        d2 <= outer * outer && self.prev_fine.contains(&tile)
    }
}

/// What one seating pass decided, for the scene profile
/// (`lod_fine`/`lod_coarse`/`lod_centre`) and for the
/// caller's hysteresis state. Counts are W1 candidate
/// tiles (wall + opening ids with a model): `fine`
/// seated fine, `coarse` kept their column (beyond
/// radius, or wall-line off). `centre` is `None` when
/// the wire scene carried no player position -- the
/// fail-open case must be visible in the profile, or a
/// radius that silently did not apply produces
/// clean-looking wrong measurement numbers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WallLodStats {
    pub fine: usize,
    pub coarse: usize,
    pub centre: Option<[i32; 2]>,
    pub fine_set: std::collections::BTreeSet<(i32, i32, i32)>,
}

/// `CDDA_VOXEL_WALL_LINE_LOD=<tiles>`: unset = AD default
/// radius (only consulted when wall-line is on);
/// `0`/`off` = no LOD (full fine, the measurement arm);
/// a positive number = that radius. Anything else fails
/// LOUD (FOG precedent): a typo'd radius in a measurement
/// run must not produce plausible wrong numbers.
fn wall_lod_parse(v: Option<&str>) -> Result<Option<f32>, String> {
    match v {
        None => Ok(Some(WALL_LOD_DEFAULT_RADIUS)),
        Some("off") => Ok(None),
        Some(s) => {
            let r: f32 = s.parse().map_err(|_| {
                format!("bad CDDA_VOXEL_WALL_LINE_LOD {s:?}: want tiles, 0 or off")
            })?;
            if !r.is_finite() || r < 0.0 {
                return Err(format!(
                    "bad CDDA_VOXEL_WALL_LINE_LOD {s:?}: want tiles, 0 or off"
                ));
            }
            Ok(if r == 0.0 { None } else { Some(r) })
        }
    }
}

pub fn wall_lod_from_env() -> Result<Option<WallLod>, String> {
    wall_lod_seat(true, Default::default())
}

/// Seat this frame's LOD config: `None` when wall panels
/// are off (LOD exists only inside wall-line) or the env
/// disables it (`CDDA_VOXEL_WALL_LINE_LOD=0`/`off`);
/// otherwise the env/AD radius with the caller's
/// previous fine set for hysteresis. A bad env value
/// fails loud at seat time, never silently full-fine.
pub fn wall_lod_seat(
    wall_panels: bool,
    prev_fine: std::collections::BTreeSet<(i32, i32, i32)>,
) -> Result<Option<WallLod>, String> {
    if !wall_panels {
        return Ok(None);
    }
    let v = std::env::var("CDDA_VOXEL_WALL_LINE_LOD").ok();
    Ok(wall_lod_parse(v.as_deref())?.map(|r| WallLod::new(r, prev_fine)))
}

/// `[scene-profile] lod_fine=...` line, shared by every
/// seating path so a radius that silently didn't apply
/// is visible in measurement numbers.
pub(crate) fn print_lod_profile(stats: &WallLodStats) {
    if scene_profile_enabled() {
        eprintln!(
            "[scene-profile] lod_fine={} lod_coarse={} lod_centre={}",
            stats.fine,
            stats.coarse,
            match stats.centre {
                Some(c) => format!("{},{}", c[0], c[1]),
                None => "none".to_string(),
            }
        );
    }
}

/// Admission predicate for the two W1 seating sites.
/// Non-W1 classes are never LOD'd in this programme
/// (design section 7: no class without a measured share
/// of stamp/mesh/bake); wall-line off or LOD off admits
/// exactly as before.
fn wall_lod_admits(
    lod: Option<&WallLod>,
    wall_line: bool,
    name: &str,
    tile: (i32, i32, i32),
    centre: Option<[i32; 2]>,
    stubbed: bool,
) -> bool {
    if !wall_line || !(is_w1_wall_id(name) || is_w1_opening_id(name)) {
        return true;
    }
    match lod {
        None => true,
        Some(l) => l.seats_fine(tile, centre, stubbed),
    }
}

/// Cutaway stub height for wall-line models: 1 coarse
/// block above the floor slab (32 fine cells), capped.
const WALL_LINE_STUB_H: u32 = 32;

/// The stub-as-fine variant of a wall-line model (D4):
/// truncated to [`WALL_LINE_STUB_H`] with the top layer
/// recoloured toward the pale cut tone (hue kept, cut
/// shading read) so the chopped run caps instead of
/// showing the wall face colour on top. A stub door
/// keeps jambs + gap + the 90-degree leaf fin at stub
/// height; a stub window chops through sill/glass/boards.
fn wall_line_stub_model(model: &materials::PropModelData) -> materials::PropModelData {
    let mut stub = model.clone();
    let h = stub.size[1].min(WALL_LINE_STUB_H);
    stub.voxels
        .truncate((stub.size[0] * h * stub.size[2]) as usize);
    stub.size[1] = h;
    if h == 0 {
        return stub;
    }
    let (w, d) = (stub.size[0], stub.size[2]);
    let top = h - 1;
    let mut cap_of: std::collections::HashMap<u16, u16> = Default::default();
    for z in 0..d {
        for x in 0..w {
            let i = ((top * d + z) * w + x) as usize;
            let v = stub.voxels[i];
            if v == materials::PropModelData::EMPTY {
                continue;
            }
            let cap = *cap_of.entry(v).or_insert_with(|| {
                let c = stub
                    .palette
                    .get(v as usize)
                    .copied()
                    .unwrap_or([205, 198, 185]);
                let blend = |a: u8, b: u8| {
                    (a as f32 * 0.45 + b as f32 * 0.55).round() as u8
                };
                let code = stub.emissive_palette.get(v as usize).copied().unwrap_or(0);
                if stub.emissive_palette.len() < stub.palette.len() {
                    stub.emissive_palette.resize(stub.palette.len(), 0);
                }
                stub.palette
                    .push([blend(c[0], 205), blend(c[1], 198), blend(c[2], 185)]);
                stub.emissive_palette.push(code);
                (stub.palette.len() - 1) as u16
            });
            stub.voxels[i] = cap;
        }
    }
    stub
}

/// Quarter turns for a door/window model whose interior
/// face is +z (south) at turns 0. Run axis from the
/// connection mask (`conn` = [N, E, S, W] wall-line /
/// wall neighbours): a pure N-S run rotates the panel
/// into the line; the interior side is the enclosed /
/// open side perpendicular to the axis (panel scoring).
/// Corner/T/isolated tiles take the E-W axis (a door in
/// a corner is mapgen-rare; named assistant default).
fn wall_line_quarter_turns(conn: [bool; 4], n: [PanelNeighbour; 4]) -> u8 {
    let ns = conn[0] || conn[2];
    let ew = conn[1] || conn[3];
    let score = |f: usize| {
        let mut s = 0;
        if n[f].enclosed {
            s += 4;
        }
        if n[f].open {
            s += 2;
        }
        if n[f].wall {
            s -= 6;
        }
        s
    };
    if ns && !ew {
        // Interior east (turns 3) vs west (turns 1).
        if score(1) >= score(3) {
            3
        } else {
            1
        }
    } else {
        // Interior south (turns 0) vs north (turns 2);
        // south is the freestanding fallback.
        if score(2) >= score(0) {
            0
        } else {
            2
        }
    }
}

/// B7 shelters/structures batch (2026-12-26, Joey D1
/// allowlist): shaped structure models seat by resolved
/// material id. Directional members (downspout against
/// its wall, wooden-well bucket face, lean-to mouths,
/// slide runout, monkey-bars ladder face) face by the
/// same wall-adjacency inference as panels (Joey D2)
/// but are NOT panel ids: wall cutaway Full/Stub/Drop
/// does not chop them — in a chopped run they stand
/// full height like B5 posts / B6 vegetation (the
/// downspout beside a stubbed wall is the capture
/// case). Gutter trough rotates to its run/wall axis;
/// gutter drop, covered well, rootcellar and the rebar
/// cages are radial.
const SHELTER_TERRAIN_MODEL_IDS: [&str; 14] = [
    "t_gutter_downspout",
    "t_gutter",
    "t_gutter_drop",
    "t_reb_cage",
    "t_covered_well",
    "t_rootcellar",
    "t_monkey_bars",
    "t_slide",
    "t_improvised_shelter",
    "t_ov_reb_cage",
    "t_ov_smreb_cage",
    "t_improvised_shelter_filled",
    "t_tarptent",
    "t_wooden_well",
];

fn is_shelter_directional_id(name: &str) -> bool {
    matches!(
        name,
        "t_gutter_downspout"
            | "t_wooden_well"
            | "t_improvised_shelter"
            | "t_improvised_shelter_filled"
            | "t_tarptent"
            | "t_slide"
            | "t_monkey_bars"
    )
}

/// B11 singles batch (2026-12-26, Joey D1 allowlist,
/// all remaining batches in parallel): switch rosettes
/// (radial, colour core), railroad ramp wedges
/// (run-axis: partner/family neighbour inference,
/// sprite axis NS), broken/half stairs (fixed north
/// ascent like terrain_stairs), skylight frame and
/// catwalk plate (keep their own slab — skylight
/// centre is open void, catwalk spans a chasm; a
/// ground-dressed slab would fill both). Not panel
/// ids: wall cutaway Full/Stub/Drop does not apply.
const SINGLES_TERRAIN_MODEL_IDS: [&str; 12] = [
    "t_switch_even",
    "t_switch_gb",
    "t_switch_rb",
    "t_switch_rg",
    "t_railroad_ramp_up_low",
    "t_railroad_ramp_up_high",
    "t_railroad_ramp_down_low",
    "t_railroad_ramp_down_high",
    "t_wood_stairs_up_broken",
    "t_wood_stairs_up_half",
    "t_skylight_frame",
    "t_nl_catwalk",
];

fn ramp_partner_id(name: &str) -> Option<&'static str> {
    match name {
        "t_railroad_ramp_up_low" => Some("t_railroad_ramp_up_high"),
        "t_railroad_ramp_up_high" => Some("t_railroad_ramp_up_low"),
        "t_railroad_ramp_down_low" => Some("t_railroad_ramp_down_high"),
        "t_railroad_ramp_down_high" => Some("t_railroad_ramp_down_low"),
        // Flat-terrain quality (2026-12-28): earth ramp
        // wedges + low-stair sections pair the same way
        // (low/begin partner toward model north).
        "t_earth_ramp_up_low" => Some("t_earth_ramp_up_high"),
        "t_earth_ramp_up_high" => Some("t_earth_ramp_up_low"),
        "t_earth_ramp_down_low" => Some("t_earth_ramp_down_high"),
        "t_earth_ramp_down_high" => Some("t_earth_ramp_down_low"),
        "t_low_stairs_begin" => Some("t_low_stairs_end"),
        "t_low_stairs_end" => Some("t_low_stairs_begin"),
        _ => None,
    }
}

/// Quarter turns for a ramp wedge whose slope rises to
/// model north at turns 0 (model north points N/E/S/W
/// at turns 0/1/2/3). The pair partner sits toward
/// model north for the low tiles and toward model
/// south for the high tiles; partner direction, when
/// present, fixes both axis and flip. Without a
/// partner, an E-W family run rotates the axis;
/// otherwise fixed sprite axis (NS).
fn b11_ramp_quarter_turns(name: &str, partner: [bool; 4], family: [bool; 4]) -> u8 {
    // Direction order [N, E, S, W].
    if let Some(d) = partner.iter().position(|&p| p) {
        return if name.ends_with("_low") || name.ends_with("_begin") {
            d as u8
        } else {
            ((d + 2) % 4) as u8
        };
    }
    if (family[1] || family[3]) && !family[0] && !family[2] {
        1
    } else {
        0
    }
}

/// B8 LIXA/exotic batch (2026-12-26, Joey Q1-Q8):
/// 10 shaped builders seat by resolved material id.
/// Chamber trio composes along its run axis (rotate
/// to a N-S run, family neighbours across states);
/// compressors + laser face by wall-adjacency (Q5);
/// resin portals seat wall-axis with door cutaway
/// behaviour (Q8); brain radial block. t_nm_ichor_sh
/// is NOT here: liquid ground kind (Q6).
const B8_TERRAIN_MODEL_IDS: [&str; 10] = [
    "t_LIXA_tube",
    "t_LIXA_unfolded_tube",
    "t_LIXA_unfolded_tube_broken",
    "t_LIXA_laser",
    "t_LIXA_portal_pulse",
    "t_LIXA_unfolded_portal_pulse",
    "t_resin_hole_c",
    "t_resin_hole_o",
    "t_resin_hole",
    "t_nm_brain",
];

fn is_b8_chamber_id(name: &str) -> bool {
    matches!(
        name,
        "t_LIXA_tube" | "t_LIXA_unfolded_tube" | "t_LIXA_unfolded_tube_broken"
    )
}

fn is_b8_resin_id(name: &str) -> bool {
    matches!(name, "t_resin_hole_c" | "t_resin_hole_o" | "t_resin_hole")
}

/// Chamber run-axis turns with front (red channel,
/// +z at turns 0) facing the room: E-W run turns
/// 0 (front S) / 2 (front N), N-S run turns 1
/// (front W) / 3 (front E), chosen away from a
/// mounting wall; fixed 0/1 freestanding.
fn chamber_quarter_turns(ns_run: bool, n: [PanelNeighbour; 4]) -> u8 {
    if ns_run {
        if n[3].wall && !n[1].wall {
            3 // wall west -> front east
        } else {
            1 // front west
        }
    } else if n[2].wall && !n[0].wall {
        2 // wall south -> front north
    } else {
        0 // front south
    }
}

fn is_b8_directional_id(name: &str) -> bool {
    matches!(
        name,
        "t_LIXA_laser" | "t_LIXA_portal_pulse" | "t_LIXA_unfolded_portal_pulse"
    )
}

/// Panel-facing ids: the B1+B2 batch plus the elevator
/// controls from the first fine lane (their button face
/// pointed south unconditionally — the unresolved facing
/// this prototype fixes). Paper (run-axis) and water
/// (radial) keep their existing rules.
fn is_panel_terrain_id(name: &str) -> bool {
    PANEL_TERRAIN_MODEL_IDS.contains(&name)
        || matches!(
            name,
            "t_elevator_control"
                | "t_elevator_control_off"
                // Flat-terrain quality (2026-12-28):
                // controls + window-plane ids face the
                // room; D6 Full keeps them whole beside
                // a stubbed run.
                | "t_gates_boom_barrier"
                | "t_vitrified_window_frame"
                | "t_sunkenhelicopter_windshield_n"
                | "t_window_boarded_shutters_closed"
                | "t_vitrified_curtains"
        )
}

/// What a panel model does when its mounting wall is
/// stubbed by the wall cutaway. Switchable via
/// `CDDA_VOXEL_PANEL_CUTAWAY=stub|full|drop`; default
/// Full is Joey's D6 pick (2026-12-25 sign-off, chosen
/// by eye from the three-way capture: the panel stays
/// whole next to the stubbed run). Stub clips at y20:
/// floor-standing cabinets truncate, wall plates
/// mounted at y18 chop away with their wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelCutawayMode {
    Stub,
    Full,
    Drop,
}

impl PanelCutawayMode {
    pub(crate) fn from_env() -> Self {
        Self::parse(std::env::var("CDDA_VOXEL_PANEL_CUTAWAY").ok().as_deref())
    }

    fn parse(value: Option<&str>) -> Self {
        match value {
            Some("stub") => Self::Stub,
            Some("drop") => Self::Drop,
            // Joey D6 (2026-12-25): Full is the default.
            _ => Self::Full,
        }
    }
}

/// One neighbour tile's verdict for panel orientation
/// inference, in direction order [N, E, S, W].
#[derive(Debug, Clone, Copy, Default)]
struct PanelNeighbour {
    /// Opaque/boundary column (a mounting-wall candidate),
    /// including a cutaway stub.
    wall: bool,
    /// The wall column was stubbed by the wall cutaway.
    stub: bool,
    /// Open floor (slab only, nothing above).
    open: bool,
    /// Inside the enclosed set (room side).
    enclosed: bool,
}

/// Quarter turns for a panel model whose front face is
/// +z (south) at turns 0 (fine stamper rotation:
/// 1 = west, 2 = north, 3 = east). Wall-adjacency
/// inference (Joey D2): face away from the mounting
/// wall; enclosed/open room side breaks ties; fixed
/// south fallback freestanding. Scoring: mounting wall
/// opposite +4, facing open floor +2, facing enclosed
/// +4, facing a wall -6; deterministic preference
/// S > E > W > N on exact ties (south is the sprite
/// convention and the freestanding fallback).
fn panel_quarter_turns(n: [PanelNeighbour; 4]) -> u8 {
    // Direction index -> quarter turns facing that way.
    const TURNS: [u8; 4] = [2, 3, 0, 1]; // N, E, S, W
    const PREF: [i32; 4] = [0, 2, 3, 1]; // S > E > W > N
    let mut best = 2usize; // south
    let mut best_key = (i32::MIN, i32::MIN);
    for f in 0..4 {
        let opp = (f + 2) % 4;
        let mut score = 0;
        if n[opp].wall {
            score += 4;
        }
        if n[f].wall {
            score -= 6;
        }
        if n[f].open {
            score += 2;
        }
        if n[f].enclosed {
            score += 4;
        }
        let key = (score, PREF[f]);
        if key > best_key {
            best_key = key;
            best = f;
        }
    }
    TURNS[best]
}

/// Facing direction index [N,E,S,W] for a quarter-turns
/// value (inverse of panel_quarter_turns' TURNS).
fn panel_facing_dir(quarter_turns: u8) -> usize {
    match quarter_turns % 4 {
        0 => 2, // south
        1 => 3, // west
        2 => 0, // north
        _ => 1, // east
    }
}

/// The wire world's form of
/// [`extend_prop_scene_with_terrain`] (D3-A: fine props
/// always on): fence terrain in a wire map seats as fine
/// models composed by connection mask, exactly as the
/// fixture path seats `TILE_FENCE`. A tile is a fence
/// tile when any block in its level column resolves
/// (wire terrain id -> def string id -> material) to a
/// material whose recorded model kind is
/// [`materials::ModelKind::Fence`] with a model — the
/// voxelizer builds those models as halves for this
/// composition (`terrain_chainfence` /
/// `terrain_fence_panel`). Each fence material composes
/// from its OWN half. Suppression replaces the tile's
/// column with the scene's own grass block (copied
/// verbatim, the wire tree seating's rule) under the
/// model; a world with no grass block — or no material
/// id map — keeps its coarse fences rather than
/// fabricating ground. Before this, the wire prepares
/// never seated fence models at all: wire fences
/// rendered as coarse blocks while the fixture path
/// showed the lattice.
#[cfg(test)]
pub(crate) fn extend_prop_scene_with_wire_terrain(
    map: &mut mesher::chunk::ChunkMap,
    wire: &crate::wire::WireScene,
    textures_dir: &Path,
    scale: mesher::scale::WorldScale,
    props: &crate::frame::PropScene,
) -> Result<crate::frame::PropScene, String> {
    let wall_line = wall_line_enabled();
    // LOD only exists inside wall-line (default off
    // overall); with wall-line on, the AD radius applies
    // unless the env disables/overrides it. Stateless
    // here (empty prev set): captures/gates are pure
    // radius; live hysteresis state is a named remainder.
    let lod = if wall_line {
        wall_lod_from_env()?
    } else {
        None
    };
    let (scene, stats) = extend_prop_scene_with_wire_terrain_mode(
        map,
        wire,
        textures_dir,
        scale,
        props,
        PanelCutawayMode::from_env(),
        wall_line,
        lod.as_ref(),
    )?;
    print_lod_profile(&stats);
    Ok(scene)
}

pub(crate) fn extend_prop_scene_with_wire_terrain_mode(
    map: &mut mesher::chunk::ChunkMap,
    wire: &crate::wire::WireScene,
    textures_dir: &Path,
    scale: mesher::scale::WorldScale,
    props: &crate::frame::PropScene,
    panel_cutaway: PanelCutawayMode,
    wall_line: bool,
    lod: Option<&WallLod>,
) -> Result<(crate::frame::PropScene, WallLodStats), String> {
    use std::collections::{BTreeMap, BTreeSet};
    let lod_centre = wire
        .wall_inputs
        .as_ref()
        .map(|wi| [wi.player[0], wi.player[1]]);
    let Some(ids) = &wire.material_ids else {
        return Ok((
            props.clone(),
            WallLodStats {
                centre: lod_centre,
                ..Default::default()
            },
        ));
    };
    let table =
        materials::MaterialTable::load_cached(textures_dir).map_err(|e| format!("materials: {e}"))?;
    let per = scale.blocks_per_z_level as i32;
    let mut groups: BTreeMap<String, BTreeSet<(i32, i32, i32)>> = BTreeMap::new();
    let mut standing: BTreeMap<String, BTreeSet<(i32, i32, i32)>> = BTreeMap::new();
    // Code-3 Ground models (ground-stamping lane,
    // 2026-12-28; scope-b assistant default): only ground
    // models carrying dormant source voxels seat — lava /
    // ichor / *_olight / utility light, 11 ids in the live
    // pack. Ordinary floors keep the textured coarse slab:
    // stamping every ground tile would add a ~7.9k-cell
    // fine volume per floor tile (283 ground models) for
    // no emitter benefit. Slab block only (b == 0): the
    // ground surface is the slab, fill above is air/other.
    let mut ground: BTreeMap<String, BTreeSet<(i32, i32, i32)>> = BTreeMap::new();
    // B3 connection targets beyond the fence family: any
    // tile whose column rises opaque above its slab (wall,
    // palisade, door, tree) or carries a cutaway stub.
    let mut barrier: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    // W1 wall-line: connection targets (W1 tiles + any
    // full-height wall material, height_voxels >= 3, so a
    // W1 panel meets a coarse concrete/brick run flush)
    // and cutaway-stubbed tiles (stub-as-fine, D4).
    let mut wall_connect: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    let mut wall_stub: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    // W1 candidate tiles for the LOD stats (wall +
    // opening ids with a seatable model kind), counted
    // whether or not LOD seats them.
    let mut w1_tiles: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    // Flat-quality floor surfaces: air the column, keep slab.
    let mut slab_surfaces: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    for (coord, chunk) in &map.chunks {
        for level in 0..chunk.levels as i32 {
            for b in 0..per {
                let bz = level * per + b;
                for ly in 0..mesher::chunk::CHUNK_H as i32 {
                    for lx in 0..mesher::chunk::CHUNK_W as i32 {
                        let blk = chunk.grid.get(lx, ly, bz);
                        let id = blk.id;
                        let x = coord[0] * mesher::chunk::CHUNK_W as i32 + lx;
                        let y = coord[1] * mesher::chunk::CHUNK_H as i32 + ly;
                        let Some(name) = ids.get(&id) else {
                            if (b >= 1 && blk.pass == mesher::block::Pass::Opaque)
                                || blk.is_cut_stub()
                            {
                                barrier.insert((x, y, level));
                            }
                            if blk.is_cut_stub() {
                                wall_stub.insert((x, y, level));
                            }
                            continue;
                        };
                        let mat = table.get(name);
                        // Slab surfaces: the allowlisted
                        // model-less floors, plus any
                        // Ground-kind tile carrying fill
                        // above its slab (its def lacks
                        // FLAT, so build_columns filled the
                        // level; ordinary Ground models are
                        // not seated, so the fill would
                        // render as a coarse column -- the
                        // t_manhole column). Code-3 Ground
                        // tiles keep their own stamper's
                        // airing; GROUND_FILL_IDS keep
                        // their real fill volume. A slab
                        // surface is never a barrier or a
                        // cutaway stub.
                        let ground_fill = b >= 1
                            && mat.is_some_and(|m| {
                                matches!(m.model_kind, materials::ModelKind::Ground)
                                    && m.model.as_ref().is_some_and(|model| {
                                        !model.emissive_palette.contains(&3)
                                    })
                            })
                            && !GROUND_FILL_IDS.contains(&name.as_str());
                        if FLAT_QUALITY_SLAB_IDS.contains(&name.as_str()) || ground_fill {
                            slab_surfaces.insert((x, y, level));
                            continue;
                        }
                        if (b >= 1 && blk.pass == mesher::block::Pass::Opaque)
                            || blk.is_cut_stub()
                        {
                            barrier.insert((x, y, level));
                        }
                        if blk.is_cut_stub() {
                            wall_stub.insert((x, y, level));
                        }
                        let Some(mat) = mat else { continue };
                        if mat.model.is_none() {
                            continue;
                        }
                        // Connection + stub collection is
                        // LOD-BLIND (design 1.1): a coarse
                        // beyond-radius neighbour must still
                        // count in the mask, or the boundary
                        // fine panel composes as a run end
                        // and grows a fin into the coarse
                        // column. Only admission below is
                        // radius-gated. (x/y hoisted above
                        // the slab-surface classification;
                        // slab surfaces continue before this
                        // collection and are never W1 ids:
                        // walls are Fence-kind, openings
                        // Standing-kind, ground_fill needs
                        // Ground-kind.)

                        if wall_line
                            && (mat.height_voxels >= 3
                                || is_w1_wall_id(name)
                                || is_w1_opening_id(name))
                        {
                            wall_connect.insert((x, y, level));
                        }
                        if (is_w1_wall_id(name) || is_w1_opening_id(name))
                            && matches!(
                                mat.model_kind,
                                materials::ModelKind::Fence
                                    | materials::ModelKind::Standing
                            )
                        {
                            w1_tiles.insert((x, y, level));
                        }
                        if b == 0
                            && matches!(mat.model_kind, materials::ModelKind::Ground)
                            && mat
                                .model
                                .as_ref()
                                .is_some_and(|m| m.emissive_palette.contains(&3))
                        {
                            ground.entry(name.clone()).or_default().insert((x, y, level));
                        } else if matches!(mat.model_kind, materials::ModelKind::Fence)
                            && (wall_line || !is_w1_wall_id(name))
                            && wall_lod_admits(
                                lod,
                                wall_line,
                                name,
                                (x, y, level),
                                lod_centre,
                                wall_stub.contains(&(x, y, level)),
                            )
                        {
                            // W1 wall halves seat only behind
                            // the D8 env gate; off, they keep
                            // their coarse columns and must
                            // never compose as legacy fences.
                            groups.entry(name.clone()).or_default().insert((x, y, level));
                        } else if matches!(mat.model_kind, materials::ModelKind::Standing)
                            && (STANDING_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || PANEL_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || POST_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || MACHINE_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || D3_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || VEG_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || B3_STANDING_IDS.contains(&name.as_str())
                                || SHELTER_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || SINGLES_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || B8_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || FLAT_QUALITY_TERRAIN_MODEL_IDS.contains(&name.as_str())
                                || FLAT_QUALITY_LOW_STAIR_IDS.contains(&name.as_str())
                                || FLAT_QUALITY_FLOOR_RELIEF_IDS.contains(&name.as_str())
                                || (wall_line && is_w1_opening_id(name)))
                            && wall_lod_admits(
                                lod,
                                wall_line,
                                name,
                                (x, y, level),
                                lod_centre,
                                wall_stub.contains(&(x, y, level)),
                            )
                        {
                            standing
                                .entry(name.clone())
                                .or_default()
                                .insert((x, y, level));
                        }
                    }
                }
            }
        }
    }
    // Air slab-surface fill now, before fence/standing
    // processing reads the map (panel neighbours, run
    // connections): a manhole column must not read as a
    // wall to its neighbours either. The slab block
    // itself (b == 0) is kept verbatim.
    for &(x, y, level) in &slab_surfaces {
        for b in 1..per {
            map.set_global_block(x, y, level * per + b, mesher::block::Block::AIR);
        }
    }
    // LOD verdicts for the profile + hysteresis state,
    // computed from the same predicate admission used.
    let mut lod_stats = WallLodStats {
        centre: lod_centre,
        ..Default::default()
    };
    for tile in &w1_tiles {
        let fine = wall_line
            && match lod {
                None => true,
                Some(l) => {
                    l.seats_fine(*tile, lod_centre, wall_stub.contains(tile))
                }
            };
        if fine {
            lod_stats.fine += 1;
            lod_stats.fine_set.insert(*tile);
        } else {
            lod_stats.coarse += 1;
        }
    }
    if groups.is_empty() && standing.is_empty() && ground.is_empty() && slab_surfaces.is_empty() {
        return Ok((props.clone(), lod_stats));
    }
    // The scene's own ground blocks, copied verbatim (the
    // same search `stamp_wire_standing_into` performs):
    // fences dress their slab as grass (outdoor rule);
    // standing panels prefer an indoor floor, then grass,
    // then dirt — a paper wall inside a building must not
    // stand on a grass slab just because the scene also
    // contains a yard.
    let find_ground = |names: &[&str]| -> Option<mesher::block::Block> {
        // Every wire id resolving to a wanted name is a
        // candidate, in `names` order: several ids can map
        // to one material (looks_like aliases), and picking
        // one arbitrary HashMap entry made the search fail
        // whenever that alias was absent from the map --
        // W1 walls then kept coarse columns at random
        // (2026-12-28 capture flake).
        for want in names {
            let want_ids: Vec<u32> = ids
                .iter()
                .filter(|(_, s)| s.as_str() == *want)
                .map(|(id, _)| *id)
                .collect();
            for chunk in map.chunks.values() {
                let size = chunk.grid.size;
                for bz in 0..size[2] as i32 {
                    for by in 0..size[1] as i32 {
                        for bx in 0..size[0] as i32 {
                            let b = chunk.grid.get(bx, by, bz);
                            if want_ids.contains(&b.id) && !b.is_air() {
                                return Some(b);
                            }
                        }
                    }
                }
            }
        }
        None
    };
    let grass_block = find_ground(&["t_grass"]);
    let panel_ground = find_ground(&["t_floor", "t_grass", "t_dirt"]);
    let mut out = props.clone();
    let mut next_id = props
        .models
        .iter()
        .map(|(id, _)| *id)
        .max()
        .map_or(0, |m| m + 1);
    // (x, y, level, slab replacement; None = keep slab)
    let mut suppress: Vec<(i32, i32, i32, Option<mesher::block::Block>)> = Vec::new();
    // Fences compose against the whole fence FAMILY's
    // tiles (see compose_fence_models): a gate connects
    // to the fence row it sits in. No grass block = the
    // fences keep their coarse columns (never fabricate
    // ground), exactly as before.
    {
        let fence_family: BTreeSet<(i32, i32, i32)> =
            groups.values().flat_map(|t| t.iter().copied()).collect();
        // B3 run connections: fence family + barrier tiles
        // + B3 standing gate tiles (an open gate still
        // joins the run it stands in).
        let mut b3_connections = fence_family.clone();
        b3_connections.extend(barrier.iter().copied());
        for (name, tiles) in &standing {
            if B3_STANDING_IDS.contains(&name.as_str()) {
                b3_connections.extend(tiles.iter().copied());
            }
        }
        for (name, tiles) in &groups {
            let is_b3 = B3_FENCE_IDS.contains(&name.as_str());
            let is_w1 = is_w1_wall_id(name);
            // Legacy fences keep the grass-only rule; B3
            // barriers and W1 walls also seat indoors.
            let slab = if is_b3 || is_w1 { panel_ground } else { grass_block };
            let Some(slab) = slab else { continue };
            let half = table
                .get(name)
                .and_then(|m| m.model.clone())
                .expect("fence group resolved to a model above");
            // W1 walls take GateLeaf compose semantics
            // (isolated/end completes the axis, corner/T
            // mask-faithful) against the wall connection
            // set, stubbing as fine in a chopped run.
            let mode = if is_w1 || B3_GATE_LEAF_IDS.contains(&name.as_str()) {
                ComposeMode::GateLeaf
            } else if is_b3 {
                ComposeMode::Barrier
            } else {
                ComposeMode::Legacy
            };
            let connections = if is_w1 {
                &wall_connect
            } else if is_b3 {
                &b3_connections
            } else {
                &fence_family
            };
            let stubs = if is_w1 {
                &wall_stub
            } else {
                &BTreeSet::new()
            };
            let mut fence_suppress: Vec<(i32, i32, i32)> = Vec::new();
            compose_fence_models(
                &half,
                tiles,
                connections,
                mode,
                stubs,
                &mut next_id,
                &mut out.models,
                &mut out.placements,
                &mut fence_suppress,
            );
            suppress.extend(
                fence_suppress
                    .into_iter()
                    .map(|(x, y, level)| (x, y, level, Some(slab))),
            );
        }
    }
    // Standing terrain models (the allowlists above): one
    // placement per tile, model seated slab-top by the
    // prop stamper like furniture. Paper walls rotate to
    // their run: a tile whose same-material neighbours
    // run N-S (and not E-W) gets a quarter turn, so the
    // panel is never edge-on to its own wall line. Panel
    // ids (B1+B2 + elevator controls) face by
    // wall-adjacency inference (Joey D2) and follow the
    // panel cutaway mode when their mounting wall is
    // stubbed (Joey D6).
    // Neighbour classification reads the filtered map
    // (cutaway already applied: a stubbed wall keeps its
    // marked bottom block, so it still orients the panel)
    // plus wall_inputs boundary/enclosed sets at the
    // player's z when derived.
    let panel_neighbours = |x: i32, y: i32, level: i32| -> [PanelNeighbour; 4] {
        const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)]; // N E S W
        let base = level * per;
        let inputs = wire.wall_inputs.as_ref().filter(|wi| {
            level == wi.player[2] - wire.min_game_z
        });
        DIRS.map(|(dx, dy)| {
            let (nx, ny) = (x + dx, y + dy);
            let mut n = PanelNeighbour::default();
            let slab = map.block_at(nx, ny, base);
            if slab.is_cut_stub() {
                n.wall = true;
                n.stub = true;
            }
            let mut above_air = true;
            for b in 1..per {
                let blk = map.block_at(nx, ny, base + b);
                if !blk.is_air() {
                    above_air = false;
                    if blk.pass == mesher::block::Pass::Opaque {
                        n.wall = true;
                    }
                    if blk.is_cut_stub() {
                        n.wall = true;
                        n.stub = true;
                    }
                }
            }
            n.open = !slab.is_air() && above_air && !n.wall;
            if let Some(wi) = inputs {
                if wi.boundary.contains(&[nx, ny]) || wi.opaque.contains(&[nx, ny]) {
                    n.wall = true;
                }
                if wi.enclosed.contains(&[nx, ny]) {
                    n.enclosed = true;
                }
            }
            n
        })
    };
    // B3 standing-gate run axis: connected neighbours are
    // barrier tiles, fence-family tiles, or other B3
    // standing tiles (the run the gate stands in).
    let run_connected = |x: i32, y: i32, level: i32| -> bool {
        barrier.contains(&(x, y, level))
            || groups.values().any(|t| t.contains(&(x, y, level)))
            || standing.iter().any(|(n, t)| {
                B3_STANDING_IDS.contains(&n.as_str()) && t.contains(&(x, y, level))
            })
    };
    // B8 family unions: a chamber run mixes states
    // (folded -> unfolded -> broken), a resin run
    // mixes closed/open/hole; run-axis reads the
    // family, not the single material.
    let chamber_tiles: BTreeSet<(i32, i32, i32)> = standing
        .iter()
        .filter(|(n, _)| is_b8_chamber_id(n))
        .flat_map(|(_, t)| t.iter().copied())
        .collect();
    let resin_tiles: BTreeSet<(i32, i32, i32)> = standing
        .iter()
        .filter(|(n, _)| is_b8_resin_id(n))
        .flat_map(|(_, t)| t.iter().copied())
        .collect();
    for (name, tiles) in &standing {
        let is_water = name == "t_water_cube";
        // B11: skylight (open centre) and catwalk (over
        // chasm) keep their own slab like the water
        // cube; ground dressing would fill the void /
        // floor the chasm, and a groundless scene must
        // still seat them.
        let keep_slab = is_water
            || matches!(
                name.as_str(),
                "t_skylight_frame"
                    | "t_nl_catwalk"
                    // Sunken helicopter: metal/scrap slab
                    // is the aisle/roof under the water
                    // volume model.
                    | "t_sunkenhelicopter_floor"
                    | "t_sunkenhelicopter_floor_rotator"
                    | "t_sunkenhelicopter_roof"
                    | "t_sunkenhelicopter_rotor"
                    // Floor relief: tinted donor floor slab
                    // stays under the relief model.
                    | "t_floor_warped"
                    | "t_nm_floor_bone"
            );
        if !keep_slab && panel_ground.is_none() {
            continue; // no ground to dress the slab with
        }
        let model = table
            .get(name)
            .and_then(|m| m.model.clone())
            .expect("standing group resolved to a model above");
        let id = next_id;
        next_id += 1;
        out.models.push((id, model.clone()));
        // Lazily allocated cutaway-stub variant (same
        // model truncated to stub height), shared per
        // material within the call.
        let mut stub_id: Option<u32> = None;
        for &(x, y, level) in tiles {
            let mut furn_id = id;
            let quarter_turns = if is_w1_opening_id(name) {
                // W1 door/window: run axis + interior side;
                // a stubbed tile stubs as fine (jambs + gap
                // + leaf fin / chopped window, D4).
                if wall_stub.contains(&(x, y, level)) {
                    furn_id = *stub_id.get_or_insert_with(|| {
                        let stub = wall_line_stub_model(&model);
                        let sid = next_id;
                        next_id += 1;
                        out.models.push((sid, stub));
                        sid
                    });
                }
                const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
                let conn = DIRS.map(|(dx, dy)| {
                    wall_connect.contains(&(x + dx, y + dy, level))
                });
                wall_line_quarter_turns(conn, panel_neighbours(x, y, level))
            } else if B3_STANDING_IDS.contains(&name.as_str())
                && !matches!(name.as_str(), "t_backboard" | "t_backboard_in")
            {
                // Open gate: panel plane along its run
                // (E-W at turns 0; N-S run rotates a
                // quarter turn, the paper-wall rule).
                let ns = run_connected(x, y - 1, level) || run_connected(x, y + 1, level);
                let ew = run_connected(x - 1, y, level) || run_connected(x + 1, y, level);
                if ns && !ew { 1 } else { 0 }
            } else if matches!(name.as_str(), "t_backboard" | "t_backboard_in") {
                // Hoop rim faces the court: away from its
                // mounting wall / toward open floor (panel
                // inference; not a panel id, no cutaway).
                panel_quarter_turns(panel_neighbours(x, y, level))
            } else if let Some(partner_id) = ramp_partner_id(name) {
                // B11 ramp run-axis: partner/family
                // neighbour dirs [N, E, S, W] from the
                // standing map (all ramp tiles seat).
                const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
                let partner_tiles = standing.get(partner_id);
                let partner = DIRS.map(|(dx, dy)| {
                    partner_tiles
                        .map_or(false, |t| t.contains(&(x + dx, y + dy, level)))
                });
                let family = DIRS.map(|(dx, dy)| {
                    standing.iter().any(|(id, t)| {
                        ramp_partner_id(id).is_some()
                            && t.contains(&(x + dx, y + dy, level))
                    })
                });
                b11_ramp_quarter_turns(name, partner, family)
            } else if is_b8_chamber_id(name) {
                // Tube axis is E-W at turns 0; a N-S
                // family run rotates to the run.
                let ns_run = (chamber_tiles.contains(&(x, y - 1, level))
                    || chamber_tiles.contains(&(x, y + 1, level)))
                    && !chamber_tiles.contains(&(x - 1, y, level))
                    && !chamber_tiles.contains(&(x + 1, y, level));
                chamber_quarter_turns(ns_run, panel_neighbours(x, y, level))
            } else if is_b8_directional_id(name) {
                // Q5: aperture/panel faces the room.
                panel_quarter_turns(panel_neighbours(x, y, level))
            } else if is_b8_resin_id(name) {
                // Q8: wall-axis seating + door cutaway.
                // Slab plane is E-W at turns 0; wall or
                // resin neighbours running N-S rotate it
                // into the wall line.
                let n = panel_neighbours(x, y, level);
                let ns = resin_tiles.contains(&(x, y - 1, level))
                    || resin_tiles.contains(&(x, y + 1, level))
                    || n[0].wall
                    || n[2].wall;
                let ew = resin_tiles.contains(&(x - 1, y, level))
                    || resin_tiles.contains(&(x + 1, y, level))
                    || n[1].wall
                    || n[3].wall;
                let turns = if ns && !ew { 1 } else { 0 };
                // Door cutaway: a portal in a chopped
                // run follows the panel mode (Full
                // default keeps it whole like a door
                // leaf in the stubbed run; Stub clips
                // to stub height; Drop airs it).
                if n.iter().any(|d| d.stub) {
                    match panel_cutaway {
                        PanelCutawayMode::Full => {}
                        PanelCutawayMode::Drop => {
                            suppress.push((x, y, level, panel_ground));
                            continue;
                        }
                        PanelCutawayMode::Stub => {
                            const STUB_H: u32 = 20;
                            furn_id = *stub_id.get_or_insert_with(|| {
                                let mut stub = model.clone();
                                let h = stub.size[1].min(STUB_H);
                                stub.voxels.truncate(
                                    (stub.size[0] * h * stub.size[2]) as usize,
                                );
                                stub.size[1] = h;
                                let sid = next_id;
                                next_id += 1;
                                out.models.push((sid, stub));
                                sid
                            });
                        }
                    }
                }
                turns
            } else if name == "t_conveyor"
                && (tiles.contains(&(x, y - 1, level)) || tiles.contains(&(x, y + 1, level)))
                && !tiles.contains(&(x - 1, y, level))
                && !tiles.contains(&(x + 1, y, level))
            {
                // Bed travel is E-W at turns 0; a N-S run
                // rotates so rollers stay across travel.
                1
            } else if name == "t_gutter" {
                // Trough long axis is E-W at turns 0:
                // rotate for a N-S gutter run, else keep
                // the axis parallel to the mounting wall
                // (wall east/west -> N-S trough).
                let n = panel_neighbours(x, y, level);
                let run_ns = (tiles.contains(&(x, y - 1, level))
                    || tiles.contains(&(x, y + 1, level)))
                    && !tiles.contains(&(x - 1, y, level))
                    && !tiles.contains(&(x + 1, y, level));
                if run_ns || ((n[1].wall || n[3].wall) && !n[0].wall && !n[2].wall) {
                    1
                } else {
                    0
                }
            } else if is_machine_directional_id(name) || is_shelter_directional_id(name) {
                panel_quarter_turns(panel_neighbours(x, y, level))
            } else if (name == "t_paper" || is_flat_quality_run_axis_id(name))
                && (tiles.contains(&(x, y - 1, level)) || tiles.contains(&(x, y + 1, level)))
                && !tiles.contains(&(x - 1, y, level))
                && !tiles.contains(&(x + 1, y, level))
            {
                1
            } else if is_panel_terrain_id(name) {
                let n = panel_neighbours(x, y, level);
                let turns = panel_quarter_turns(n);
                let mounting = (panel_facing_dir(turns) + 2) % 4;
                let stubbed = n[mounting].stub
                    || (!n.iter().any(|d| d.wall) && n.iter().any(|d| d.stub));
                if stubbed {
                    match panel_cutaway {
                        PanelCutawayMode::Full => {}
                        PanelCutawayMode::Drop => {
                            // No placement; suppression below
                            // still airs the coarse column so
                            // the panel drops with its run.
                            suppress.push((x, y, level, panel_ground));
                            continue;
                        }
                        PanelCutawayMode::Stub => {
                            // Stub height: 20 fine voxels above
                            // the slab (the wall stub is one
                            // coarse block; the panel stub
                            // rises half a block past the slab
                            // top so it reads as a chopped
                            // panel, not floor). A wall plate
                            // mounted at y18 (Panel A readers /
                            // intercom) is essentially ABOVE
                            // the stub: clipping would leave a
                            // 2-voxel strip floating on the
                            // stub top, so it chops away with
                            // its wall (no placement, coarse
                            // column still aired below).
                            // Floor-standing cabinets / pulley /
                            // elevator truncate to the stub.
                            const STUB_H: u32 = 20;
                            let (mw, mh, md) = (
                                model.size[0],
                                model.size[1],
                                model.size[2],
                            );
                            let lowest = (0..mh).find(|&yy| {
                                model.voxels[(yy * md * mw) as usize
                                    ..((yy + 1) * md * mw) as usize]
                                    .iter()
                                    .any(|&v| v != materials::PropModelData::EMPTY)
                            });
                            if lowest.map_or(true, |lo| lo + 2 >= STUB_H) {
                                suppress.push((x, y, level, panel_ground));
                                continue;
                            }
                            furn_id = *stub_id.get_or_insert_with(|| {
                                let mut stub = model.clone();
                                // Voxels are y-major, so
                                // truncating keeps y < 20.
                                let h = stub.size[1].min(STUB_H);
                                stub.voxels.truncate(
                                    (stub.size[0] * h * stub.size[2]) as usize,
                                );
                                stub.size[1] = h;
                                let sid = next_id;
                                next_id += 1;
                                out.models.push((sid, stub));
                                sid
                            });
                        }
                    }
                }
                turns
            } else {
                0
            };
            out.placements.push(FurniturePlacement {
                x,
                y,
                level: level as u32,
                furn_id,
                quarter_turns,
            });
            // The water cube keeps its own slab (the band
            // under the model reads as more water), as do
            // B11 skylight/catwalk; panels dress theirs
            // as ground.
            suppress.push((x, y, level, if keep_slab { None } else { panel_ground }));
        }
    }
    // Code-3 ground placements: no suppression here — the
    // ground stamper airs the coarse column itself after
    // checking the slab survived the visibility mask /
    // cutaway (stamp_wire_ground), so a masked tile keeps
    // its hole instead of gaining a floating floor model.
    for (name, tiles) in &ground {
        let model = table
            .get(name)
            .and_then(|m| m.model.clone())
            .expect("ground group resolved to a model above");
        let id = next_id;
        next_id += 1;
        out.models.push((id, model));
        for &(x, y, level) in tiles {
            out.ground_placements.push(FurniturePlacement {
                x,
                y,
                level: level as u32,
                furn_id: id,
                quarter_turns: 0,
            });
        }
    }
    for (x, y, level, slab) in suppress {
        for b in 0..per {
            if b == 0 {
                if let Some(block) = slab {
                    map.set_global_block(x, y, level * per, block);
                }
            } else {
                map.set_global_block(x, y, level * per + b, mesher::block::Block::AIR);
            }
        }
    }
    Ok((out, lod_stats))
}

/// The prop-colour scene for a wire world's fine stamping:
/// the furniture scene's models plus the tree, shrub and
/// stair scenes' models, so `prep_prop_spec`'s colour set
/// covers all four (its placements are never read — the
/// scenes stamp through different seaters). Without
/// trees/shrubs/stairs this is exactly the furniture scene.
pub(crate) fn wire_color_scene(
    furniture: Option<&crate::frame::PropScene>,
    trees: Option<&crate::frame::PropScene>,
    shrubs: Option<&crate::frame::PropScene>,
    stairs: Option<&crate::frame::PropScene>,
) -> crate::frame::PropScene {
    let mut out = furniture.cloned().unwrap_or(crate::frame::PropScene {
        models: Vec::new(),
        placements: Vec::new(),
        ground_placements: Vec::new(),
    });
    if let Some(t) = trees {
        out.models.extend(t.models.iter().cloned());
    }
    if let Some(s) = shrubs {
        out.models.extend(s.models.iter().cloned());
    }
    if let Some(s) = stairs {
        out.models.extend(s.models.iter().cloned());
    }
    out
}

/// Which wire standing-terrain scene is being seated, and
/// therefore how: trees and shrubs stand on their tile's
/// floor slab with the slab dressed as ground; stairs span
/// their whole level and keep their own slab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WireStandingKind {
    /// Slab-top seating + treetop roof slab cleared.
    Tree,
    /// Slab-top seating, no roof slab.
    Shrub,
    /// Level-base seating for the full-storey stepped
    /// model (`stamp_level_standing`), slab kept as the
    /// stair material (no ground replacement).
    Stairs,
}

/// Stamp a wire world's tree, shrub or stair models into
/// `layer` (built by the furniture stamper over the same
/// `map`). Trees/shrubs stand on their tiles' floor SLAB
/// via `snapshot_world::stamp_slab_top_standing`, with each
/// modelled tile's coarse column replaced by the scene's own
/// grass block (the first `t_grass` block in the map, copied
/// verbatim — colour and texture layers travel with it), so
/// the model stands on the same surface the surrounding
/// ground presents. Stairs seat via
/// `snapshot_world::stamp_level_standing` with no ground
/// replacement: the stepped model spans its level and the
/// slab keeps the stair material. The stamper itself skips
/// tiles the cutaway/mask aired. For the tree scene, each
/// seated tree's treetop roof slab above it is cleared
/// (`WireScene::tree_roof_ids` — the model is the canopy;
/// the slab has no material and rendered as a flat green
/// cube). Errors: a model exceeding its tile.
#[cfg(test)]
pub(crate) fn stamp_wire_standing_into(
    map: &mut mesher::chunk::ChunkMap,
    layer: &mut mesher::fine::FineLayer,
    wire: &crate::wire::WireScene,
    scene: &crate::frame::PropScene,
    prep: &PropPrep,
    scale: mesher::scale::WorldScale,
    kind: WireStandingKind,
) -> Result<(), String> {
    stamp_wire_standing_into_bounded(map, layer, wire, scene, prep, scale, kind, None)
}

/// Phase 5: `bound` = FP player tile (see stamp_props_into_bounded).
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_wire_standing_into_bounded(
    map: &mut mesher::chunk::ChunkMap,
    layer: &mut mesher::fine::FineLayer,
    wire: &crate::wire::WireScene,
    scene: &crate::frame::PropScene,
    prep: &PropPrep,
    scale: mesher::scale::WorldScale,
    kind: WireStandingKind,
    bound: Option<[i32; 3]>,
) -> Result<(), String> {
    let bounded_placements: Vec<crate::snapshot_world::FurniturePlacement>;
    let placements: &[crate::snapshot_world::FurniturePlacement] = match bound {
        Some(player) => {
            bounded_placements = scene
                .placements
                .iter()
                .copied()
                .filter(|p| crate::scene_policy::within_fp_build_radius(player, p.x, p.y))
                .collect();
            &bounded_placements
        }
        None => &scene.placements,
    };
    // Ground replacement for the modelled tile's slab:
    // grass preferred (the surface trees/shrubs stand on
    // outdoors), then dirt/floor so a grass-less scene
    // (shrub_walk is all t_floor) still suppresses the
    // coarse column instead of occluding the model.
    let grass_block = wire.material_ids.as_ref().and_then(|ids| {
        let grass_id = ["t_grass", "t_dirt", "t_floor"]
            .iter()
            .find_map(|want| {
                ids.iter()
                    .find(|(_, s)| s.as_str() == *want)
                    .map(|(id, _)| *id)
            })?;
        for chunk in map.chunks.values() {
            let size = chunk.grid.size;
            for bz in 0..size[2] as i32 {
                for by in 0..size[1] as i32 {
                    for bx in 0..size[0] as i32 {
                        let b = chunk.grid.get(bx, by, bz);
                        if b.id == grass_id && !b.is_air() {
                            return Some(b);
                        }
                    }
                }
            }
        }
        None
    });
    let block_fn =
        crate::snapshot_world::prop_block_for(&prep.colors, prep.base_id, prep.first_layer);
    let adapters: Vec<(u32, crate::snapshot_world::PropModelCells<'_>)> = scene
        .models
        .iter()
        .map(|(id, model)| {
            (
                *id,
                crate::snapshot_world::PropModelCells::new(model, &block_fn),
            )
        })
        .collect();
    let resolve = |id: u32| -> Option<&dyn mesher::fine::ModelCells> {
        adapters
            .iter()
            .find(|(fid, _)| *fid == id)
            .map(|(_, a)| a as &dyn mesher::fine::ModelCells)
    };
    // The placements carrying a model: exactly these trees
    // get their treetop roof slab cleared below. A placement
    // the stamper skips (tile aired by the cutaway/mask)
    // clears too — its tile is hidden, so the slab would
    // otherwise float as a green cube over the hole (the
    // city oblique's edge dots, 2026-12-08). A tree with no
    // model has no placement and keeps its slab as the
    // fallback canopy.
    let modelled: Vec<(i32, i32, u32)> = placements
        .iter()
        .filter(|p| resolve(p.furn_id).is_some())
        .map(|p| (p.x, p.y, p.level))
        .collect();
    match kind {
        WireStandingKind::Tree | WireStandingKind::Shrub => {
            crate::snapshot_world::stamp_slab_top_standing(
                map,
                layer,
                placements,
                scale,
                &resolve,
                grass_block,
            )
        }
        WireStandingKind::Stairs => crate::snapshot_world::stamp_level_standing(
            map,
            layer,
            placements,
            scale,
            &resolve,
            None,
        ),
    }
    .map_err(|e| format!("wire standing-model stamp: {e}"))?;
    // Clear each seated tree's treetop roof slab (see
    // `WireScene::tree_roof_ids`): the column builder stamps
    // the tree def's `roof_result` (`t_treetop` and kin) as a
    // one-block slab at the base of the level above, the pack
    // has no material for it (Ultica defines no treetop
    // sprite), and it rendered as a flat palette-colour cube
    // hiding the fine model's canopy top (2026-12-08). The
    // model IS the canopy. Guarded by id: only a block whose
    // id is a tree roof id is cleared, never a real roof.
    if kind == WireStandingKind::Tree && !wire.tree_roof_ids.is_empty() {
        let per = scale.blocks_per_z_level.max(1);
        let slab = scale.floor_slab_blocks.min(per).max(1) as i32;
        for (x, y, level) in modelled {
            let base = scale.level_base_block(level + 1) as i32;
            for bz in base..base + slab {
                if wire.tree_roof_ids.contains(&map.block_at(x, y, bz).id) {
                    map.set_global_block(x, y, bz, mesher::block::Block::AIR);
                }
            }
        }
    }
    Ok(())
}

/// Phase 8 wiring: stamp a vehicle scene's models into a
/// filtered map (their exported absolute part positions,
/// verbatim — `vehicles::stamp_vehicle`). Returns how many
/// models were stamped and how many tiles they occupy. Tiles
/// outside the map's chunks render nothing (the stamp's own
/// contract).
pub fn stamp_vehicles(
    map: &mut mesher::chunk::ChunkMap,
    scene: &crate::frame::VehicleScene,
) -> (usize, usize) {
    stamp_vehicles_mapped(map, scene, None)
}

/// [`stamp_vehicles`] with per-vpart material block ids from
/// [`vehicle_materials`]: each tile's displayed parts stamp with
/// their material's block id, so the texture passes (raster
/// `stamp_tex_layers`, RT material ids) shade them with the
/// vpart's sprite. With `mats: None` — or a part the materials
/// didn't resolve — the block id is the flat
/// `vehicles::VEHICLE_BLOCK_ID`, exactly the pre-materials path.
pub fn stamp_vehicles_mapped(
    map: &mut mesher::chunk::ChunkMap,
    scene: &crate::frame::VehicleScene,
    mats: Option<&VehicleMaterials>,
) -> (usize, usize) {
    let mut tiles = 0usize;
    for model in &scene.models {
        let (occupied, _dirtied) = match mats {
            Some(m) => vehicles::stamp_vehicle_mapped(map, model, world::HOUSE_MIN_GAME_Z, &|p| {
                m.block_for(p)
            }),
            None => vehicles::stamp_vehicle(map, model, world::HOUSE_MIN_GAME_Z),
        };
        tiles += occupied.len();
    }
    (scene.models.len(), tiles)
}

/// [`stamp_vehicles`] skipping the given absolute tiles
/// (Stage-G covered tiles — see [`vehicle_fine_scene`]).
pub fn stamp_vehicles_except(
    map: &mut mesher::chunk::ChunkMap,
    scene: &crate::frame::VehicleScene,
    except: &std::collections::HashSet<[i32; 3]>,
) -> (usize, usize) {
    stamp_vehicles_except_mapped(map, scene, except, None)
}

/// [`stamp_vehicles_except`] with per-vpart material ids
/// for the tiles that stay coarse (a vehicle that did not
/// compose fine keeps its textured stamp; covered tiles
/// render only as the fine model).
pub fn stamp_vehicles_except_mapped(
    map: &mut mesher::chunk::ChunkMap,
    scene: &crate::frame::VehicleScene,
    except: &std::collections::HashSet<[i32; 3]>,
    mats: Option<&VehicleMaterials>,
) -> (usize, usize) {
    let except_bt: std::collections::BTreeSet<[i32; 3]> = except.iter().copied().collect();
    let mut tiles = 0usize;
    for model in &scene.models {
        let (occupied, _dirtied) = vehicles::stamp_vehicle_mapped_except(
            map,
            model,
            world::HOUSE_MIN_GAME_Z,
            &|p| mats.map_or(vehicles::VEHICLE_BLOCK_ID, |m| m.block_for(p)),
            &except_bt,
        );
        tiles += occupied.len();
    }
    (scene.models.len(), tiles)
}

/// First model id of the Stage-G vehicle prop allocation.
/// Above every game def id and the vehicle material range;
/// these ids key prop models inside a merged prop scene
/// only, they never stamp coarse blocks.
pub const VEHICLE_PROP_ID_BASE: u32 = 1_000_000;

/// The vehicle's world rotation in stamper quarter turns,
/// derived from the exported positions themselves (the
/// vehicles crate's rule: positions are never recomputed
/// from facing + mounts — this reads the rotation the game
/// already applied, off the part with the longest mount
/// delta from the pivot part). One turn maps (a, b) to
/// (-b, a), the fine stamper's own mapping. Diagonal
/// facings take the least-wrong turn.
fn vehicle_quarter_turns(model: &vehicles::VehicleModel) -> u8 {
    let pivot = model
        .parts
        .iter()
        .min_by_key(|p| p.key.mount[0] * p.key.mount[0] + p.key.mount[1] * p.key.mount[1]);
    let Some(pivot) = pivot else { return 0 };
    let pm = [pivot.key.mount[0], pivot.key.mount[1]];
    let mut best: Option<([i32; 2], [i32; 2])> = None;
    for p in &model.parts {
        let v = [p.key.mount[0] - pm[0], p.key.mount[1] - pm[1]];
        if v == [0, 0] {
            continue;
        }
        let w = [p.abs_pos[0] - pivot.abs_pos[0], p.abs_pos[1] - pivot.abs_pos[1]];
        let score = v[0] * v[0] + v[1] * v[1];
        if best.is_none_or(|(bv, _)| score > bv[0] * bv[0] + bv[1] * bv[1]) {
            best = Some((v, w));
        }
    }
    let Some((v, w)) = best else { return 0 };
    let rot = |[a, b]: [i32; 2]| [-b, a];
    let (mut cur, mut best_t, mut best_dot) = (v, 0u8, i64::MIN);
    for t in 0..4u8 {
        if cur == w {
            return t;
        }
        let dot = (cur[0] * w[0] + cur[1] * w[1]) as i64;
        if dot > best_dot {
            best_dot = dot;
            best_t = t;
        }
        cur = rot(cur);
    }
    best_t
}

/// Convert a voxelizer prop model to the engine's sparse
/// palette form (first-seen colour order).
fn prop_model_data(model: &voxelizer::PropModel) -> materials::PropModelData {
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut emissive_palette: Vec<u8> = Vec::new();
    let mut voxels = Vec::with_capacity(model.voxels.len());
    for (vi, v) in model.voxels.iter().enumerate() {
        match v {
            Some(c) => {
                let rgb = [c[0], c[1], c[2]];
                let code = model.emissive.get(vi).copied().unwrap_or(0);
                let idx = match palette.iter().enumerate().position(|(i, p)| {
                    *p == rgb && emissive_palette.get(i).copied().unwrap_or(0) == code
                }) {
                    Some(i) => i as u16,
                    None => {
                        palette.push(rgb);
                        emissive_palette.push(code);
                        (palette.len() - 1) as u16
                    }
                };
                voxels.push(idx);
            }
            None => voxels.push(materials::PropModelData::EMPTY),
        }
    }
    materials::PropModelData {
        size: model.size,
        palette,
        emissive_palette,
        voxels,
    }
}

/// Absolute tile for one composed model, and whether it
/// is an exact mount (covered). A composed tile with no
/// mount is either a height overflow (bus roof / military
/// rotor past the 3.0 m z-level, keyed one level up) or
/// a horizontal overhang (rotor blades past the
/// fuselage, a wheel-disc tip past the front tile —
/// Joey 2026-12-08 heli rotor assets, docs
/// vehicle-stage-g.md §16): place it by the vehicle
/// transform — a reference mount's absolute tile plus
/// the tile delta rotated by the same quarter turns the
/// model itself gets (one turn maps (a, b) to (-b, a),
/// vehicle_quarter_turns' mapping; diagonal facings take
/// the same least-wrong turn). Dropping such models
/// truncated the rotor blades to the footprint.
fn composed_tile_abs(
    mount_abs: &std::collections::HashMap<[i32; 3], [i32; 3]>,
    turns: u8,
    tile: (i32, i32, i32),
) -> Option<([i32; 3], bool)> {
    let (lx, ly, lz) = tile;
    if let Some(abs) = mount_abs.get(&[lx, ly, lz]) {
        return Some((*abs, true));
    }
    // Deterministic reference: the smallest mount key.
    let (ref_mount, ref_abs) = mount_abs.iter().min_by_key(|(m, _)| **m)?;
    let (mut dx, mut dy) = (lx - ref_mount[0], ly - ref_mount[1]);
    for _ in 0..turns {
        (dx, dy) = (-dy, dx);
    }
    Some((
        [ref_abs[0] + dx, ref_abs[1] + dy, ref_abs[2] + (lz - ref_mount[2])],
        false,
    ))
}

/// Stage-G (docs/vehicle-stage-g.md §5 S3): compose a
/// vehicle scene's fine models into a prop scene, plus the
/// absolute tiles they cover (whose coarse stamps the
/// caller suppresses). Sprites resolve through the tileset
/// dir's material table — a material's top-layer image, the
/// same image the coarse textured path samples.
///
/// Returns `None` when nothing composes (no vpart names, no
/// constructed tile): the caller then keeps today's
/// coarse-only rendering exactly.
///
/// Per-tile fallback (2026-12-08, turret-wire lane): a part
/// with no vpart name no longer nukes the whole vehicle to
/// coarse. It enters the layout as an unnamed placeholder
/// (empty base id — no sprite, composes nothing, but its
/// tile/roof flag still count for the composer's zones and
/// height class), its tile's composed model is dropped and
/// the tile is not covered, so that tile alone keeps its
/// coarse stamp and no part renders both ways. Every other
/// tile composes fine and is covered as before.
/// Mark a composed vehicle tile model's depicted
/// headlight lens band dormant-source (emissive code
/// 3): the front surface (max model x — vehicle frame
/// +x is forward, where the headlights are), an ellipse
/// in the beltline height band (fine rows 18..=25 of 96
/// ≈ 0.56–0.78 m) and centre depth third — rounded, so
/// the lit lens does not read as a pasted rectangle.
/// Assistant-default band, Joey's
/// call; the recolour itself is emitter-gated, so a
/// car with lights off shows ordinary paint.
fn mark_headlight_lens(model: &mut voxelizer::PropModel) {
    let [w, h, d] = model.size;
    let front = (0..w)
        .rev()
        .find(|&x| {
            (0..h).any(|y| (0..d).any(|z| model.get(x, y, z).is_some()))
        });
    let Some(front) = front else { return };
    for x in front.saturating_sub(1)..=front {
        for y in 18..=25.min(h.saturating_sub(1)) {
            for z in 11..=21.min(d.saturating_sub(1)) {
                let dy = (y as f32 - 21.5) / 4.0;
                let dz = (z as f32 - 16.0) / 5.5;
                if dy * dy + dz * dz <= 1.0 && model.get(x, y, z).is_some() {
                    model.set_emissive(x, y, z, 3);
                }
            }
        }
    }
}

pub fn vehicle_fine_scene(
    scene: &crate::frame::VehicleScene,
    dir: &Path,
) -> Result<
    Option<(
        crate::frame::PropScene,
        std::collections::HashSet<[i32; 3]>,
    )>,
    String,
> {
    if scene.vpart_names.is_empty() {
        return Ok(None);
    }
    let table = materials::MaterialTable::load_cached(dir).map_err(|e| format!("materials: {e}"))?;
    let cache: std::cell::RefCell<
        std::collections::HashMap<String, Option<image::RgbaImage>>,
    > = Default::default();
    let resolver = |id: &str| -> Option<image::RgbaImage> {
        if let Some(hit) = cache.borrow().get(id) {
            return hit.clone();
        }
        let img = table.get(id).and_then(|mat| {
            image::open(dir.join(format!("blocks/layer_{:04}.png", mat.sprite_layer)))
                .ok()
                .map(|i| i.to_rgba8())
        });
        cache.borrow_mut().insert(id.to_string(), img.clone());
        img
    };
    let mut out = crate::frame::PropScene {
        models: Vec::new(),
        placements: Vec::new(),
        ground_placements: Vec::new(),
    };
    let mut covered: std::collections::HashSet<[i32; 3]> = Default::default();
    let mut next_id = VEHICLE_PROP_ID_BASE;
    for model in &scene.models {
        // Mounts carrying an unnamed part: those tiles stay
        // coarse (per-tile fallback, fn doc).
        let unnamed_mounts: std::collections::HashSet<[i32; 3]> = model
            .parts
            .iter()
            .filter(|p| !scene.vpart_names.contains_key(&p.key.vpart))
            .map(|p| p.key.mount)
            .collect();
        let mut layout = voxelizer::vehicle::VehicleLayout::default();
        let mut mount_abs: std::collections::HashMap<[i32; 3], [i32; 3]> = Default::default();
        for p in &model.parts {
            mount_abs.entry(p.key.mount).or_insert(p.abs_pos);
            layout
                .tiles
                .entry((p.key.mount[0], p.key.mount[1], p.key.mount[2]))
                .or_default()
                .push(voxelizer::vehicle::PartSpot {
                    // Unnamed part: empty base placeholder —
                    // resolves no sprite, composes nothing.
                    base: scene
                        .vpart_names
                        .get(&p.key.vpart)
                        .cloned()
                        .unwrap_or_default(),
                    roof: p.roof,
                    open: p.open,
                    broken: p.broken,
                    hp_frac: p.hp_frac,
                });
        }
        // Depicted headlight lens voxels (Joey 2026-12-26):
        // tiles carrying a headlight-class part get their
        // front-face lens band marked dormant-source
        // (emissive code 3) on the composed model, so the
        // lens itself glows when lights_on declares the
        // emitter — no overlay square beside the car.
        let light_tiles: std::collections::HashSet<(i32, i32, i32)> = layout
            .tiles
            .iter()
            .filter(|(_, spots)| {
                spots.iter().any(|p| {
                    !p.broken
                        && (p.base.contains("headlight")
                            || p.base.contains("floodlight")
                            || p.base.contains("searchlight"))
                })
            })
            .map(|(tile, _)| *tile)
            .collect();
        let composed = voxelizer::vehicle::compose_vehicle(&layout, &resolver);
        if composed.is_empty() {
            continue;
        }
        let turns = vehicle_quarter_turns(model);
        for ((lx, ly, lz), mut pmodel) in composed {
            if light_tiles.contains(&(lx, ly, lz)) {
                mark_headlight_lens(&mut pmodel);
            }
            // Per-tile fallback: a tile with an unnamed part
            // keeps its coarse stamp — drop its fine model
            // (and its height-overflow model, keyed one
            // level above the mount) so nothing renders
            // both ways.
            if unnamed_mounts.contains(&[lx, ly, lz])
                || (!mount_abs.contains_key(&[lx, ly, lz])
                    && unnamed_mounts.contains(&[lx, ly, lz - 1]))
            {
                continue;
            }
            // Only exact mounts count as covered — an
            // overhang/overflow model must not suppress
            // a coarse stamp on a tile the vehicle does
            // not occupy.
            let Some((abs, exact)) = composed_tile_abs(&mount_abs, turns, (lx, ly, lz)) else {
                continue;
            };
            let level = abs[2] - world::HOUSE_MIN_GAME_Z;
            if level < 0 {
                continue;
            }
            let id = next_id;
            next_id += 1;
            out.models.push((id, prop_model_data(&pmodel)));
            out.placements.push(crate::snapshot_world::FurniturePlacement {
                x: abs[0],
                y: abs[1],
                level: level as u32,
                furn_id: id,
                quarter_turns: turns,
            });
            if exact {
                covered.insert(abs);
            }
        }
    }
    if out.models.is_empty() {
        return Ok(None);
    }
    Ok(Some((out, covered)))
}

/// Concatenate two prop scenes (ids are the caller's to
/// keep disjoint).
pub(crate) fn merge_prop_scenes(
    a: &crate::frame::PropScene,
    b: &crate::frame::PropScene,
) -> crate::frame::PropScene {
    crate::frame::PropScene {
        models: a.models.iter().cloned().chain(b.models.iter().cloned()).collect(),
        placements: a
            .placements
            .iter()
            .copied()
            .chain(b.placements.iter().copied())
            .collect(),
        ground_placements: a
            .ground_placements
            .iter()
            .copied()
            .chain(b.ground_placements.iter().copied())
            .collect(),
    }
}

/// First block id of the vehicle-material allocation range.
/// Above every fake tile id, the fixture prop ids, the flat
/// vehicle id (1000) and the prop synthetic range's working
/// base; the multitile/shore/blend variant allocators take
/// `max_id + 1` over the world, so they ride above these.
pub const VEHICLE_MATERIAL_ID_BASE: u32 = 40_000;

/// A vehicle scene's resolved vpart materials: which block id
/// each (vpart, state) stamps with, and the texture-spec inputs
/// (base id map + state-variant assignments) that give those ids
/// their sprite layers. Built once per scene + texture table by
/// [`vehicle_materials`]; empty when the scene carries no vpart
/// names or no name resolves — the scene then renders flat.
#[derive(Debug, Default, Clone)]
pub struct VehicleMaterials {
    /// (vpart wire id, variant id, open, broken) ->
    /// allocated block id. The plain entry is keyed
    /// (vpart, variant, false, false); a state entry
    /// exists only when the part's material actually carries
    /// that state's subtile picture.
    block_for_key: std::collections::HashMap<(u32, String, bool, bool), u32>,
    /// Allocated base block id -> voxelizer material string id,
    /// merged into the spec builder's id map.
    pub id_map: std::collections::HashMap<u32, String>,
    /// State-variant entries for the spec builder (virtual id =
    /// the state allocation, base id = the vpart's plain one).
    pub state_assignments: Vec<textures::StateVariantAssignment>,
}

impl VehicleMaterials {
    /// The block id a part stamps with: its state allocation
    /// when one exists (open wins over broken, the game's
    /// ternary), else its vpart's plain allocation, else the
    /// flat vehicle id.
    pub fn block_for(&self, part: &vehicles::PartModel) -> u32 {
        let vpart = part.key.vpart;
        if part.open || part.broken {
            if let Some(&id) = self.block_for_key.get(&(
                vpart,
                part.variant.clone(),
                part.open,
                part.broken,
            )) {
                return id;
            }
        }
        self.block_for_key
            .get(&(vpart, part.variant.clone(), false, false))
            .copied()
            .unwrap_or(vehicles::VEHICLE_BLOCK_ID)
    }

    /// True when nothing resolved (the scene renders flat).
    pub fn is_empty(&self) -> bool {
        self.id_map.is_empty()
    }
}

/// Resolve a vehicle scene's vparts to voxelizer materials.
///
/// The tileset names a vpart's sprite `vp_<base id>` (the game's
/// own lookup), and a cosmetic variant's sprite
/// `vp_<base id>_<variant>` (shape slice: the wire now
/// carries variant, so `vp_frame_vertical_2` and kin
/// resolve); a few parts also exist unprefixed in the
/// voxelizer output, so the candidates are tried in that
/// order, variant sprite first, base sprite fallback —
/// a variant with no distinct sprite keeps the base look
/// (declared, not faked).
///
/// Allocation is deterministic: distinct vparts in ascending
/// wire-id order take consecutive block ids from
/// [`VEHICLE_MATERIAL_ID_BASE`], each followed by its state
/// allocations (open, then broken) when the material carries
/// that state's subtile.
pub fn vehicle_materials(
    scene: &crate::frame::VehicleScene,
    table: &materials::MaterialTable,
) -> VehicleMaterials {
    let mut vparts: Vec<(u32, String)> = scene
        .models
        .iter()
        .flat_map(|m| {
            m.parts
                .iter()
                .map(|p| (p.key.vpart, p.variant.clone()))
        })
        .collect();
    vparts.sort();
    vparts.dedup();
    // Which states each (vpart, variant) actually appears in.
    let mut states: std::collections::HashMap<(u32, String), (bool, bool)> =
        Default::default();
    for m in &scene.models {
        for p in &m.parts {
            let e = states
                .entry((p.key.vpart, p.variant.clone()))
                .or_insert((false, false));
            e.0 |= p.open;
            e.1 |= p.broken;
        }
    }
    let mut out = VehicleMaterials::default();
    let mut next = VEHICLE_MATERIAL_ID_BASE;
    for (vpart, variant) in vparts {
        let Some(name) = scene.vpart_names.get(&vpart) else {
            continue;
        };
        // Roof parts never take their own sprite on the
        // coarse path: vp_roof is solid blue and vp_hdroof
        // solid mustard (180,156,24) for every vehicle in
        // the tileset — a convention, not paint (Joey's
        // orange armored roof, 2026-12-08). The coarse roof
        // wears the body panel material instead: hd board
        // art for an hdroof, halfboard/door art for a roof.
        let mut candidates: Vec<String> = match name.as_str() {
            "hdroof" => vec![
                "vp_hdboard_horizontal".to_string(),
                "vp_hdhalfboard_horizontal".to_string(),
                format!("vp_{name}"),
            ],
            "roof" => vec![
                "vp_halfboard_horizontal".to_string(),
                "vp_door".to_string(),
                format!("vp_{name}"),
            ],
            // Turret parts: the tileset keys the CROWS art
            // by the gun's mounted/vp id, never vp_turret_*
            // (composer resolve_part_sprite has the same
            // order); turret_generic is the fallback art.
            _ if name.starts_with("turret_")
                && name != "turret_generic"
                && name != "turret_mount" =>
            {
                let gun = &name["turret_".len()..];
                vec![
                    format!("vp_{name}"),
                    format!("vp_mounted_{gun}"),
                    format!("vp_{gun}"),
                    "turret_generic".to_string(),
                ]
            }
            _ => vec![format!("vp_{name}"), name.clone()],
        };
        // Variant sprite first (tileset ids are lowercase;
        // variant ids like vertical_T lower to vertical_t).
        if !variant.is_empty() {
            candidates.insert(
                0,
                format!("vp_{name}_{}", variant.to_lowercase()),
            );
        }
        let mat_id = candidates
            .into_iter()
            .find(|cand| table.get(cand).is_some());
        let Some(mat_id) = mat_id else {
            continue;
        };
        let base_id = next;
        next += 1;
        out.block_for_key
            .insert((vpart, variant.clone(), false, false), base_id);
        out.id_map.insert(base_id, mat_id.clone());
        let mat = table.get(&mat_id).expect("resolved above");
        let (has_open, has_broken) = states
            .get(&(vpart, variant.clone()))
            .copied()
            .unwrap_or((false, false));
        for (open, broken) in [(true, false), (false, true)] {
            if (open && !has_open) || (broken && !has_broken) {
                continue;
            }
            let Some(subtile) = mesher::connect::state_subtile(open, broken) else {
                continue;
            };
            if !mat.subtile_layers.contains_key(subtile) {
                continue;
            }
            let vid = next;
            next += 1;
            out.block_for_key
                .insert((vpart, variant.clone(), open, broken), vid);
            out.state_assignments.push(textures::StateVariantAssignment {
                base_id,
                virtual_id: vid,
                open,
                broken,
            });
        }
    }
    out
}


/// Raster twin of the RT FP unseen fill (`rt::stamp_fp_unseen`,
/// plan Phase 1 items 2-3; fp-review fix 3): stamp plain black
/// coarse blocks over Hidden tiles — storey height at the
/// player's z, one floor slab below, nothing above — bounded
/// by the Phase 5 build radius. Call AFTER the visibility
/// mask (which dropped the tiles' real contents) and before
/// meshing, so the volume occludes geometry and billboards
/// behind it exactly as the RT volume occludes rays. The
/// block id is the RT fill's sentinel (`u32::MAX`): no
/// texture-spec entry, no material, colour black — the bake
/// also presents Hidden as black, so lit and unlit routes
/// agree. Orbit: no-op.
pub(crate) fn stamp_fp_unseen_raster(
    map: &mut mesher::chunk::ChunkMap,
    lit: &crate::frame::LightingScene,
    policy: crate::scene_policy::ScenePolicy,
) {
    let Some(player) = policy.player_tile() else {
        return;
    };
    let per = map.scale.blocks_per_z_level.max(1) as i32;
    let black = mesher::block::Block {
        id: u32::MAX,
        color: [0.0, 0.0, 0.0, 1.0],
        pass: mesher::block::Pass::Opaque,
        tex_layers: None,
    };
    for (tile, t) in lit.grid.iter_tiles() {
        if t.visibility() != lighting::Visibility::Hidden {
            continue;
        }
        if !crate::scene_policy::within_fp_build_radius(player, tile[0], tile[1]) {
            continue;
        }
        let height = if tile[2] == player[2] {
            per
        } else if tile[2] == player[2] - 1 {
            1
        } else {
            continue;
        };
        let base = (tile[2] - lit.min_game_z) * per;
        // The RT fill creates cells wherever the grid says
        // Hidden; a raster chunk the filtered map never
        // stored (all-air column) must not skip the fill.
        let levels = map
            .chunks
            .values()
            .next()
            .map(|c| c.levels)
            .unwrap_or(3);
        map.add_chunk(
            mesher::chunk::ChunkMap::chunk_coord_of(tile[0], tile[1]),
            levels,
        );
        for bz in base..base + height {
            map.set_global_block(tile[0], tile[1], bz, black);
        }
    }
}

/// Raster twin of `rt::remove_own_tile_fine` (Phase 1 item 5):
/// drop the fine volumes on the player's own tile at the
/// player's level, so a bed/seat/stair the camera stands in
/// does not fill the screen. Post-stamp removal, like RT: the
/// coarse tile the model suppressed stays suppressed. Other
/// levels' volumes on the tile survive. Orbit: no-op.
pub(crate) fn remove_own_tile_fine_raster(
    map: &mut mesher::chunk::ChunkMap,
    layer: &mut FineLayer,
    min_game_z: i32,
    policy: crate::scene_policy::ScenePolicy,
) {
    let Some(player) = policy.player_tile() else {
        return;
    };
    let per = map.scale.blocks_per_z_level.max(1) as i32;
    let level = player[2] - min_game_z;
    let z_lo = level * per * FINE;
    let z_hi = (level + 1) * per * FINE;
    if layer.remove_tile_in_z_range((player[0], player[1]), z_lo, z_hi) > 0 {
        map.refresh_fine_flags(layer);
    }
}

/// Phase 5 build bound, coarse half (raster twin of the RT
/// `subset_box` prune): air every coarse block beyond
/// `FP_BUILD_RADIUS_TILES` of the player tile, so a city
/// wire world meshes the same bounded disc the RT build
/// traces. Fine placements are bounded at stamp time
/// (`stamp_props_into_bounded` and kin). Orbit: no-op.
pub(crate) fn prune_beyond_fp_radius(
    map: &mut mesher::chunk::ChunkMap,
    policy: crate::scene_policy::ScenePolicy,
) {
    let Some(player) = policy.player_tile() else {
        return;
    };
    for chunk in map.chunks.values_mut() {
        let origin = chunk.origin();
        let size = chunk.grid.size;
        for y in 0..size[1] {
            for x in 0..size[0] {
                let tile = [origin[0] + x as i32, origin[1] + y as i32];
                if crate::scene_policy::within_fp_build_radius(player, tile[0], tile[1]) {
                    continue;
                }
                for z in 0..size[2] {
                    if !chunk.grid.get(x as i32, y as i32, z as i32).is_air() {
                        chunk.grid.set(x, y, z, mesher::block::Block::AIR);
                    }
                }
                chunk.dirty = true;
            }
        }
    }
}


/// The frame path's fixture dispatch under a scene policy
/// (fp-review fix 3): lit/unlit x house/sample x props/
/// no-props, exactly the arms `frame.rs` used to select
/// inline, with the policy threaded to the preparation so
/// FP raster applies the RT scene rules (ceiling exemption,
/// unseen fill, own-tile omission, build radius). Orbit
/// policy is the pre-fix dispatch verbatim. Level selection
/// and cut gating are the caller's (`ScenePolicy::
/// visible_levels`); fixture maps have no roof/wall cuts.
#[allow(clippy::too_many_arguments)]
pub fn prepare_raster_fixture(
    visible_levels: &[i32],
    sample: bool,
    lit: Option<&crate::frame::LightingScene>,
    props: Option<&crate::frame::PropScene>,
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    frustum: Option<&Frustum>,
    source_emitters: &[lighting::Emitter],
    policy: crate::scene_policy::ScenePolicy,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    match (lit, props) {
        (Some(lit), Some(p)) => prepare_raster_lit_fine_v(
            visible_levels,
            textures_dir,
            lit,
            vehicles,
            p,
            sample,
            frustum,
            source_emitters,
            policy,
        ),
        (Some(lit), None) => prepare_raster_lit_v(
            visible_levels,
            textures_dir,
            lit,
            vehicles,
            sample,
            frustum,
            policy,
        ),
        (None, Some(p)) => prepare_raster_fine_v(
            visible_levels,
            textures_dir,
            vehicles,
            p,
            sample,
            frustum,
            source_emitters,
            policy,
        ),
        (None, None) => prepare_raster_v(
            visible_levels,
            textures_dir,
            vehicles,
            sample,
            frustum,
            policy,
        ),
    }
}

/// Prepare the fake house for a raster render at the given
/// visible z-levels. Returns the meshes, their stats, and the
/// texture spec to install on the renderer (`None` = flat).
pub fn prepare_raster_house(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_house_v(visible_levels, textures_dir, None, frustum)
}

/// [`prepare_raster_house`] with a vehicle scene stamped into
/// the world before meshing (Phase 8 wiring).
pub fn prepare_raster_house_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_v(visible_levels, textures_dir, vehicles, false, frustum, crate::scene_policy::ScenePolicy::Orbit)
}

/// The sample scene's form of [`prepare_raster_house_v`]
/// (24x24 yard + house; `world::build_sample_scene`).
pub fn prepare_raster_sample_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_v(visible_levels, textures_dir, vehicles, true, frustum, crate::scene_policy::ScenePolicy::Orbit)
}

/// [`prepare_raster_house_v`] with a Phase 9 prop scene
/// (slice 2): props are stamped into a fine layer over the
/// filtered map and flagged chunks mesh at fine resolution.
/// `None` props = the pre-Phase-9 path, exactly.
pub fn prepare_raster_house_vp(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_house_vpe(
        visible_levels,
        textures_dir,
        vehicles,
        props,
        frustum,
        &[],
    )
}

/// [`prepare_raster_house_vp`] with declared emitters whose
/// depicted source voxels glow. Empty is byte-identical to
/// the wrapper above.
pub fn prepare_raster_house_vpe(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
    source_emitters: &[lighting::Emitter],
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    match props {
        Some(p) => prepare_raster_fine_v(
            visible_levels,
            textures_dir,
            vehicles,
            p,
            false,
            frustum,
            source_emitters,
            crate::scene_policy::ScenePolicy::Orbit,
        ),
        None => prepare_raster_v(visible_levels, textures_dir, vehicles, false, frustum, crate::scene_policy::ScenePolicy::Orbit),
    }
}

/// The sample scene's form of [`prepare_raster_house_vp`].
pub fn prepare_raster_sample_vp(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_sample_vpe(
        visible_levels,
        textures_dir,
        vehicles,
        props,
        frustum,
        &[],
    )
}

/// The sample scene's form of [`prepare_raster_house_vpe`].
pub fn prepare_raster_sample_vpe(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
    source_emitters: &[lighting::Emitter],
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    match props {
        Some(p) => prepare_raster_fine_v(
            visible_levels,
            textures_dir,
            vehicles,
            p,
            true,
            frustum,
            source_emitters,
            crate::scene_policy::ScenePolicy::Orbit,
        ),
        None => prepare_raster_v(visible_levels, textures_dir, vehicles, true, frustum, crate::scene_policy::ScenePolicy::Orbit),
    }
}

/// The prop-stamping form of the unlit raster preparation
/// (Phase 9 slice 2). Order: build the texture spec (extending
/// it with the synthetic prop materials before any coarse
/// tex-layer stamping), filter the map, stamp coarse texture
/// layers, stamp vehicles, then stamp the props into the fine
/// layer and mesh with the fine dispatch.
fn prepare_raster_fine_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: &crate::frame::PropScene,
    sample: bool,
    frustum: Option<&Frustum>,
    source_emitters: &[lighting::Emitter],
    policy: crate::scene_policy::ScenePolicy,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    let scale = mesher::scale::WorldScale::default();
    let build_map = |scale: mesher::scale::WorldScale| {
        if sample {
            world::build_sample_scene(scale)
        } else {
            world::build_fake_house(scale)
        }
    };
    let map = build_map(scale);
    let mut filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
    // Terrain models (trees, fences) join the prop scene
    // before colours/layers are allocated; their tiles
    // are suppressed in the filtered map.
    let extended;
    let props = match textures_dir {
        Some(dir) => {
            extended = extend_prop_scene_with_terrain(&mut filtered, dir, scale, props)?;
            &extended
        }
        None => props,
    };
    // Spec parity with the plain route (D3-A follow-up):
    // the fine route's spec is `textured_spec` — per-mask
    // side splits (brick-face P1) plus the shore + blend
    // assignments — where this route previously built the
    // bare `build_texture_spec` (mask_splits=false, no
    // assignments), so a textured fine capture lost the
    // pond's dirt bank and the multitile mask splits the
    // plain route carries. Assignments are computed over
    // the post-extension map, as in the wire props arm.
    // The vehicle materials ride along in the spec; the
    // Stage-G except-stamp below is unchanged.
    let mut shore_assignments: Vec<crate::shore::ShoreAssignment> = Vec::new();
    let mut blend_assignments: Vec<crate::blend::BlendAssignment> = Vec::new();
    let mut spec_opt = match textures_dir {
        Some(dir) => {
            let (spec, shore, blend, _veh_mats) = textured_spec(dir, &filtered, vehicles)?;
            shore_assignments = shore;
            blend_assignments = blend;
            Some(spec)
        }
        None => None,
    };
    // Stage-G: vehicle fine models join the prop scene;
    // their covered tiles' coarse stamps are suppressed
    // below (vehicle_fine_scene / docs/vehicle-stage-g.md).
    let veh_fine = match (vehicles, textures_dir) {
        (Some(v), Some(dir)) => vehicle_fine_scene(v, dir)?,
        _ => None,
    };
    let combined;
    let props = match &veh_fine {
        Some((vscene, _)) => {
            combined = merge_prop_scenes(props, vscene);
            &combined
        }
        None => props,
    };
    let covered: std::collections::HashSet<[i32; 3]> = match &veh_fine {
        Some((_, c)) => c.clone(),
        None => Default::default(),
    };
    let prep = prep_prop_spec(props, &mut spec_opt);
    if let Some(spec) = &spec_opt {
        // Coarse blocks only: stamped fine blocks already carry
        // their layers from `prop_block_for` at stamp time.
        stamp_tex_layers(&mut filtered, spec);
        stamp_shore_tops(&mut filtered, spec, &shore_assignments);
        stamp_blend_tops(&mut filtered, spec, &blend_assignments);
    }
    if let Some(v) = vehicles {
        stamp_vehicles_except(&mut filtered, v, &covered);
    }
    let mut layer = stamp_props_into_bounded(
        &mut filtered,
        &props.placements,
        props,
        &prep,
        scale,
        policy.player_tile(),
    )?;
    apply_emitter_source_glow(&mut layer, source_emitters);
    // FP rules (fp-review fix 3): own-tile fine omission +
    // Phase 5 coarse bound, the RT build's twins. Unseen
    // fill needs a lighting scene (RT stamps it lit-only
    // too), so the unlit arm has none to stamp.
    remove_own_tile_fine_raster(&mut filtered, &mut layer, world::HOUSE_MIN_GAME_Z, policy);
    prune_beyond_fp_radius(&mut filtered, policy);
    let (mut meshes, stats) = mesh_filtered_fine(&filtered, &layer, frustum, None);
    identity_bake_textured(&mut meshes);
    Ok((meshes, stats, spec_opt))
}

fn prepare_raster_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    vehicles: Option<&crate::frame::VehicleScene>,
    sample: bool,
    frustum: Option<&Frustum>,
    policy: crate::scene_policy::ScenePolicy,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    let build_map = |scale: mesher::scale::WorldScale| {
        if sample {
            world::build_sample_scene(scale)
        } else {
            world::build_fake_house(scale)
        }
    };
    // FP untextured (fp-review fix 3): the orbit arms below
    // mesh the unfiltered map / a dedicated house mesher;
    // FP needs the filtered map so the Phase 5 radius prune
    // applies. Orbit never takes this arm.
    if textures_dir.is_none() && policy.is_first_person() {
        let map = build_map(mesher::scale::WorldScale::default());
        let mut filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
        if let Some(v) = vehicles {
            stamp_vehicles(&mut filtered, v);
        }
        prune_beyond_fp_radius(&mut filtered, policy);
        let (meshes, stats) = mesh_filtered(&filtered, frustum);
        return Ok((meshes, stats, None));
    }
    match textures_dir {
        Some(dir) => {
            let map = build_map(mesher::scale::WorldScale::default());
            let mut filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
            let (spec, shore_assignments, blend_assignments, veh_mats) =
                textured_spec(dir, &filtered, vehicles)?;
            // Vehicles stamp BEFORE the texture pass so their
            // material block ids pick up sprite layers from the
            // spec like every other block.
            if let Some(v) = vehicles {
                stamp_vehicles_mapped(&mut filtered, v, Some(&veh_mats));
            }
            stamp_tex_layers(&mut filtered, &spec);
            stamp_shore_tops(&mut filtered, &spec, &shore_assignments);
            stamp_blend_tops(&mut filtered, &spec, &blend_assignments);
            prune_beyond_fp_radius(&mut filtered, policy);
            let (mut meshes, stats) = mesh_filtered(&filtered, frustum);
            identity_bake_textured(&mut meshes);
            Ok((meshes, stats, Some(spec)))
        }
        None => match vehicles {
            Some(v) => {
                let map = build_map(mesher::scale::WorldScale::default());
                let mut filtered =
                    world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
                stamp_vehicles(&mut filtered, v);
                let (meshes, stats) = mesh_filtered(&filtered, frustum);
                Ok((meshes, stats, None))
            }
            None if sample => {
                let map = build_map(mesher::scale::WorldScale::default());
                let (meshes, stats) =
                    world::mesh_world(&map, world::HOUSE_MIN_GAME_Z, visible_levels, frustum);
                Ok((meshes, stats, None))
            }
            None => {
                let (_map, meshes, stats) = world::mesh_fake_house(visible_levels, frustum);
                Ok((meshes, stats, None))
            }
        },
    }
}

/// Phase 2h.3: the lit form of [`prepare_raster_house`] — the
/// Phase 7 wiring contract (docs/phase7-lighting.md §12, raster
/// half) applied to the fake house:
///
/// 1. The cutaway-filtered map is masked through the shared
///    `lighting::VisibilityMask`: blocks whose tile is `Hidden`
///    (`BLANK` / never seen) are dropped before meshing, so they
///    produce no geometry at all (the per-vertex baker alone
///    cannot remove geometry).
/// 2. The meshed result is light-baked per-vertex with
///    `lighting::bake_pass_meshes` (the precise, leak-proof
///    baker: air-side sampling, MEMORIZED desaturation at the
///    pinned 0.30 / 0.45 factors) under `lit.env` (day/night ×
///    weather state).
///
/// `grid_z_of_level0` for the baker is the scene's minimum game
/// z (`world::HOUSE_MIN_GAME_Z`): the grid is indexed in game
/// tile coordinates, chunk level `i` is grid z `min_game_z + i`.
pub fn prepare_raster_house_lit(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_house_lit_v(visible_levels, textures_dir, lit, None, frustum)
}

/// [`prepare_raster_house_lit`] with a vehicle scene stamped
/// into the world *before* the visibility mask, so a vehicle
/// part on a `BLANK` tile is masked out with the world's own
/// blocks — the shared mask governs vehicle geometry exactly
/// like terrain.
pub fn prepare_raster_house_lit_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_lit_v(visible_levels, textures_dir, lit, vehicles, false, frustum, crate::scene_policy::ScenePolicy::Orbit)
}

/// The sample scene's form of [`prepare_raster_house_lit_v`].
pub fn prepare_raster_sample_lit_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_lit_v(visible_levels, textures_dir, lit, vehicles, true, frustum, crate::scene_policy::ScenePolicy::Orbit)
}

/// [`prepare_raster_house_lit_v`] with a Phase 9 prop scene
/// (slice 2). `None` props = the pre-Phase-9 lit path, exactly.
pub fn prepare_raster_house_lit_vp(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_house_lit_vpe(
        visible_levels,
        textures_dir,
        lit,
        vehicles,
        props,
        frustum,
        &[],
    )
}

/// [`prepare_raster_house_lit_vp`] with declared emitters
/// whose depicted source voxels glow.
pub fn prepare_raster_house_lit_vpe(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
    source_emitters: &[lighting::Emitter],
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    match props {
        Some(p) => prepare_raster_lit_fine_v(
            visible_levels,
            textures_dir,
            lit,
            vehicles,
            p,
            false,
            frustum,
            source_emitters,
            crate::scene_policy::ScenePolicy::Orbit,
        ),
        None => prepare_raster_lit_v(visible_levels, textures_dir, lit, vehicles, false, frustum, crate::scene_policy::ScenePolicy::Orbit),
    }
}

/// Wire-fed scene source (Phase 11 follow-up, Lane A): prepare
/// a [`crate::wire::WireScene`] for a raster render — the
/// fixture preparations above start from a fixture *name* and
/// build their map internally; this one starts from the map a
/// caller built out of wire data (`TileDefs` + `Snapshot`, via
/// `snapshot_world::build_snapshot_world`). Everything after
/// the map exists is the fixtures' own pipeline, unchanged:
/// cutaway filter, vehicle stamping, and — with a lighting
/// scene — the Phase 7 wiring contract (visibility mask, sky
/// exposure alpha, bake, sky-factor refine), keyed on the
/// lighting scene's `min_game_z` (the caller seats a grid whose
/// level 0 is the wire window's base z — for a snapshot-seated
/// grid that is the snapshot's own `min_game_z`).
///
/// Coarse textures (Lane H): with a textures dir seated
/// (`CaptureArgs::textures`, the voxelizer output) AND the
/// scene's material id map ([`crate::wire::WireScene::material_ids`]:
/// wire terrain id -> string id, derived at world build), the
/// coarse blocks resolve their materials by string id from
/// the one real table — the fixture textured path's shading,
/// keyed by wire ids instead of fake ids. The no-props arms
/// take the full spec (shore + blend assignments, the
/// [`wire_textured_spec`] shape); the props arms take the
/// base spec the prop extension then extends, as in the
/// fixture fine order. Either input missing leaves the world
/// exactly as Lane G built it (flat palette colours + the
/// prop-only spec) — resolution happens here, at scene
/// preparation, keyed by block id through the prebuilt map;
/// nothing is resolved per frame or per tile at mesh time.
///
/// Furniture fine props (Lane G): when the wire scene
/// carries a prop scene ([`crate::wire::WireScene::props`],
/// derived from the snapshot's furniture arrays through the
/// voxelizer model table), the props stamp into a fine layer
/// through the fixtures' own [`stamp_props_into`] pipeline
/// and mesh with the fine dispatch — the same seating the
/// fixture prop scenes take, including the lit form's
/// mask-then-filter-placements order and its PerVertex bake
/// route for every bake mode (the fixture deviation rule).
/// The returned spec is then the prop-only spec
/// `prep_prop_spec` builds (the untextured fixture posture).
/// Terrain fine models: when the wire scene carries a
/// tree scene ([`crate::wire::WireScene::trees`], derived
/// from the snapshot's TREE-flagged terrain) or a shrub
/// scene ([`crate::wire::WireScene::shrubs`], derived from
/// the snapshot's SHRUB-flagged terrain), the trees/shrubs
/// stamp into the same fine layer on their tiles' floor
/// slab — since the fill rule (2026-11-30) the surrounding
/// ground presents its surface at the slab top. Fence-kind
/// terrain (the table's `ModelKind::Fence` materials)
/// composes by connection mask into the same fine layer
/// when textures are seated
/// ([`extend_prop_scene_with_wire_terrain`], D3-A), as do
/// the allowlisted Standing terrain models
/// ([`STANDING_TERRAIN_MODEL_IDS`]: elevator controls,
/// paper wall, water cube — 2026-12-24). Other terrain
/// keeps its coarse fill (standing full-height, ground
/// slab-only) — a general wire terrain-model seating for
/// walls/doors remains undesigned.
/// Default-eye wrapper (yaw-45 NE foreground, cut on) for
/// callers with no camera: gates and fixtures.
pub fn prepare_raster_wire(
    visible_levels: &[i32],
    wire: &crate::wire::WireScene,
    lit: Option<&crate::frame::LightingScene>,
    vehicles: Option<&crate::frame::VehicleScene>,
    textures_dir: Option<&Path>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    let wall_line = wall_line_enabled();
    let lod = wall_lod_seat(wall_line, Default::default())?;
    let (meshes, stats, spec, _lod_stats) = prepare_raster_wire_eye(
        visible_levels,
        wire,
        [1, -1],
        true,
        lit,
        vehicles,
        textures_dir,
        frustum,
        &[],
        wall_line,
        lod.as_ref(),
        None,
        crate::scene_policy::ScenePolicy::Orbit,
    )?;
    Ok((meshes, stats, spec))
}

/// Env-gated scene-prep phase timing
/// (`CDDA_VOXEL_SCENE_PROFILE=1`): the W1 dense-city
/// measurement needed the extend/stamp/mesh/bake split
/// (2026-12-28); off by default, one env read per call.
pub(crate) fn scene_profile_enabled() -> bool {
    std::env::var("CDDA_VOXEL_SCENE_PROFILE")
        .map(|v| !v.is_empty() && v != "0")
        .unwrap_or(false)
}

pub fn prepare_raster_wire_eye(
    visible_levels: &[i32],
    wire: &crate::wire::WireScene,
    wall_eye: [i32; 2],
    wall_enabled: bool,
    lit: Option<&crate::frame::LightingScene>,
    vehicles: Option<&crate::frame::VehicleScene>,
    textures_dir: Option<&Path>,
    frustum: Option<&Frustum>,
    // Declared live emitters whose depicted source voxels
    // glow (toggle already applied by the caller; empty =
    // dead lamps stay dark, byte-identical stamp).
    source_emitters: &[lighting::Emitter],
    // Wall panels (fine walls) seating value, already
    // resolved by the caller (env > menu setting > off;
    // `CaptureArgs::wall_panels` live). Pure input:
    // this function never reads the env for it.
    wall_line: bool,
    // Wall-line LOD config seated by the caller
    // (`CaptureArgs::wall_lod`; radius + hysteresis
    // previous set). `None` = full fine. The returned
    // stats carry the new fine set for the caller's
    // next frame.
    lod: Option<&WallLod>,
    // Live-loop chunk mesh cache (`FrameScratch`):
    // unchanged chunks skip meshing across publishes.
    // `None` (fixtures, one-shot captures) meshes
    // exactly as before. See `mesh_filtered_fine`.
    mut cache: Option<&mut mesher::chunk_cache::ChunkMeshCache>,
    // Scene policy (fp-review fix 3): FP disables both cuts
    // and applies the RT FP rules (ceiling exemption, unseen
    // fill, own-tile omission, build radius, bounded
    // stamps); orbit is the pre-fix preparation verbatim.
    // Level selection is the caller's
    // (`ScenePolicy::visible_levels`).
    policy: crate::scene_policy::ScenePolicy,
) -> Result<
    (
        PassMeshes,
        MeshStats,
        Option<TextureSpec>,
        WallLodStats,
    ),
    String,
> {
    let scale = mesher::scale::WorldScale::default();
    // The wire scene's filtered map carries the conditional
    // cutaway (Joey 2026-11-30): qualifying buildings' roofs
    // are cut inside it, per-building, not by level.
    // FP cuts neither roof nor wall (Phase 1 item 1): the
    // plain level filter, as on the RT path. Orbit is the
    // eye form verbatim.
    let cuts = policy.cuts_enabled();
    let mut filtered = wire.filtered_wire_map_cuts(
        visible_levels,
        wall_eye,
        wall_enabled && cuts,
        cuts,
    );
    // Lane V: the wire scene's OWN vehicle scene (derived
    // from its snapshot) wins over the caller's fixture
    // scene — a wire world renders its snapshot's vehicles,
    // never a fixture's.
    let vehicles = wire.vehicles.as_ref().or(vehicles);
    // Lane H coarse texture seating: both halves must be
    // present — a textures dir (the table) and the scene's
    // material id map; either alone changes nothing.
    let tex_ids = match (textures_dir, &wire.material_ids) {
        (Some(dir), Some(ids)) => Some((dir, ids)),
        _ => None,
    };
    // Fine seating dispatch: the props arms run when the
    // scene carries furniture props, tree models, shrub
    // models, or any combination.
    // D3-A (2026-12-01): a TEXTURED wire world always
    // takes the props route, even when the snapshot
    // derived no furniture/tree scenes — fence-kind
    // terrain seats there (extend_prop_scene_with_wire_
    // terrain), and `prop_scene_for_wire` returns None
    // for furniture-free snapshots, so keying the route
    // on props/trees alone left fence-only worlds (and
    // any furniture-free view) on the coarse arm with
    // their fences unseated. The no-props arms below
    // survive for UNTEXURED wire worlds only (the
    // palette/gate posture: no table, no models exist).
    if tex_ids.is_none()
        && wire.props.is_none()
        && wire.trees.is_none()
        && wire.shrubs.is_none()
        && wire.stairs.is_none()
    {
        // No-props arms: the full textured spec (shore +
        // blend assignments over the filtered map).
        let mut spec_opt = None;
        if let Some((dir, ids)) = tex_ids {
            let (spec, shore_assignments, blend_assignments, veh_mats) =
                wire_textured_spec(dir, &filtered, ids, vehicles)?;
            // Vehicles stamp BEFORE the texture pass here,
            // with their per-vpart material ids (Lane V): the
            // material ids (base 40_000) cannot collide with
            // a wire terrain id, and stamping first lets
            // their blocks pick up the vpart sprite layers
            // from the spec like every other block — the
            // fixture textured order.
            if let Some(v) = vehicles {
                stamp_vehicles_mapped(&mut filtered, v, Some(&veh_mats));
            }
            stamp_tex_layers(&mut filtered, &spec);
            stamp_shore_tops(&mut filtered, &spec, &shore_assignments);
            stamp_blend_tops(&mut filtered, &spec, &blend_assignments);
            spec_opt = Some(spec);
        }
        // Untextured: vehicles stamp flat AFTER the (absent)
        // texture pass — the flat sentinel id can collide
        // with a real wire terrain id, so it must never pick
        // up a terrain material's layers.
        if tex_ids.is_none() {
            if let Some(v) = vehicles {
                stamp_vehicles(&mut filtered, v);
            }
        }
        let Some(lit) = lit else {
            prune_beyond_fp_radius(&mut filtered, policy);
            let (mut meshes, stats) = mesh_filtered(&filtered, frustum);
            identity_bake_textured(&mut meshes);
            return Ok((meshes, stats, spec_opt, WallLodStats::default()));
        };
        apply_visibility_mask_ceiling(
            &mut filtered,
            lit,
            policy.player_tile().map(|t| t[2]),
        );
        apply_sky_exposure_alpha(&mut filtered, lit);
        stamp_fp_unseen_raster(&mut filtered, lit, policy);
        prune_beyond_fp_radius(&mut filtered, policy);
        if lit.bake_mode == crate::frame::BakeMode::PerBlock {
            let baked = lighting::bake_chunk_map_with_offset(
                &filtered,
                &lit.grid,
                lit.env,
                lit.min_game_z,
            );
            let (mut meshes, stats) = mesh_filtered(&baked, frustum);
            refine_sky_factor_alpha(&mut meshes, lit, scale);
            return Ok((meshes, stats, spec_opt, WallLodStats::default()));
        }
        let (mut meshes, stats) = mesh_filtered(&filtered, frustum);
        lighting::bake_pass_meshes(&mut meshes, &lit.grid, lit.env, scale, lit.min_game_z);
        refine_sky_factor_alpha(&mut meshes, lit, scale);
        return Ok((meshes, stats, spec_opt, WallLodStats::default()));
    }
    // Props arms: the base texture spec first (when seated),
    // extended with the prop materials before any stamping —
    // the fixture fine order. `props` is the furniture scene
    // (empty when the scene carries trees only); the colour
    // scene merges furniture + tree models for the spec.
    let empty_props = crate::frame::PropScene {
        models: Vec::new(),
        placements: Vec::new(),
        ground_placements: Vec::new(),
    };
    // D3-A fence seating: with textures seated, the wire
    // map's fence-kind terrain composes into fine models
    // (extend_prop_scene_with_wire_terrain) BEFORE the
    // colour scene and texture stamping, so the
    // suppressed tiles dress as ground and the fence
    // placements flow through the same stamping (and, in
    // the lit arm, the same slab kept-filter) as the
    // furniture placements. Untextured wire worlds have
    // no table and therefore no models to seat.
    let prof = scene_profile_enabled();
    let prof_t0 = std::time::Instant::now();
    let extended_props;
    let mut lod_stats = WallLodStats::default();
    let props = match tex_ids {
        Some((dir, _)) => {
            let (scene, stats) = extend_prop_scene_with_wire_terrain_mode(
                &mut filtered,
                wire,
                dir,
                scale,
                wire.props.as_ref().unwrap_or(&empty_props),
                PanelCutawayMode::from_env(),
                wall_line,
                if wall_line { lod } else { None },
            )?;
            print_lod_profile(&stats);
            lod_stats = stats;
            extended_props = scene;
            &extended_props
        }
        None => wire.props.as_ref().unwrap_or(&empty_props),
    };
    // Stage-G on the wire (variant B, 2026-12-08): a
    // textured wire world seats fine vehicle models like
    // the fixture paths; covered tiles' coarse stamps are
    // suppressed below. Before this the wire paths only
    // coarse-stamped vehicles (blue vp_roof slab), so city
    // cars never showed the composer at all.
    let veh_fine = match (vehicles, tex_ids) {
        (Some(v), Some((dir, _))) => vehicle_fine_scene(v, dir)?,
        _ => None,
    };
    let combined;
    let props = match &veh_fine {
        Some((vscene, _)) => {
            combined = merge_prop_scenes(props, vscene);
            &combined
        }
        None => props,
    };
    let covered: std::collections::HashSet<[i32; 3]> = match &veh_fine {
        Some((_, c)) => c.clone(),
        None => Default::default(),
    };
    let color_scene = wire_color_scene(
        Some(props),
        wire.trees.as_ref(),
        wire.shrubs.as_ref(),
        wire.stairs.as_ref(),
    );
    // Lane V: with textures seated, the vehicle scene's
    // vpart materials join the base spec (merged id map +
    // state assignments) and the resolved materials stamp
    // the car below. The spec is `wire_textured_spec` —
    // the same builder the no-props arm uses — so the
    // props route also carries the shore + blend
    // assignments (D3-A made textured wire worlds always
    // take this route; the assignments must not be lost
    // with the old arm).
    let mut veh_mats = VehicleMaterials::default();
    let mut shore_assignments: Vec<crate::shore::ShoreAssignment> = Vec::new();
    let mut blend_assignments: Vec<crate::blend::BlendAssignment> = Vec::new();
    let mut spec_opt = match tex_ids {
        Some((dir, ids)) => {
            let (spec, shore, blend, vm) = wire_textured_spec(dir, &filtered, ids, vehicles)?;
            shore_assignments = shore;
            blend_assignments = blend;
            veh_mats = vm;
            Some(spec)
        }
        None => None,
    };
    let textured = spec_opt.is_some();
    let prep = prep_prop_spec(&color_scene, &mut spec_opt);
    if prof {
        eprintln!(
            "[scene-profile] extend+spec {:.1}ms placements={} models={} colors={}",
            prof_t0.elapsed().as_secs_f64() * 1000.0,
            props.placements.len(),
            props.models.len(),
            prep.colors.len()
        );
    }
    let prof_t1 = std::time::Instant::now();
    // stamp_tex_layers runs only against a real texture spec:
    // the prop-only spec's synthetic ids share the numeric
    // space with wire terrain ids (base 1000), so stamping
    // coarse blocks against it could dress a terrain block in
    // a prop colour layer. The fixture path is safe there only
    // because its coarse ids are small fake ids; the pre-Lane-H
    // wire path never stamped coarse layers in the props arms.
    if textured {
        // Lane V: stamp the vehicles with their material ids
        // BEFORE the texture pass, so their blocks pick up
        // the vpart sprite layers from the spec.
        if let Some(v) = vehicles {
            stamp_vehicles_except_mapped(&mut filtered, v, &covered, Some(&veh_mats));
        }
        if let Some(spec) = &spec_opt {
            stamp_tex_layers(&mut filtered, spec);
            stamp_shore_tops(&mut filtered, spec, &shore_assignments);
            stamp_blend_tops(&mut filtered, spec, &blend_assignments);
        }
    } else if let Some(v) = vehicles {
        stamp_vehicles(&mut filtered, v);
    }
    let Some(lit) = lit else {
        // Unlit with props: stamp + fine-mesh.
        let mut layer = stamp_props_into_bounded(
            &mut filtered,
            &props.placements,
            props,
            &prep,
            scale,
            policy.player_tile(),
        )?;
        if let Some(trees) = &wire.trees {
            stamp_wire_standing_into_bounded(
                &mut filtered,
                &mut layer,
                wire,
                trees,
                &prep,
                scale,
                WireStandingKind::Tree,
                policy.player_tile(),
            )?;
        }
        if let Some(shrubs) = &wire.shrubs {
            stamp_wire_standing_into_bounded(
                &mut filtered,
                &mut layer,
                wire,
                shrubs,
                &prep,
                scale,
                WireStandingKind::Shrub,
                policy.player_tile(),
            )?;
        }
        if let Some(stairs) = &wire.stairs {
            stamp_wire_standing_into_bounded(
                &mut filtered,
                &mut layer,
                wire,
                stairs,
                &prep,
                scale,
                WireStandingKind::Stairs,
                policy.player_tile(),
            )?;
        }
        apply_emitter_source_glow(&mut layer, source_emitters);
        remove_own_tile_fine_raster(&mut filtered, &mut layer, wire.min_game_z, policy);
        prune_beyond_fp_radius(&mut filtered, policy);
        let (mut meshes, stats) = mesh_filtered_fine(&filtered, &layer, frustum, cache.as_deref_mut());
        identity_bake_textured(&mut meshes);
        return Ok((meshes, stats, spec_opt, lod_stats));
    };
    // Lit with props: the fixture lit-fine order — mask first,
    // drop placements whose slab the mask (or the cutaway)
    // removed, stamp, fine-mesh, PerVertex bake.
    apply_visibility_mask_ceiling(
        &mut filtered,
        lit,
        policy.player_tile().map(|t| t[2]),
    );
    apply_sky_exposure_alpha(&mut filtered, lit);
    let kept: Vec<FurniturePlacement> = props
        .placements
        .iter()
        .copied()
        .filter(|p| {
            let slab_z = scale.level_base_block(p.level) as i32;
            !filtered.block_at(p.x, p.y, slab_z).is_air()
        })
        .collect();
    let mut layer = stamp_props_into_bounded(
        &mut filtered,
        &kept,
        props,
        &prep,
        scale,
        policy.player_tile(),
    )?;
    if let Some(trees) = &wire.trees {
        stamp_wire_standing_into_bounded(
            &mut filtered,
            &mut layer,
            wire,
            trees,
            &prep,
            scale,
            WireStandingKind::Tree,
            policy.player_tile(),
        )?;
    }
    if let Some(shrubs) = &wire.shrubs {
        stamp_wire_standing_into_bounded(
            &mut filtered,
            &mut layer,
            wire,
            shrubs,
            &prep,
            scale,
            WireStandingKind::Shrub,
            policy.player_tile(),
        )?;
    }
    if let Some(stairs) = &wire.stairs {
        stamp_wire_standing_into_bounded(
            &mut filtered,
            &mut layer,
            wire,
            stairs,
            &prep,
            scale,
            WireStandingKind::Stairs,
            policy.player_tile(),
        )?;
    }
    apply_emitter_source_glow(&mut layer, source_emitters);
    // FP rules (fp-review fix 3), RT order.
    remove_own_tile_fine_raster(&mut filtered, &mut layer, wire.min_game_z, policy);
    stamp_fp_unseen_raster(&mut filtered, lit, policy);
    prune_beyond_fp_radius(&mut filtered, policy);
    if prof {
        eprintln!(
            "[scene-profile] mask+stamp {:.1}ms kept={}",
            prof_t1.elapsed().as_secs_f64() * 1000.0,
            kept.len()
        );
    }
    let prof_t2 = std::time::Instant::now();
    let (mut meshes, stats) = mesh_filtered_fine(&filtered, &layer, frustum, cache.as_deref_mut());
    if prof {
        eprintln!(
            "[scene-profile] mesh {:.1}ms stats={stats:?}",
            prof_t2.elapsed().as_secs_f64() * 1000.0
        );
    }
    let prof_t3 = std::time::Instant::now();
    lighting::bake_pass_meshes(&mut meshes, &lit.grid, lit.env, scale, lit.min_game_z);
    refine_sky_factor_alpha(&mut meshes, lit, scale);
    if prof {
        eprintln!(
            "[scene-profile] bake {:.1}ms",
            prof_t3.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok((meshes, stats, spec_opt, lod_stats))
}

/// The sample scene's form of [`prepare_raster_house_lit_vp`].
pub fn prepare_raster_sample_lit_vp(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    prepare_raster_sample_lit_vpe(
        visible_levels,
        textures_dir,
        lit,
        vehicles,
        props,
        frustum,
        &[],
    )
}

/// The sample scene's form of [`prepare_raster_house_lit_vpe`].
pub fn prepare_raster_sample_lit_vpe(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: Option<&crate::frame::PropScene>,
    frustum: Option<&Frustum>,
    source_emitters: &[lighting::Emitter],
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    match props {
        Some(p) => prepare_raster_lit_fine_v(
            visible_levels,
            textures_dir,
            lit,
            vehicles,
            p,
            true,
            frustum,
            source_emitters,
            crate::scene_policy::ScenePolicy::Orbit,
        ),
        None => prepare_raster_lit_v(visible_levels, textures_dir, lit, vehicles, true, frustum, crate::scene_policy::ScenePolicy::Orbit),
    }
}

/// The prop-stamping form of the lit raster preparation
/// (Phase 9 slice 2). Differences from the unlit fine path:
/// - the visibility mask is applied BEFORE stamping, and a
///   placement whose tile lost its floor-slab block to the
///   mask is skipped (its prop must not float over a `Hidden`
///   tile);
/// - lighting is the 9.6 v1 rule: the per-vertex bake runs
///   over the combined (coarse + fine) meshes exactly as
///   today — it is position-based, so a fine quad takes the
///   light of the tile containing its position. Props do not
///   occlude the coarse bake; that limit is 9.6's named
///   caveat, not a silent acceptance;
/// - slice-2 deviation: with props present, a `PerBlock` bake
///   mode takes the PerVertex route for that frame instead
///   (the per-block baker runs on the coarse chunk map and
///   cannot carry fine cells; the frame is NOT double-baked).
fn prepare_raster_lit_fine_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    props: &crate::frame::PropScene,
    sample: bool,
    frustum: Option<&Frustum>,
    source_emitters: &[lighting::Emitter],
    policy: crate::scene_policy::ScenePolicy,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    let scale = mesher::scale::WorldScale::default();
    let build_map = |scale: mesher::scale::WorldScale| {
        if sample {
            world::build_sample_scene(scale)
        } else {
            world::build_fake_house(scale)
        }
    };
    let map = build_map(scale);
    let mut filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
    // Terrain models (trees, fences) join the prop scene
    // before colours/layers are allocated; their tiles
    // are suppressed in the filtered map.
    let extended;
    let props = match textures_dir {
        Some(dir) => {
            extended = extend_prop_scene_with_terrain(&mut filtered, dir, scale, props)?;
            &extended
        }
        None => props,
    };
    // Spec parity with the plain route (D3-A follow-up):
    // the fine route's spec is `textured_spec` — per-mask
    // side splits (brick-face P1) plus the shore + blend
    // assignments — where this route previously built the
    // bare `build_texture_spec` (mask_splits=false, no
    // assignments), so a textured fine capture lost the
    // pond's dirt bank and the multitile mask splits the
    // plain route carries. Assignments are computed over
    // the post-extension map, as in the wire props arm.
    // The vehicle materials ride along in the spec; the
    // Stage-G except-stamp below is unchanged.
    let mut shore_assignments: Vec<crate::shore::ShoreAssignment> = Vec::new();
    let mut blend_assignments: Vec<crate::blend::BlendAssignment> = Vec::new();
    let mut spec_opt = match textures_dir {
        Some(dir) => {
            let (spec, shore, blend, _veh_mats) = textured_spec(dir, &filtered, vehicles)?;
            shore_assignments = shore;
            blend_assignments = blend;
            Some(spec)
        }
        None => None,
    };
    // Stage-G: vehicle fine models join the prop scene;
    // their covered tiles' coarse stamps are suppressed
    // below (vehicle_fine_scene / docs/vehicle-stage-g.md).
    let veh_fine = match (vehicles, textures_dir) {
        (Some(v), Some(dir)) => vehicle_fine_scene(v, dir)?,
        _ => None,
    };
    let combined;
    let props = match &veh_fine {
        Some((vscene, _)) => {
            combined = merge_prop_scenes(props, vscene);
            &combined
        }
        None => props,
    };
    let covered: std::collections::HashSet<[i32; 3]> = match &veh_fine {
        Some((_, c)) => c.clone(),
        None => Default::default(),
    };
    let prep = prep_prop_spec(props, &mut spec_opt);
    if let Some(spec) = &spec_opt {
        stamp_tex_layers(&mut filtered, spec);
        stamp_shore_tops(&mut filtered, spec, &shore_assignments);
        stamp_blend_tops(&mut filtered, spec, &blend_assignments);
    }
    if let Some(v) = vehicles {
        stamp_vehicles_except(&mut filtered, v, &covered);
    }
    // FP ceiling exemption (Phase 1 item 3) rides the mask;
    // orbit passes None and gets the mask verbatim.
    apply_visibility_mask_ceiling(
        &mut filtered,
        lit,
        policy.player_tile().map(|t| t[2]),
    );
    apply_sky_exposure_alpha(&mut filtered, lit);
    // Skip placements whose tile lost its floor slab to the
    // mask (or to the cutaway filter): the slab block is the
    // level's bottom block at the placement tile.
    let kept: Vec<FurniturePlacement> = props
        .placements
        .iter()
        .copied()
        .filter(|p| {
            let slab_z = scale.level_base_block(p.level) as i32;
            !filtered.block_at(p.x, p.y, slab_z).is_air()
        })
        .collect();
    let mut layer = stamp_props_into_bounded(
        &mut filtered,
        &kept,
        props,
        &prep,
        scale,
        policy.player_tile(),
    )?;
    apply_emitter_source_glow(&mut layer, source_emitters);
    // FP rules (fp-review fix 3), RT order: own-tile fine
    // omission, unseen black fill (after the kept filter,
    // so a Hidden tile's prop stays dropped), radius prune.
    remove_own_tile_fine_raster(&mut filtered, &mut layer, world::HOUSE_MIN_GAME_Z, policy);
    stamp_fp_unseen_raster(&mut filtered, lit, policy);
    prune_beyond_fp_radius(&mut filtered, policy);
    let (mut meshes, stats) = mesh_filtered_fine(&filtered, &layer, frustum, None);
    // PerVertex route for every bake mode with props (see the
    // deviation note above): bake the combined meshes.
    lighting::bake_pass_meshes(
        &mut meshes,
        &lit.grid,
        lit.env,
        scale,
        world::HOUSE_MIN_GAME_Z,
    );
    refine_sky_factor_alpha(&mut meshes, lit, scale);
    Ok((meshes, stats, spec_opt))
}

fn prepare_raster_lit_v(
    visible_levels: &[i32],
    textures_dir: Option<&Path>,
    lit: &crate::frame::LightingScene,
    vehicles: Option<&crate::frame::VehicleScene>,
    sample: bool,
    frustum: Option<&Frustum>,
    policy: crate::scene_policy::ScenePolicy,
) -> Result<(PassMeshes, MeshStats, Option<TextureSpec>), String> {
    let scale = mesher::scale::WorldScale::default();
    let build_map = |scale: mesher::scale::WorldScale| {
        if sample {
            world::build_sample_scene(scale)
        } else {
            world::build_fake_house(scale)
        }
    };
    let (spec, mut filtered) = match textures_dir {
        Some(dir) => {
            let map = build_map(scale);
            let mut filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
            let (spec, shore_assignments, blend_assignments, veh_mats) =
                textured_spec(dir, &filtered, vehicles)?;
            // Vehicles stamp before the texture pass (their
            // material ids take sprite layers from the spec);
            // the visibility mask below still applies to them.
            if let Some(v) = vehicles {
                stamp_vehicles_mapped(&mut filtered, v, Some(&veh_mats));
            }
            stamp_tex_layers(&mut filtered, &spec);
            stamp_shore_tops(&mut filtered, &spec, &shore_assignments);
            stamp_blend_tops(&mut filtered, &spec, &blend_assignments);
            (Some(spec), filtered)
        }
        None => {
            let map = build_map(scale);
            let filtered = world::filtered_map(&map, world::HOUSE_MIN_GAME_Z, visible_levels);
            (None, filtered)
        }
    };
    if textures_dir.is_none() {
        if let Some(v) = vehicles {
            stamp_vehicles(&mut filtered, v);
        }
    }
    apply_visibility_mask_ceiling(
        &mut filtered,
        lit,
        policy.player_tile().map(|t| t[2]),
    );
    apply_sky_exposure_alpha(&mut filtered, lit);
    // FP unseen fill + radius prune (fp-review fix 3),
    // before either baker: Hidden bakes black in both.
    stamp_fp_unseen_raster(&mut filtered, lit, policy);
    prune_beyond_fp_radius(&mut filtered, policy);
    if lit.bake_mode == crate::frame::BakeMode::PerBlock {
        // Per-block bake (Phase 7's second baker): every block
        // takes its own tile's presented light BEFORE meshing,
        // so light boundaries are block-color boundaries and the
        // greedy mesher cannot merge across them — a MEMORIZED
        // patch inside a floor mega-quad renders at tile
        // resolution. (The per-vertex path below remains the
        // default: it is the leak-proof air-side baker.)
        let baked = lighting::bake_chunk_map_with_offset(
            &filtered,
            &lit.grid,
            lit.env,
            world::HOUSE_MIN_GAME_Z,
        );
        let (mut meshes, stats) = mesh_filtered(&baked, frustum);
        refine_sky_factor_alpha(&mut meshes, lit, scale);
        return Ok((meshes, stats, spec));
    }
    let (mut meshes, stats) = mesh_filtered(&filtered, frustum);
    lighting::bake_pass_meshes(
        &mut meshes,
        &lit.grid,
        lit.env,
        scale,
        world::HOUSE_MIN_GAME_Z,
    );
    refine_sky_factor_alpha(&mut meshes, lit, scale);
    Ok((meshes, stats, spec))
}

/// Phase 10 slice 10.3 (§5.2 spike, decision 4A): stamp the
/// per-tile sky factor into the block colour's alpha, BEFORE
/// meshing. Alpha is unused for shading in the opaque/cutout
/// passes (it is 1.0 there today); the transparent pass keeps
/// its material alpha and is NOT stamped (its sky factor is the
/// global one in v1 — the §5.2 route is scoped to the opaque
/// pass in the plan's own text). Because the greedy mesher's
/// merge key is the whole `Block` (colour included), a factor
/// boundary breaks merges exactly like a colour boundary —
/// the spike gate proves this at mesher level. Both bakers
/// preserve alpha (`shade_rgba` keeps `albedo[3]`), so the
/// factor survives the bake into the vertex colour, where the
/// raster shader reads it. No exposure data on the scene =
/// no stamping (alpha stays 1.0, GI applies globally).
pub fn apply_sky_exposure_alpha(
    map: &mut mesher::chunk::ChunkMap,
    lit: &crate::frame::LightingScene,
) {
    let Some(exposure) = &lit.sky_exposure else {
        return;
    };
    let per = map.scale.blocks_per_z_level.max(1) as i32;
    for chunk in map.chunks.values_mut() {
        let origin = chunk.origin();
        for z in 0..chunk.grid.size[2] {
            let game_z = lit.min_game_z + (z as i32) / per;
            for y in 0..chunk.grid.size[1] {
                for x in 0..chunk.grid.size[0] {
                    let b = chunk.grid.get(x as i32, y as i32, z as i32);
                    if b.is_air()
                        || b.pass == mesher::block::Pass::Transparent
                        || b.is_cut_stub()
                        || b.emissive_code() != 0
                    {
                        continue;
                    }
                    let tile = [origin[0] + x as i32, origin[1] + y as i32, game_z];
                    let mut nb = b;
                    nb.color[3] = exposure.factor(tile);
                    chunk.grid.set(x, y, z, nb);
                }
            }
        }
        chunk.dirty = true;
    }
}

/// Phase 10 slice 10.3: per-quad refinement of the stamped
/// sky factor, run AFTER the bake (which preserves alpha).
/// The block stamp keys the factor to the block's OWN tile; a
/// wall block on the perimeter is exposed, but its INNER face
/// fronts a sheltered air tile and must not take sky GI. This
/// pass mirrors `lighting::bake_pass_meshes`' own air-side
/// sampling rule: side faces take the factor of the air tile
/// in front of the face, top/bottom faces of their own tile.
/// The transparent mesh is skipped (material alpha owns that
/// channel). Vertices of fine prop meshes are included — the
/// rule is position-based, like the bake itself (the 9.6
/// caveat applies unchanged).
///
/// Sampling is per QUAD, at the quad's face centre — NOT per
/// vertex at the vertex position (10.3 GPU-gate fix). A greedy-
/// merged quad's corner vertices sit exactly on tile
/// boundaries, and `floor()` of a boundary coordinate lands in
/// the NEIGHBOURING tile: the fake house's merged interior
/// floor quad picked up factor 1 at three of its four corners
/// (from the wall/exterior tiles past its edges) and
/// interpolated noon sky GI across the whole lamp room,
/// failing gate 10.3b on a real adapter (interior mean |diff|
/// 10.55 vs the ≤2 bound). The face centre is strictly inside
/// the quad's own tiles, and every block of a merged quad
/// shares one stamped factor (the merge key is the whole
/// `Block`), so one centre sample per quad is unambiguous.
/// Mesh vertices are per-quad (4 fresh verts per `push_quad`),
/// so the assignment never fights another quad over a vertex.
pub fn refine_sky_factor_alpha(
    meshes: &mut PassMeshes,
    lit: &crate::frame::LightingScene,
    scale: mesher::scale::WorldScale,
) {
    let Some(exposure) = &lit.sky_exposure else {
        return;
    };
    let bs = scale.block_size;
    let per = scale.blocks_per_z_level.max(1) as i32;
    for (pass, mesh) in meshes.meshes.iter_mut().enumerate() {
        if pass == mesher::block::Pass::Transparent.index() {
            continue;
        }
        // Collect first (immutable borrows), then assign.
        let mut assignments: Vec<(usize, f32)> = Vec::new();
        for quad in mesh.indices.chunks_exact(6) {
            // Quad indices are [0, 1, 2, 0, 2, 3] (mesh.rs):
            // the four corners are entries 0, 1, 2, 5 — taking
            // quad[..4] duplicates corner 0, biases the centre,
            // and leaves corner 3's alpha unrefined (a sky-factor
            // gradient across the quad, invisible at naive
            // per-cell quad size, striped at greedy rectangle
            // size — perf-greedy-meshing-2026-12-29).
            let verts: Vec<usize> = [quad[0], quad[1], quad[2], quad[5]]
                .iter()
                .map(|&i| i as usize)
                .collect();
            let n = mesh.normals[verts[0]];
            // Face centre, world -> grid (the bake's conversion).
            let mut c = [0.0f32; 3];
            for &i in &verts {
                let p = mesh.positions[i];
                c[0] += p[0] / 4.0;
                c[1] += p[1] / 4.0;
                c[2] += p[2] / 4.0;
            }
            let gc = [c[0] / bs, -c[2] / bs, c[1] / bs];
            let gn = [n[0], -n[2], n[1]];
            let di = lighting::FACE_DIRS
                .iter()
                .position(|d| d[0] as f32 == gn[0] && d[1] as f32 == gn[1] && d[2] as f32 == gn[2])
                .unwrap_or(4);
            let d = lighting::FACE_DIRS[di];
            let axis = (0..3).find(|&a| d[a] != 0).unwrap();
            let sp = [
                gc[0] - gn[0] * 0.5,
                gc[1] - gn[1] * 0.5,
                gc[2] - gn[2] * 0.5,
            ];
            let solid_tile = [
                sp[0].floor() as i32,
                sp[1].floor() as i32,
                (sp[2].floor() as i32).div_euclid(per) + lit.min_game_z,
            ];
            let sample_tile = if axis == 2 {
                solid_tile
            } else {
                [solid_tile[0] + d[0], solid_tile[1] + d[1], solid_tile[2]]
            };
            // Cut-stub quads carry their marker in alpha;
            // refining would overwrite it with the factor.
            let marker_a = mesh.colors[verts[0]][3];
            if (marker_a - mesher::block::CUT_STUB_ALPHA).abs() < 0.01
                || (marker_a - mesher::block::EMISSIVE_ALPHA).abs() < 0.01
                || (marker_a - mesher::block::EMISSIVE_SLOT_ALPHA).abs() < 0.01
                || (marker_a - mesher::block::SOURCE_POTENTIAL_ALPHA).abs() < 0.01
                || (marker_a - mesher::block::SOURCE_ACTIVE_ALPHA).abs() < 0.01
            {
                continue;
            }
            let f = exposure.factor(sample_tile);
            for &i in &verts {
                assignments.push((i, f));
            }
        }
        for (i, f) in assignments {
            mesh.colors[i][3] = f;
        }
    }
}

/// Drop every block whose tile the shared visibility mask marks
/// `Hidden` (Phase 7 §12 step 3: the mask applied in the filter
/// step). Tiles are addressed in game coordinates: chunk origin
/// (block space) + block offset, z from the block's z-level.
pub fn apply_visibility_mask(map: &mut mesher::chunk::ChunkMap, lit: &crate::frame::LightingScene) {
    apply_visibility_mask_ceiling(map, lit, None)
}

/// [`apply_visibility_mask`] with the first-person ceiling
/// exemption (plan Phase 1 item 3): when `fp_player_z` is
/// set, a slab block at the base of the level above the
/// player over a non-Hidden tile survives the mask — it is
/// the ceiling of the room below, judged by the tile below
/// (the lit rewrite then presents it with that tile's
/// light). Without this the mask clears the slab before
/// the rewrite's exemption can see it and the FP camera
/// sees sky through the ceiling. Orbit passes `None` and
/// gets the mask verbatim.
pub fn apply_visibility_mask_ceiling(
    map: &mut mesher::chunk::ChunkMap,
    lit: &crate::frame::LightingScene,
    fp_player_z: Option<i32>,
) {
    let mask = lighting::VisibilityMask::new(&lit.grid);
    let per = map.scale.blocks_per_z_level.max(1) as i32;
    for chunk in map.chunks.values_mut() {
        let origin = chunk.origin();
        for z in 0..chunk.grid.size[2] {
            let game_z = lit.min_game_z + (z as i32) / per;
            for y in 0..chunk.grid.size[1] {
                for x in 0..chunk.grid.size[0] {
                    let b = chunk.grid.get(x as i32, y as i32, z as i32);
                    if b.is_air() {
                        continue;
                    }
                    let tile = [origin[0] + x as i32, origin[1] + y as i32, game_z];
                    let ceiling_slab = fp_player_z.is_some_and(|pz| {
                        game_z == pz + 1
                            && (z as i32) % per == 0
                            && lit.grid.get(tile[0], tile[1], pz).visibility()
                                != lighting::Visibility::Hidden
                    });
                    if !ceiling_slab && !mask.is_meshed(tile[0], tile[1], tile[2]) {
                        chunk.grid.set(x, y, z, mesher::block::Block::AIR);
                    }
                }
            }
        }
        chunk.dirty = true;
    }
}

#[cfg(test)]
mod fence_composition_gate {
    //! P0b/P2 regression gate (plan brick-face-fence-gap):
    //! for every connection mask, the fence model composed
    //! by `compose_fence_models` (through BOTH seating
    //! paths — the fixture `extend_prop_scene_with_terrain`
    //! and the wire `extend_prop_scene_with_wire_terrain`)
    //! is continuous across the tile's connected edges: no
    //! bare span on a connected side, and a full-height
    //! post at the shared edge. This is the property the
    //! plan's H1/H2/H3 hypotheses denied; the diagnosis
    //! (2026-12-01) proved it holds for the shipped
    //! t_chainfence half, and this gate pins it against a
    //! hermetic half with the same shape (posts at both
    //! ends of a 17-wide span, mesh between, top rail).
    //!
    //! Half-model geometry the assertions key on (the
    //! unrotated half runs west): panel planes z in
    //! {15, 16}; posts at x in {0, 1, 15, 16} (full
    //! height); mesh x in 2..=14, rows 2..=24; rails at
    //! rows 25..=26. Rotated halves map per
    //! `PropModelData::rotated`: E -> panel z in {15, 16},
    //! span x 15..=31, edge x in {30, 31}; N -> panel x in
    //! {15, 16}, span z 0..=16, edge z in {0, 1}; S ->
    //! panel x in {15, 16}, span z 15..=31, edge z in
    //! {30, 31}.

    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    /// The fence yard: (tile, connected directions).
    /// Directions: 'W' | 'N' | 'E' | 'S'. The isolated
    /// tile (60, 2) expects NO placement.
    fn yard() -> Vec<((i32, i32), &'static str)> {
        vec![
            // E-W straight run.
            ((2, 2), "E"),
            ((3, 2), "WE"),
            ((4, 2), "W"),
            // N-S straight run.
            ((10, 2), "S"),
            ((10, 3), "NS"),
            ((10, 4), "N"),
            // L corner.
            ((20, 2), "E"),
            ((21, 2), "WS"),
            ((21, 3), "N"),
            // T junction (bar E-W, stem south).
            ((30, 3), "E"),
            ((31, 3), "WES"),
            ((32, 3), "W"),
            ((31, 4), "N"),
            // Cross.
            ((39, 3), "E"),
            ((40, 3), "WENS"),
            ((41, 3), "W"),
            ((40, 2), "S"),
            ((40, 4), "N"),
            // Two-cell stub.
            ((50, 2), "E"),
            ((51, 2), "W"),
            // Isolated: no connections, no placement.
            ((60, 2), ""),
        ]
    }

    /// Hex voxels for the hermetic half (see module docs
    /// for the shape). Index order: ((y * d + z) * w + x).
    fn half_voxels_hex() -> String {
        let (w, h, d) = (32usize, 28usize, 32usize);
        let mut cells = vec![u16::MAX; w * h * d];
        let mut set = |x: usize, y: usize, z: usize| {
            cells[(y * d + z) * w + x] = 0;
        };
        for y in 0..h {
            for x in [0usize, 1, 15, 16] {
                for z in [15usize, 16] {
                    set(x, y, z); // posts, full height
                }
            }
        }
        for y in 2..=24usize {
            for x in 2..=14usize {
                if (x + y) % 2 == 0 {
                    for z in [15usize, 16] {
                        set(x, y, z); // mesh (checker)
                    }
                }
            }
        }
        for y in [25usize, 26] {
            for x in 0..=16usize {
                for z in [15usize, 16] {
                    set(x, y, z); // top rail
                }
            }
        }
        cells.iter().map(|c| format!("{c:04x}")).collect()
    }

    fn fixture_table() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engine_fence_gate_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        let mat = |id: &str, mi: usize| {
            format!(
                r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{mi},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
            )
        };
        let json = format!(
            r#"{{"version":2,"materials":[{},{}],"macros":[],"models":[{{"material_index":1,"kind":"fence","size":[32,28,32],"palette":[[158,164,166]],"voxels":"{}"}}]}}"#,
            mat("t_grass", 0),
            mat("t_chainfence", 1),
            half_voxels_hex(),
        );
        std::fs::write(dir.join("materials.json"), json).unwrap();
        dir
    }

    /// Assert one connected direction of a composed
    /// model: no bare span along the panel, full-height
    /// post at the shared edge.
    fn assert_direction(
        model: &materials::PropModelData,
        dir: char,
        tile: (i32, i32),
        failures: &mut Vec<String>,
    ) {
        // (column range along the run axis, edge strip,
        // probe mapping column/row/plane-offset -> (x,y,z))
        let (cols, strip): (Vec<u32>, Vec<u32>) = match dir {
            'W' => ((0..=16).collect(), vec![0, 1]),
            'E' => ((15..=31).collect(), vec![30, 31]),
            'N' => ((0..=16).collect(), vec![0, 1]),
            'S' => ((15..=31).collect(), vec![30, 31]),
            _ => unreachable!(),
        };
        let probe = |col: u32, y: u32, off: u32| -> (u32, u32, u32) {
            match dir {
                'W' | 'E' => (col, y, 15 + off),
                _ => (15 + off, y, col),
            }
        };
        for &col in &cols {
            let any = (2..=24u32).any(|y| {
                (0..2u32).any(|off| {
                    let (x, yy, z) = probe(col, y, off);
                    model.get(x, yy, z).is_some()
                })
            });
            if !any {
                failures.push(format!(
                    "tile {tile:?} dir {dir}: bare span at column {col} (no mesh-band solid)"
                ));
            }
        }
        for y in 0..28u32 {
            let any = strip.iter().any(|&col| {
                (0..2u32).any(|off| {
                    let (x, yy, z) = probe(col, y, off);
                    model.get(x, yy, z).is_some()
                })
            });
            if !any {
                failures.push(format!(
                    "tile {tile:?} dir {dir}: shared-edge post missing at row {y}"
                ));
            }
        }
    }

    fn check_scene(
        scene: &crate::frame::PropScene,
        path: &str,
        failures: &mut Vec<String>,
    ) -> BTreeMap<(i32, i32), materials::PropModelData> {
        let models: BTreeMap<u32, &materials::PropModelData> =
            scene.models.iter().map(|(id, m)| (*id, m)).collect();
        let mut by_tile: BTreeMap<(i32, i32), materials::PropModelData> = BTreeMap::new();
        for ((x, y), dirs) in yard() {
            let placement = scene
                .placements
                .iter()
                .find(|p| p.x == x && p.y == y);
            if dirs.is_empty() {
                if placement.is_some() {
                    failures.push(format!(
                        "{path}: isolated tile ({x}, {y}) got a placement (must keep its coarse block)"
                    ));
                }
                continue;
            }
            let Some(p) = placement else {
                failures.push(format!(
                    "{path}: connected tile ({x}, {y}) has no fence placement"
                ));
                continue;
            };
            let model = models[&p.furn_id].clone();
            for dir in dirs.chars() {
                assert_direction(&model, dir, (x, y), failures);
            }
            by_tile.insert((x, y), model);
        }
        by_tile
    }

    #[test]
    fn fence_compositions_are_continuous_across_connected_edges() {
        let dir = fixture_table();
        let scale = mesher::scale::WorldScale::default();
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        let mut failures: Vec<String> = Vec::new();

        // Fixture path: TILE_FENCE / TILE_GROUND fake ids.
        let mut map = mesher::chunk::ChunkMap::new(scale);
        for cx in 0..6 {
            map.add_chunk([cx, 0], 1);
        }
        for ((x, y), _) in yard() {
            map.set_global_block(
                x,
                y,
                0,
                mesher::block::block_for_tile(mesher::block::TILE_FENCE),
            );
        }
        for x in 0..64 {
            for y in 0..8 {
                if map.block_at(x, y, 0).is_air() {
                    map.set_global_block(
                        x,
                        y,
                        0,
                        mesher::block::block_for_tile(mesher::block::TILE_GROUND),
                    );
                }
            }
        }
        let fixture_scene =
            extend_prop_scene_with_terrain(&mut map, &dir, scale, &empty)
                .expect("fixture extend");
        let fixture_models = check_scene(&fixture_scene, "fixture", &mut failures);
        for ((x, y), dirs) in yard() {
            let want = if dirs.is_empty() {
                mesher::block::block_for_tile(mesher::block::TILE_FENCE).id
            } else {
                mesher::block::block_for_tile(mesher::block::TILE_GROUND).id
            };
            assert_eq!(
                map.block_at(x, y, 0).id, want,
                "fixture suppression at ({x}, {y})"
            );
        }

        // Wire path: wire ids 1000 = t_grass, 1001 =
        // t_chainfence, resolved through material_ids.
        let grass = mesher::block::Block {
            id: 1000,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        };
        let fence = mesher::block::Block {
            id: 1001,
            ..grass
        };
        let build_wire_map = || {
            let mut m = mesher::chunk::ChunkMap::new(scale);
            for cx in 0..6 {
                m.add_chunk([cx, 0], 1);
            }
            for x in 0..64 {
                for y in 0..8 {
                    m.set_global_block(x, y, 0, grass);
                }
            }
            for ((x, y), _) in yard() {
                m.set_global_block(x, y, 0, fence);
            }
            m
        };
        let wire = crate::wire::WireScene {
            map: std::sync::Arc::new(build_wire_map()),
            min_game_z: 0,
            props: Some(empty.clone()),
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                [(1000u32, "t_grass".to_string()), (1001, "t_chainfence".to_string())]
                    .into_iter()
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            // Conditional cutaway (main): this hermetic scene
            // derives no roof cuts.
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        };
        let mut wmap2 = build_wire_map();
        let wire_scene =
            extend_prop_scene_with_wire_terrain(&mut wmap2, &wire, &dir, scale, &empty)
                .expect("wire extend");
        let wire_models = check_scene(&wire_scene, "wire", &mut failures);
        for ((x, y), dirs) in yard() {
            let want = if dirs.is_empty() { 1001 } else { 1000 };
            assert_eq!(
                wmap2.block_at(x, y, 0).id, want,
                "wire suppression at ({x}, {y})"
            );
        }

        // Both paths compose the SAME models per tile.
        assert_eq!(
            fixture_models.len(),
            wire_models.len(),
            "fixture/wire placement counts differ"
        );
        for (tile, m) in &fixture_models {
            let w = &wire_models[tile];
            assert!(
                m.size == w.size && m.voxels == w.voxels && m.palette == w.palette,
                "tile {tile:?}: fixture and wire compositions differ"
            );
        }

        assert!(
            failures.is_empty(),
            "fence continuity failures ({}):\n{}",
            failures.len(),
            failures.join("\n")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}


#[cfg(test)]
mod tree_top_gate {
    //! Regression gate (2026-12-08): a seated tree model
    //! clears the treetop roof slab the column builder
    //! stamped above it. The slab (`t_treetop` /
    //! `t_treetop_evergreen`, a tree def's `roof_result`) has
    //! no material in the pack — Ultica defines no treetop
    //! sprite — so it rendered as a flat palette-colour
    //! (neon-green) cube hiding the fine model's canopy top
    //! whenever the roof level was visible. The model IS the
    //! canopy; the slab is redundant wherever a tree model
    //! exists for the tile (seated or masked out), and stays
    //! only where the block above is a real roof. A tree
    //! with no model has no placement and keeps its slab.

    use super::*;

    #[test]
    fn seated_tree_clears_its_treetop_slab_only() {
        let scale = mesher::scale::WorldScale::default();
        let block = |id: u32| mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        };
        // 1000 t_grass, 1002 the tree, 1003 its treetop roof,
        // 1004 a real roof (not a tree roof id).
        let mut map = mesher::chunk::ChunkMap::new(scale);
        map.add_chunk([0, 0], 2);
        map.set_global_block(0, 0, 0, block(1000));
        // Seated tree at (2, 2): full column + treetop slab
        // at the base of the level above (bz 3).
        for bz in 0..3 {
            map.set_global_block(2, 2, bz, block(1002));
        }
        map.set_global_block(2, 2, 3, block(1003));
        // Masked-out tree at (5, 2): base aired by the
        // cutaway/mask, so its model is skipped — and its
        // treetop slab must clear too, or it floats as a
        // green cube over the hidden tile.
        map.set_global_block(5, 2, 3, block(1003));
        // Tree under a real roof at (8, 2): the block above
        // is not a tree roof id and must not be cleared.
        for bz in 0..3 {
            map.set_global_block(8, 2, bz, block(1002));
        }
        map.set_global_block(8, 2, 3, block(1004));

        let wire = crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: None,
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                [(1000u32, "t_grass".to_string())].into_iter().collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: [1003u32].into_iter().collect(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        };
        let model = crate::materials::PropModelData {
            size: [2, 4, 2],
            palette: vec![[40, 120, 40]],
            emissive_palette: Vec::new(),
            voxels: vec![0; 2 * 4 * 2],
        };
        let placement = |x: i32| FurniturePlacement {
            x,
            y: 2,
            level: 0,
            furn_id: 1,
            quarter_turns: 0,
        };
        let trees = crate::frame::PropScene {
            models: vec![(1, model)],
            placements: vec![placement(2), placement(5), placement(8)],
            ground_placements: Vec::new(),
        };
        let prep = prep_prop_spec(&trees, &mut None);
        let mut layer = FineLayer::new(
            scale.blocks_per_z_level as i32 * mesher::fine::FINE,
        );
        stamp_wire_standing_into(
            &mut map,
            &mut layer,
            &wire,
            &trees,
            &prep,
            scale,
            WireStandingKind::Tree,
        )
            .expect("tree stamp");

        assert!(
            map.block_at(2, 2, 3).is_air(),
            "seated tree's treetop slab is cleared (got id {})",
            map.block_at(2, 2, 3).id
        );
        assert!(
            map.block_at(5, 2, 3).is_air(),
            "masked-out tree's treetop slab clears too (got id {})",
            map.block_at(5, 2, 3).id
        );
        assert_eq!(
            map.block_at(8, 2, 3).id, 1004,
            "a real roof above a tree is never cleared"
        );
        assert_eq!(
            map.block_at(2, 2, 0).id, 1000,
            "seated tree still stands on the grass slab"
        );
    }
}

#[cfg(test)]
mod terrain_fine_gate {
    //! Regression gate (2026-12-24, Joey: "add a fine model
    //! for them"): the three coarse-block tiles from the
    //! fence-row capture (elevator controls, paper wall,
    //! water cube — resolved material ids, so the sibling
    //! aliases t_elevator_control_no_roof / t_paper_brood /
    //! t_saltwater_cube seat through their donors) seat
    //! their Standing fine models on the wire path, and a
    //! fencegate tile in a fence row composes with the row
    //! (connection mask over the fence FAMILY, not only the
    //! same material — the gate used to be mask-0 isolated
    //! in its own material group and kept its coarse
    //! column). Ordinary wall terrain keeps its coarse
    //! fill: general standing-terrain seating is not this
    //! lane.
    use super::*;
    use std::path::PathBuf;

    fn box_hex(w: usize, h: usize, d: usize) -> String {
        vec!["0000"; w * h * d].concat()
    }

    fn fixture_table() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engine_terrain_fine_gate_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        // (id, kind, size) — kind None = no model entry.
        let mats: [(&str, Option<(&str, [usize; 3])>); 7] = [
            ("t_grass", None),
            ("t_fence_season_spring", Some(("fence", [32, 28, 32]))),
            ("t_fencegate_c_season_spring", Some(("fence", [32, 28, 32]))),
            ("t_elevator_control", Some(("standing", [32, 42, 32]))),
            ("t_paper", Some(("standing", [32, 64, 32]))),
            ("t_water_cube", Some(("standing", [32, 64, 32]))),
            ("t_wall", Some(("standing", [32, 96, 32]))),
        ];
        let mat_json: Vec<String> = mats
            .iter()
            .enumerate()
            .map(|(i, (id, _))| {
                format!(
                    r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{i},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
                )
            })
            .collect();
        let model_json: Vec<String> = mats
            .iter()
            .enumerate()
            .filter_map(|(i, (_, m))| {
                m.map(|(kind, [w, h, d])| {
                    format!(
                        r#"{{"material_index":{i},"kind":"{kind}","size":[{w},{h},{d}],"palette":[[120,120,120]],"voxels":"{}"}}"#,
                        box_hex(w, h, d)
                    )
                })
            })
            .collect();
        let json = format!(
            r#"{{"version":2,"materials":[{}],"macros":[],"models":[{}]}}"#,
            mat_json.join(","),
            model_json.join(",")
        );
        std::fs::write(dir.join("materials.json"), json).unwrap();
        dir
    }

    #[test]
    fn standing_terrain_and_gate_seat_fine_models() {
        let dir = fixture_table();
        let scale = mesher::scale::WorldScale::default();
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        // Wire ids: 1000 grass, 1001 fence, 1002 gate,
        // 1003 elevator, 1004 paper, 1005 water, 1006 wall.
        let names = [
            "t_grass",
            "t_fence_season_spring",
            "t_fencegate_c_season_spring",
            "t_elevator_control",
            "t_paper",
            "t_water_cube",
            "t_wall",
        ];
        let block = |id: u32| mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        };
        let mut map = mesher::chunk::ChunkMap::new(scale);
        map.add_chunk([0, 0], 1);
        map.add_chunk([1, 0], 1);
        for x in 0..20 {
            for y in 0..10 {
                map.set_global_block(x, y, 0, block(1000));
            }
        }
        let column = |map: &mut mesher::chunk::ChunkMap, x: i32, y: i32, id: u32| {
            for bz in 0..3 {
                map.set_global_block(x, y, bz, block(id));
            }
        };
        // Fence row with a gate in the middle.
        for x in 2..=6 {
            column(&mut map, x, 2, if x == 4 { 1002 } else { 1001 });
        }
        column(&mut map, 2, 5, 1003); // elevator
        for x in 5..=7 {
            column(&mut map, x, 5, 1004); // paper E-W run
        }
        for y in 5..=7 {
            column(&mut map, 10, y, 1004); // paper N-S run
        }
        column(&mut map, 13, 5, 1005); // water cube
        column(&mut map, 15, 5, 1006); // wall control
        let wire = crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: Some(empty.clone()),
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (1000 + i as u32, n.to_string()))
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        };
        let scene = extend_prop_scene_with_wire_terrain(&mut map, &wire, &dir, scale, &empty)
            .expect("wire extend");
        let at = |x: i32, y: i32| scene.placements.iter().find(|p| p.x == x && p.y == y);
        assert!(at(4, 2).is_some(), "gate in fence row seats a fine model");
        assert!(at(2, 5).is_some(), "elevator controls seat a fine model");
        assert!(at(13, 5).is_some(), "water cube seats a fine model");
        assert!(at(15, 5).is_none(), "ordinary wall keeps its coarse fill");
        let ew = at(6, 5).expect("paper E-W placement");
        assert_eq!(ew.quarter_turns, 0, "paper E-W run unrotated");
        let ns = at(10, 6).expect("paper N-S placement");
        assert_eq!(ns.quarter_turns, 1, "paper N-S run rotated to the run");
        // Suppression: panel/paper slab becomes ground,
        // water slab keeps its own block, fill above aired.
        assert_eq!(map.block_at(2, 5, 0).id, 1000, "elevator slab is ground");
        assert_eq!(map.block_at(6, 5, 0).id, 1000, "paper slab is ground");
        assert_eq!(map.block_at(13, 5, 0).id, 1005, "water slab keeps water");
        for (x, y) in [(4, 2), (2, 5), (6, 5), (13, 5)] {
            assert!(
                map.block_at(x, y, 1).is_air() && map.block_at(x, y, 2).is_air(),
                "coarse fill above slab aired at ({x}, {y})"
            );
        }
        assert_eq!(map.block_at(15, 5, 2).id, 1006, "wall column untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod panel_orientation_gate {
    //! B1+B2 prototype gate (2026-12-24, Joey D1/D2/D6):
    //! card readers + controls seat fine models on the wire
    //! path and face away from their mounting wall
    //! (wall-adjacency inference, room-side tiebreak, fixed
    //! south fallback). Quarter-turn convention (fine
    //! stamper): model front (+z, south) at turns 0, then
    //! 1 = west, 2 = north, 3 = east.
    use super::*;
    use std::path::PathBuf;

    fn fixture_table(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engine_panel_orientation_gate_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        let mats: [(&str, Option<(&str, [usize; 3])>); 8] = [
            ("t_floor", None),
            ("t_grass", None),
            ("t_wall", Some(("standing", [32, 96, 32]))),
            ("t_card_science", Some(("standing", [32, 48, 32]))),
            ("t_card_science_security_magenta", Some(("standing", [32, 42, 32]))),
            ("t_gates_control_brick", Some(("standing", [32, 34, 32]))),
            ("t_intercom", Some(("standing", [32, 48, 32]))),
            ("t_elevator_control", Some(("standing", [32, 42, 32]))),
        ];
        let mat_json: Vec<String> = mats
            .iter()
            .enumerate()
            .map(|(i, (id, _))| {
                format!(
                    r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{i},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
                )
            })
            .collect();
        let model_json: Vec<String> = mats
            .iter()
            .enumerate()
            .filter_map(|(i, (_, m))| {
                m.map(|(kind, [w, h, d])| {
                    format!(
                        r#"{{"material_index":{i},"kind":"{kind}","size":[{w},{h},{d}],"palette":[[120,120,120]],"voxels":"{}"}}"#,
                        // Card reader fixture is a mounted
                        // plate (Panel A: empty below y18),
                        // so cutaway stub clipping is
                        // exercised against the real mount.
                        if mats[i].0 == "t_card_science" {
                            let mut v = vec!["ffff"; w * h * d];
                            for y in 18..h {
                                for z in 4..10 {
                                    for x in 1..31 {
                                        v[(y * d + z) * w + x] = "0000";
                                    }
                                }
                            }
                            v.concat()
                        } else {
                            vec!["0000"; w * h * d].concat()
                        }
                    )
                })
            })
            .collect();
        std::fs::write(
            dir.join("materials.json"),
            format!(
                r#"{{"version":2,"materials":[{}],"macros":[],"models":[{}]}}"#,
                mat_json.join(","),
                model_json.join(",")
            ),
        )
        .unwrap();
        dir
    }

    const FLOOR: u32 = 1000;
    const WALL: u32 = 1002;
    const CARD: u32 = 1003;
    const CARD_MAGENTA: u32 = 1004;
    const WINCH: u32 = 1005;
    const INTERCOM: u32 = 1006;
    const ELEVATOR: u32 = 1007;

    fn block(id: u32) -> mesher::block::Block {
        mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        }
    }

    fn column(map: &mut mesher::chunk::ChunkMap, x: i32, y: i32, id: u32) {
        for bz in 0..3 {
            map.set_global_block(x, y, bz, block(id));
        }
    }

    fn stub_wall(map: &mut mesher::chunk::ChunkMap, x: i32, y: i32) {
        let mut stub = block(WALL);
        stub.color[3] = mesher::block::CUT_STUB_ALPHA;
        map.set_global_block(x, y, 0, stub);
        map.set_global_block(x, y, 1, mesher::block::Block::AIR);
        map.set_global_block(x, y, 2, mesher::block::Block::AIR);
    }

    fn build_map() -> mesher::chunk::ChunkMap {
        let scale = mesher::scale::WorldScale::default();
        let mut map = mesher::chunk::ChunkMap::new(scale);
        for cx in 0..3 {
            for cy in 0..2 {
                map.add_chunk([cx, cy], 1);
            }
        }
        for x in 0..28 {
            for y in 0..16 {
                map.set_global_block(x, y, 0, block(FLOOR));
            }
        }
        // Four wall orientations (reader, wall): face away.
        column(&mut map, 2, 2, CARD);
        column(&mut map, 2, 1, WALL); // wall N -> face S (0)
        column(&mut map, 6, 2, CARD_MAGENTA);
        column(&mut map, 6, 3, WALL); // wall S -> face N (2)
        column(&mut map, 10, 2, WINCH);
        column(&mut map, 9, 2, WALL); // wall W -> face E (3)
        column(&mut map, 14, 2, INTERCOM);
        column(&mut map, 15, 2, WALL); // wall E -> face W (1)
        // Corner: walls N+E -> face S (deterministic tiebreak).
        column(&mut map, 18, 2, CARD);
        column(&mut map, 18, 1, WALL);
        column(&mut map, 19, 2, WALL);
        // Freestanding: fixed south fallback.
        column(&mut map, 22, 2, CARD);
        // Corridor: walls N+S -> face E along the corridor.
        column(&mut map, 25, 2, CARD);
        column(&mut map, 25, 1, WALL);
        column(&mut map, 25, 3, WALL);
        // Elevator control joins panel inference: wall S -> N.
        column(&mut map, 2, 6, ELEVATOR);
        column(&mut map, 2, 7, WALL);
        // Cutaway: reader whose mounting wall (N) is stubbed.
        column(&mut map, 6, 6, CARD);
        stub_wall(&mut map, 6, 5);
        // Wall control: never seats.
        column(&mut map, 10, 6, WALL);
        map
    }

    fn wire() -> crate::wire::WireScene {
        let scale = mesher::scale::WorldScale::default();
        let names = [
            "t_floor",
            "t_grass",
            "t_wall",
            "t_card_science",
            "t_card_science_security_magenta",
            "t_gates_control_brick",
            "t_intercom",
            "t_elevator_control",
        ];
        crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: None,
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (1000 + i as u32, n.to_string()))
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        }
    }

    #[test]
    fn panels_seat_and_face_away_from_mounting_wall() {
        let dir = fixture_table("orient");
        let scale = mesher::scale::WorldScale::default();
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        let mut map = build_map();
        let scene = extend_prop_scene_with_wire_terrain(&mut map, &wire(), &dir, scale, &empty)
            .expect("wire extend");
        let turns_at = |x: i32, y: i32| {
            scene
                .placements
                .iter()
                .find(|p| p.x == x && p.y == y)
                .map(|p| p.quarter_turns)
        };
        assert_eq!(turns_at(2, 2), Some(0), "wall N: reader faces south");
        assert_eq!(turns_at(6, 2), Some(2), "wall S: reader faces north");
        assert_eq!(turns_at(10, 2), Some(3), "wall W: winch faces east");
        assert_eq!(turns_at(14, 2), Some(1), "wall E: intercom faces west");
        assert_eq!(turns_at(18, 2), Some(0), "corner N+E: faces south");
        assert_eq!(turns_at(22, 2), Some(0), "freestanding: fixed south");
        assert_eq!(turns_at(25, 2), Some(3), "corridor N+S walls: faces east");
        assert_eq!(turns_at(2, 6), Some(2), "elevator panel inference");
        assert_eq!(turns_at(10, 6), None, "ordinary wall keeps coarse fill");
        // Suppression: reader slab dressed as floor, fill aired.
        assert_eq!(map.block_at(2, 2, 0).id, FLOOR, "reader slab is floor");
        assert!(map.block_at(2, 2, 1).is_air(), "reader fill aired");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn panel_cutaway_modes_stub_full_drop() {
        // Joey D6 (2026-12-25): Full is the default; env
        // still overrides to stub/drop.
        assert_eq!(PanelCutawayMode::parse(None), PanelCutawayMode::Full);
        assert_eq!(PanelCutawayMode::parse(Some("full")), PanelCutawayMode::Full);
        assert_eq!(PanelCutawayMode::parse(Some("stub")), PanelCutawayMode::Stub);
        assert_eq!(PanelCutawayMode::parse(Some("drop")), PanelCutawayMode::Drop);
        let dir = fixture_table("cutaway");
        let scale = mesher::scale::WorldScale::default();
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        // Reader at (6,6), mounting wall stubbed at (6,5).
        // Panel A plate mounts at y18, stub clips at y20:
        // the plate is essentially above the stub, so Stub
        // chops it away entirely (no 2-voxel strip floating
        // on the stub top). Floor-standing cabinets still
        // truncate under Stub (their base is below y20).
        for (mode, want_placement, want_max_h) in [
            (PanelCutawayMode::Stub, false, None),
            (PanelCutawayMode::Full, true, Some(48u32)),
            (PanelCutawayMode::Drop, false, None),
        ] {
            let mut map = build_map();
            let (scene, _lod_stats) = extend_prop_scene_with_wire_terrain_mode(
                &mut map,
                &wire(),
                &dir,
                scale,
                &empty,
                mode,
                false,
                None,
            )
            .expect("wire extend");
            let p = scene.placements.iter().find(|p| p.x == 6 && p.y == 6);
            assert_eq!(p.is_some(), want_placement, "{mode:?}: placement presence");
            if let (Some(p), Some(max_h)) = (p, want_max_h) {
                let model = scene
                    .models
                    .iter()
                    .find(|(id, _)| *id == p.furn_id)
                    .map(|(_, m)| m)
                    .expect("placement model");
                assert!(
                    model.size[1] <= max_h,
                    "{mode:?}: model height {} > {max_h}",
                    model.size[1]
                );
                assert_eq!(p.quarter_turns, 0, "{mode:?}: stub wall still orients");
            }
            // Every mode: no coarse reader column remains.
            assert_eq!(map.block_at(6, 6, 0).id, FLOOR, "{mode:?}: slab floor");
            assert!(map.block_at(6, 6, 1).is_air(), "{mode:?}: fill aired");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}


#[cfg(test)]
mod b5_posts_gate {
    use super::*;

    #[test]
    fn b5_allowlist_seats_and_is_not_panel() {
        assert_eq!(POST_TERRAIN_MODEL_IDS.len(), 17);
        for id in POST_TERRAIN_MODEL_IDS {
            assert!(!is_panel_terrain_id(id), "{id} must not take panel cutaway");
        }
        // Neighbour batches stay out.
        for id in ["t_wall", "t_gutter_downspout", "t_gutter"] {
            assert!(!POST_TERRAIN_MODEL_IDS.contains(&id));
        }
    }
}

#[cfg(test)]
mod b4_machines_gate {
    use super::*;

    #[test]
    fn b4_allowlist_seats_and_orientation() {
        assert_eq!(MACHINE_TERRAIN_MODEL_IDS.len(), 14);
        for id in MACHINE_TERRAIN_MODEL_IDS {
            assert!(!is_panel_terrain_id(id), "{id} must not take panel cutaway");
            assert!(!POST_TERRAIN_MODEL_IDS.contains(&id), "{id} not B5");
        }
        // Directional machines face away from mounting
        // wall (panel inference); radial ones fixed.
        for id in ["t_sai_box", "t_gas_pump", "t_slot_machine", "t_ticket_vendor"] {
            assert!(is_machine_directional_id(id), "{id} directional");
        }
        for id in ["t_conveyor", "t_vat", "t_current_trans", "t_lgtn_arrest"] {
            assert!(!is_machine_directional_id(id), "{id} radial/run-axis");
        }
        // Wall to the north -> face south (turns 0);
        // wall to the south -> face north (turns 2).
        let wall = PanelNeighbour { wall: true, ..Default::default() };
        let open = PanelNeighbour { open: true, enclosed: true, ..Default::default() };
        assert_eq!(panel_quarter_turns([wall, open, open, open]), 0);
        assert_eq!(panel_quarter_turns([open, open, wall, open]), 2);
    }
}

#[cfg(test)]
mod d3_machinery_gate {
    use super::*;

    #[test]
    fn d3_allowlist_seats_and_orientation() {
        assert_eq!(D3_TERRAIN_MODEL_IDS.len(), 5);
        for id in D3_TERRAIN_MODEL_IDS {
            assert!(!is_panel_terrain_id(id), "{id} must not take panel cutaway");
            assert!(!MACHINE_TERRAIN_MODEL_IDS.contains(&id), "{id} not B4");
        }
        // Machines face the room; brick base is radial.
        for id in ["t_nanofab_body", "t_cvdbody", "t_milking_machine", "t_nuclear_reactor"] {
            assert!(is_machine_directional_id(id), "{id} directional");
        }
        assert!(!is_machine_directional_id("t_brick_oven_base"));
    }
}

#[cfg(test)]
mod flat_quality_seating_gate {
    //! Flat-terrain quality integration (2026-12-28):
    //! the 59 non-D3 donor ids seat shaped models / slab
    //! surfaces instead of coarse columns. Behavioural:
    //! fungus mound seats, portcullis seats indoors
    //! (barrier fence, no grass), broken metal floor
    //! keeps its own slab with the column aired and no
    //! placement, earth ramp pair orients by partner,
    //! heli water volume keeps its metal slab, curtains
    //! face the room as a panel, folded wall rotates to
    //! its run, plain wall column untouched.
    use super::*;
    use std::path::PathBuf;

    fn fixture_table() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engine_flat_quality_seating_gate_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        let mats: [(&str, Option<(&str, [usize; 3])>); 13] = [
            ("t_floor", None),
            ("t_wall", Some(("standing", [32, 96, 32]))),
            ("t_fungus_colony", Some(("standing", [32, 30, 32]))),
            ("t_portcullis", Some(("fence", [32, 84, 32]))),
            ("t_broken_metal_floor", Some(("ground", [32, 10, 32]))),
            ("t_earth_ramp_up_low", Some(("standing", [32, 34, 32]))),
            ("t_earth_ramp_up_high", Some(("standing", [32, 64, 32]))),
            ("t_sunkenhelicopter_floor", Some(("standing", [32, 64, 32]))),
            ("t_vitrified_curtains", Some(("standing", [32, 64, 32]))),
            ("t_folded_wall", Some(("standing", [32, 64, 32]))),
            ("t_gate_metal_c", Some(("fence", [32, 28, 32]))),
            ("t_floor_warped", Some(("standing", [32, 8, 32]))),
            ("t_nm_floor_bone", Some(("standing", [32, 9, 32]))),
        ];
        let mat_json: Vec<String> = mats
            .iter()
            .enumerate()
            .map(|(i, (id, _))| format!(
                r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{i},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
            ))
            .collect();
        let model_json: Vec<String> = mats
            .iter()
            .enumerate()
            .filter_map(|(i, (_, m))| m.map(|(kind, [w, h, d])| format!(
                r#"{{"material_index":{i},"kind":"{kind}","size":[{w},{h},{d}],"palette":[[120,120,120]],"voxels":"{}"}}"#,
                vec!["0000"; w * h * d].concat()
            )))
            .collect();
        std::fs::write(
            dir.join("materials.json"),
            format!(
                r#"{{"version":2,"materials":[{}],"macros":[],"models":[{}]}}"#,
                mat_json.join(","),
                model_json.join(",")
            ),
        )
        .unwrap();
        dir
    }

    #[test]
    fn flat_quality_ids_seat_instead_of_columns() {
        let dir = fixture_table();
        let scale = mesher::scale::WorldScale::default();
        let mut map = mesher::chunk::ChunkMap::new(scale);
        for cx in 0..3 {
            map.add_chunk([cx, 0], 1);
        }
        let block = |id: u32| mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        };
        for x in 0..28 {
            for y in 0..16 {
                map.set_global_block(x, y, 0, block(1000));
            }
        }
        let column = |map: &mut mesher::chunk::ChunkMap, x: i32, y: i32, id: u32| {
            for bz in 0..3 {
                map.set_global_block(x, y, bz, block(id));
            }
        };
        column(&mut map, 2, 2, 1002); // fungus
        column(&mut map, 4, 2, 1003); // portcullis, walls E/W, no grass
        column(&mut map, 3, 2, 1001);
        column(&mut map, 5, 2, 1001);
        column(&mut map, 6, 2, 1004); // broken metal floor
        column(&mut map, 8, 2, 1005); // earth ramp low
        column(&mut map, 8, 1, 1006); // earth ramp high (partner N)
        column(&mut map, 10, 2, 1007); // heli floor
        column(&mut map, 12, 2, 1008); // curtains, wall N
        column(&mut map, 12, 1, 1001);
        column(&mut map, 14, 2, 1009); // folded wall run N-S
        column(&mut map, 14, 3, 1009);
        column(&mut map, 16, 2, 1001); // wall control
        column(&mut map, 18, 2, 1010); // metal gate, walls E/W
        column(&mut map, 17, 2, 1001);
        column(&mut map, 19, 2, 1001);
        column(&mut map, 21, 2, 1011); // warped floor relief
        column(&mut map, 23, 2, 1012); // bone floor relief
        let names = [
            "t_floor", "t_wall", "t_fungus_colony", "t_portcullis",
            "t_broken_metal_floor", "t_earth_ramp_up_low",
            "t_earth_ramp_up_high", "t_sunkenhelicopter_floor",
            "t_vitrified_curtains", "t_folded_wall", "t_gate_metal_c",
            "t_floor_warped", "t_nm_floor_bone",
        ];
        let wire = crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: None,
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                names.iter().enumerate()
                    .map(|(i, n)| (1000 + i as u32, n.to_string()))
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        };
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        let (scene, _lod_stats) = extend_prop_scene_with_wire_terrain_mode(
            &mut map,
            &wire,
            &dir,
            scale,
            &empty,
            PanelCutawayMode::Full,
            false,
            None,
        )
        .expect("wire extend");
        let placed = |x: i32, y: i32| {
            scene.placements.iter().find(|p| p.x == x && p.y == y)
        };
        for (x, y, what) in [
            (2, 2, "fungus mound seats"),
            (4, 2, "portcullis seats indoors"),
            (8, 2, "earth ramp low seats"),
            (8, 1, "earth ramp high seats"),
            (10, 2, "heli water volume seats"),
            (12, 2, "curtains seat"),
            (14, 2, "folded wall seats"),
            (18, 2, "metal gate seats indoors"),
            (21, 2, "warped floor relief seats"),
            (23, 2, "bone floor relief seats"),
        ] {
            assert!(placed(x, y).is_some(), "{what}");
            assert!(map.block_at(x, y, 1).is_air(), "{what}: fill aired");
        }
        // Broken metal floor: slab surface, no placement,
        // own slab kept, column aired.
        assert!(placed(6, 2).is_none(), "broken floor: no model placement");
        assert_eq!(map.block_at(6, 2, 0).id, 1004, "broken floor keeps slab");
        assert!(map.block_at(6, 2, 1).is_air(), "broken floor fill aired");
        // Floor relief keeps its own slab (tinted donor
        // floor under the relief model), like the heli.
        assert_eq!(map.block_at(21, 2, 0).id, 1011, "warped floor keeps slab");
        assert_eq!(map.block_at(23, 2, 0).id, 1012, "bone floor keeps slab");
        // Heli keeps its own metal slab under the water.
        assert_eq!(map.block_at(10, 2, 0).id, 1007, "heli keeps slab");
        // Fungus slab dressed as ground.
        assert_eq!(map.block_at(2, 2, 0).id, 1000, "fungus slab dressed");
        // Earth ramp low: partner north -> slope rises
        // north at turns 0. Curtains: wall north -> face
        // south (turns 0). Folded wall N-S run -> turns 1.
        assert_eq!(placed(8, 2).unwrap().quarter_turns, 0, "ramp partner axis");
        assert_eq!(placed(12, 2).unwrap().quarter_turns, 0, "curtains face room");
        assert_eq!(placed(14, 2).unwrap().quarter_turns, 1, "folded run axis");
        // Plain wall column untouched (wall-line programme
        // not started).
        assert!(placed(16, 2).is_none(), "wall does not seat");
        assert_eq!(map.block_at(16, 2, 2).id, 1001, "wall column kept");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod ground_fill_slab_gate {
    //! Ground-model fill columns (2026-12-29, the
    //! "trashcan duplicate column"): a terrain def whose
    //! pack model kind is Ground but whose def lacks
    //! FLAT/SWIMMABLE/LIQUID (t_manhole, t_grate, pits,
    //! railroad tracks, ramps -- 56 ids in the live pack)
    //! is filled to the whole z-level by build_columns'
    //! fill rule, and ordinary Ground models are not
    //! seated by the wire extension, so nothing aired
    //! the fill: the manhole in the street scene rendered
    //! as a full-height coarse column in front of the
    //! (correct) f_trashcan fine model. The extension
    //! must air above-slab fill for Ground-kind tiles,
    //! keeping their own slab, exactly as the
    //! FLAT_QUALITY_SLAB_IDS allowlist already did for
    //! four ids. Controls: t_rock (Ground kind but a
    //! WALL underground fill) keeps its column, t_wall
    //! keeps its column, a furniture placement passes
    //! through untouched.
    use super::*;
    use std::path::PathBuf;

    fn fixture_table() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engine_ground_fill_slab_gate_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        let mats: [(&str, Option<(&str, [usize; 3])>); 6] = [
            ("t_floor", None),
            ("t_manhole", Some(("ground", [32, 10, 32]))),
            ("t_grate", Some(("ground", [32, 10, 32]))),
            ("t_rock", Some(("ground", [32, 10, 32]))),
            ("t_wall", Some(("standing", [32, 96, 32]))),
            ("t_sidewalk", Some(("ground", [32, 10, 32]))),
        ];
        let mat_json: Vec<String> = mats
            .iter()
            .enumerate()
            .map(|(i, (id, _))| format!(
                r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{i},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
            ))
            .collect();
        let model_json: Vec<String> = mats
            .iter()
            .enumerate()
            .filter_map(|(i, (_, m))| m.map(|(kind, [w, h, d])| format!(
                r#"{{"material_index":{i},"kind":"{kind}","size":[{w},{h},{d}],"palette":[[120,120,120]],"voxels":"{}"}}"#,
                vec!["0000"; w * h * d].concat()
            )))
            .collect();
        std::fs::write(
            dir.join("materials.json"),
            format!(
                r#"{{"version":2,"materials":[{}],"macros":[],"models":[{}]}}"#,
                mat_json.join(","),
                model_json.join(",")
            ),
        )
        .unwrap();
        dir
    }

    #[test]
    fn ground_kind_fill_airs_above_slab() {
        let dir = fixture_table();
        let scale = mesher::scale::WorldScale::default();
        let mut map = mesher::chunk::ChunkMap::new(scale);
        map.add_chunk([0, 0], 1);
        let block = |id: u32| mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        };
        for x in 0..16 {
            for y in 0..16 {
                map.set_global_block(x, y, 0, block(1000));
            }
        }
        // Fill-rule columns (bz0..=2), as build_columns
        // stamps a non-FLAT def.
        let column = |map: &mut mesher::chunk::ChunkMap, x: i32, id: u32| {
            for bz in 0..3 {
                map.set_global_block(x, 2, bz, block(id));
            }
        };
        column(&mut map, 2, 1001); // t_manhole
        column(&mut map, 4, 1002); // t_grate
        column(&mut map, 6, 1003); // t_rock (fill control)
        column(&mut map, 8, 1004); // t_wall (standing control)
        map.set_global_block(10, 2, 0, block(1005)); // t_sidewalk slab
        let names = [
            "t_floor", "t_manhole", "t_grate", "t_rock", "t_wall",
            "t_sidewalk",
        ];
        let wire = crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: None,
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                names.iter().enumerate()
                    .map(|(i, n)| (1000 + i as u32, n.to_string()))
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        };
        // A modelled furniture placement on the sidewalk
        // tile (the f_trashcan neighbour): the extension
        // must pass it through untouched.
        let props = crate::frame::PropScene {
            models: vec![(7, crate::materials::PropModelData {
                size: [2, 4, 2],
                palette: vec![[40, 120, 40]],
                emissive_palette: Vec::new(),
                voxels: vec![0; 2 * 4 * 2],
            })],
            placements: vec![FurniturePlacement {
                x: 10,
                y: 2,
                level: 0,
                furn_id: 7,
                quarter_turns: 0,
            }],
            ground_placements: Vec::new(),
        };
        let (scene, _lod_stats) = extend_prop_scene_with_wire_terrain_mode(
            &mut map,
            &wire,
            &dir,
            scale,
            &props,
            PanelCutawayMode::Full,
            false,
            None,
        )
        .expect("wire extend");
        for (x, id, what) in [
            (2, 1001, "t_manhole"),
            (4, 1002, "t_grate"),
        ] {
            assert_eq!(map.block_at(x, 2, 0).id, id, "{what} keeps its slab");
            assert!(map.block_at(x, 2, 1).is_air(), "{what} fill aired bz1");
            assert!(map.block_at(x, 2, 2).is_air(), "{what} fill aired bz2");
            assert!(
                scene.placements.iter().all(|p| p.x != x),
                "{what}: no model placement"
            );
        }
        // Underground/wall fill controls keep their columns.
        assert_eq!(map.block_at(6, 2, 2).id, 1003, "t_rock column kept");
        assert_eq!(map.block_at(8, 2, 2).id, 1004, "t_wall column kept");
        // Sidewalk slab and the furniture placement survive.
        assert_eq!(map.block_at(10, 2, 0).id, 1005, "sidewalk slab kept");
        assert_eq!(scene.placements.len(), 1, "furniture placement kept");
        assert_eq!(scene.placements[0].furn_id, 7);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod b6_vegetation_gate {
    use super::*;

    #[test]
    fn b6_allowlist_seats_and_is_not_panel() {
        assert_eq!(VEG_TERRAIN_MODEL_IDS.len(), 16);
        for id in VEG_TERRAIN_MODEL_IDS {
            assert!(!is_panel_terrain_id(id), "{id} must not take panel cutaway");
            assert!(!POST_TERRAIN_MODEL_IDS.contains(&id), "{id} not B5");
        }
        // B10 ground clay stays out; neighbour batches out.
        for id in ["t_clay", "t_wall", "t_water_pump"] {
            assert!(!VEG_TERRAIN_MODEL_IDS.contains(&id));
        }
    }
}

#[cfg(test)]
mod b3_gates_gate {
    use super::*;
    use std::collections::BTreeSet;

    /// West-half panel: x 0..=16 at z15, y0.
    fn half() -> materials::PropModelData {
        let mut voxels = vec![materials::PropModelData::EMPTY; 32 * 4 * 32];
        for x in 0..=16usize {
            voxels[(0 * 32 + 15) * 32 + x] = 0;
            voxels[(0 * 32 + 16) * 32 + x] = 0;
        }
        materials::PropModelData {
            size: [32, 4, 32],
            palette: vec![[200, 40, 40]],
            emissive_palette: Vec::new(),
            voxels,
        }
    }

    fn compose(
        tiles: &[(i32, i32, i32)],
        conns: &[(i32, i32, i32)],
        mode: ComposeMode,
    ) -> (Vec<(u32, materials::PropModelData)>, Vec<FurniturePlacement>) {
        let tiles: BTreeSet<_> = tiles.iter().copied().collect();
        let conns: BTreeSet<_> = conns.iter().copied().collect();
        let (mut models, mut placements, mut suppress) = (Vec::new(), Vec::new(), Vec::new());
        let mut next = 0;
        compose_fence_models(
            &half(),
            &tiles,
            &conns,
            mode,
            &BTreeSet::new(),
            &mut next,
            &mut models,
            &mut placements,
            &mut suppress,
        );
        assert_eq!(placements.len(), suppress.len());
        (models, placements)
    }

    fn solid(model: &materials::PropModelData, x: u32, z: u32) -> bool {
        model.voxels[((0 * 32 + z) * 32 + x) as usize] != materials::PropModelData::EMPTY
    }

    #[test]
    fn b3_compose_masks() {
        // Straight E-W run: full panel both halves.
        let (models, pl) = compose(&[(5, 5, 0)], &[(4, 5, 0), (6, 5, 0)], ComposeMode::Barrier);
        assert_eq!(pl.len(), 1);
        assert!(solid(&models[0].1, 2, 15) && solid(&models[0].1, 30, 15));
        // Barrier end piece: west connection only, half panel.
        let (models, pl) = compose(&[(5, 5, 0)], &[(4, 5, 0)], ComposeMode::Barrier);
        assert_eq!(pl.len(), 1);
        assert!(solid(&models[0].1, 2, 15) && !solid(&models[0].1, 30, 15));
        // Corner W+N: arms west and north, no east/south.
        let (models, _) = compose(&[(5, 5, 0)], &[(4, 5, 0), (5, 4, 0)], ComposeMode::Barrier);
        assert!(solid(&models[0].1, 2, 15));
        assert!(solid(&models[0].1, 15, 2) || solid(&models[0].1, 16, 2));
        assert!(!solid(&models[0].1, 30, 15));
        // T junction W+E+S: three arms.
        let (models, _) = compose(
            &[(5, 5, 0)],
            &[(4, 5, 0), (6, 5, 0), (5, 6, 0)],
            ComposeMode::Barrier,
        );
        assert!(solid(&models[0].1, 2, 15) && solid(&models[0].1, 30, 15));
        assert!(solid(&models[0].1, 15, 30) || solid(&models[0].1, 16, 30));
        // Isolated barrier seats full E-W; isolated legacy
        // fence keeps its coarse block (no placement).
        let (models, pl) = compose(&[(5, 5, 0)], &[], ComposeMode::Barrier);
        assert_eq!(pl.len(), 1);
        assert!(solid(&models[0].1, 2, 15) && solid(&models[0].1, 30, 15));
        let (_, pl) = compose(&[(5, 5, 0)], &[], ComposeMode::Legacy);
        assert_eq!(pl.len(), 0, "legacy isolated fence unchanged");
        // Gate leaf at a run end completes its axis, both
        // orientations; a corner gate stays mask-faithful.
        let (models, _) = compose(&[(5, 5, 0)], &[(4, 5, 0)], ComposeMode::GateLeaf);
        assert!(solid(&models[0].1, 2, 15) && solid(&models[0].1, 30, 15));
        let (models, _) = compose(&[(5, 5, 0)], &[(5, 4, 0)], ComposeMode::GateLeaf);
        assert!(solid(&models[0].1, 15, 2) || solid(&models[0].1, 16, 2));
        assert!(solid(&models[0].1, 15, 30) || solid(&models[0].1, 16, 30));
        let (models, _) = compose(&[(5, 5, 0)], &[(4, 5, 0), (5, 4, 0)], ComposeMode::GateLeaf);
        assert!(!solid(&models[0].1, 30, 15), "corner gate not completed");
    }

    #[test]
    fn b3_allowlists() {
        assert_eq!(B3_FENCE_IDS.len(), 14);
        assert_eq!(B3_STANDING_IDS.len(), 5);
        for id in B3_FENCE_IDS.iter().chain(B3_STANDING_IDS.iter()) {
            assert!(!is_panel_terrain_id(id), "{id} must not take panel cutaway");
            assert!(!PANEL_TERRAIN_MODEL_IDS.contains(id));
            assert!(!VEG_TERRAIN_MODEL_IDS.contains(id));
            assert!(!POST_TERRAIN_MODEL_IDS.contains(id));
            assert!(!MACHINE_TERRAIN_MODEL_IDS.contains(id));
        }
        // B9/B10/wall neighbours stay unseated by B3.
        for id in ["t_wall", "t_concrete", "t_curtains", "t_palisade", "t_privacy_fence"] {
            assert!(!B3_FENCE_IDS.contains(&id) && !B3_STANDING_IDS.contains(&id));
        }
        for id in B3_GATE_LEAF_IDS {
            assert!(B3_FENCE_IDS.contains(&id));
        }
        // Flat-quality pass 2 props (2026-12-28): the
        // portcullis is a gate leaf (a run-end portcullis
        // is a whole grid, never a half leaf with a
        // walk-through gap), and the lowered boom arm
        // seats as a barrier segment (its own striped
        // model, not the t_guardrail looks_like clone).
        assert!(B3_GATE_LEAF_IDS.contains(&"t_portcullis"));
        assert!(B3_FENCE_IDS.contains(&"t_boom_barrier_lowered"));
    }
}

#[cfg(test)]
mod b7_shelters_gate {
    use super::*;

    #[test]
    fn b7_allowlist_seats_and_orientation() {
        assert_eq!(SHELTER_TERRAIN_MODEL_IDS.len(), 14);
        for id in SHELTER_TERRAIN_MODEL_IDS {
            assert!(!is_panel_terrain_id(id), "{id} must not take panel cutaway");
            assert!(!POST_TERRAIN_MODEL_IDS.contains(&id), "{id} not B5");
            assert!(!MACHINE_TERRAIN_MODEL_IDS.contains(&id), "{id} not B4");
            assert!(!VEG_TERRAIN_MODEL_IDS.contains(&id), "{id} not B6");
        }
        // Directional structures face away from their
        // mounting wall / toward open floor (panel
        // inference); radial ones fixed.
        for id in [
            "t_gutter_downspout",
            "t_wooden_well",
            "t_improvised_shelter",
            "t_improvised_shelter_filled",
            "t_tarptent",
            "t_slide",
            "t_monkey_bars",
        ] {
            assert!(is_shelter_directional_id(id), "{id} directional");
        }
        for id in [
            "t_gutter",
            "t_gutter_drop",
            "t_reb_cage",
            "t_covered_well",
            "t_rootcellar",
            "t_ov_reb_cage",
            "t_ov_smreb_cage",
        ] {
            assert!(!is_shelter_directional_id(id), "{id} radial/run-axis");
        }
        // Gutter family + neighbour batches: B9/B10 and
        // wall-line ids stay unseated by this batch.
        for id in ["t_wall", "t_window", "t_clay", "t_concrete"] {
            assert!(!SHELTER_TERRAIN_MODEL_IDS.contains(&id));
        }
        // Wall north -> downspout shoe / shelter mouth
        // faces south (0); wall south -> north (2);
        // wall east -> west (1); wall west -> east (3);
        // freestanding -> fixed south fallback (0).
        let wall = PanelNeighbour { wall: true, ..Default::default() };
        let open = PanelNeighbour { open: true, enclosed: true, ..Default::default() };
        let bare = PanelNeighbour::default();
        assert_eq!(panel_quarter_turns([wall, open, open, open]), 0);
        assert_eq!(panel_quarter_turns([open, open, wall, open]), 2);
        assert_eq!(panel_quarter_turns([open, wall, open, open]), 1);
        assert_eq!(panel_quarter_turns([open, open, open, wall]), 3);
        assert_eq!(panel_quarter_turns([bare, bare, bare, bare]), 0);
        // Corner: walls north+east, room south-west ->
        // faces south or west, never into a wall.
        let t = panel_quarter_turns([wall, wall, open, open]);
        assert!(t == 0 || t == 1, "corner facing {t}");
    }
}

#[cfg(test)]
mod b11_singles_gate {
    use super::*;

    #[test]
    fn b11_allowlist_seats_and_is_not_panel() {
        assert_eq!(SINGLES_TERRAIN_MODEL_IDS.len(), 12);
        for id in SINGLES_TERRAIN_MODEL_IDS {
            assert!(!is_panel_terrain_id(id), "{id} must not take panel cutaway");
            assert!(!VEG_TERRAIN_MODEL_IDS.contains(&id), "{id} not B6");
            assert!(!MACHINE_TERRAIN_MODEL_IDS.contains(&id), "{id} not B4");
        }
        // B10 ground ramps and intact stairs stay out:
        // intact stairs seat via the GOES_UP stair scene.
        for id in ["t_ramp_up_low", "t_wood_stairs_up", "t_wall", "t_lake_bed"] {
            assert!(!SINGLES_TERRAIN_MODEL_IDS.contains(&id), "{id} stays out");
        }
    }

    #[test]
    fn b11_ramp_orientation_partner_and_family() {
        // Dirs [N, E, S, W]. Low tile: partner toward
        // model north. Partner north -> 0, east -> 1
        // (model north points east), south -> 2 (flip),
        // west -> 3.
        let none = [false; 4];
        for (d, want) in [(0usize, 0u8), (1, 1), (2, 2), (3, 3)] {
            let mut partner = none;
            partner[d] = true;
            assert_eq!(
                b11_ramp_quarter_turns("t_railroad_ramp_up_low", partner, none),
                want,
                "low partner dir {d}"
            );
            // High tile: partner toward model south.
            assert_eq!(
                b11_ramp_quarter_turns("t_railroad_ramp_up_high", partner, none),
                (want + 2) % 4,
                "high partner dir {d}"
            );
        }
        // No partner: E-W family run rotates, else NS.
        assert_eq!(
            b11_ramp_quarter_turns("t_railroad_ramp_down_low", none, [false, true, false, true]),
            1
        );
        assert_eq!(
            b11_ramp_quarter_turns("t_railroad_ramp_down_low", none, [true, false, true, false]),
            0
        );
        assert_eq!(b11_ramp_quarter_turns("t_railroad_ramp_down_high", none, none), 0);
    }
}

#[cfg(test)]
mod b8_lixa_gate {
    use super::*;

    #[test]
    fn b8_allowlist_and_orientation_classes() {
        assert_eq!(B8_TERRAIN_MODEL_IDS.len(), 10);
        for id in B8_TERRAIN_MODEL_IDS {
            assert!(!is_panel_terrain_id(id), "{id} not B1/B2 panel");
            assert!(!POST_TERRAIN_MODEL_IDS.contains(&id), "{id} not B5");
            assert!(!MACHINE_TERRAIN_MODEL_IDS.contains(&id), "{id} not B4");
            assert!(!VEG_TERRAIN_MODEL_IDS.contains(&id), "{id} not B6");
        }
        // Q6: ichor excluded from standing seating.
        assert!(!B8_TERRAIN_MODEL_IDS.contains(&"t_nm_ichor_sh"));
        // Orientation classes partition the batch:
        // chamber run-axis, resin wall-axis, compressor
        // + laser wall-adjacency, brain radial.
        for id in ["t_LIXA_tube", "t_LIXA_unfolded_tube", "t_LIXA_unfolded_tube_broken"] {
            assert!(is_b8_chamber_id(id), "{id} chamber");
        }
        for id in ["t_resin_hole_c", "t_resin_hole_o", "t_resin_hole"] {
            assert!(is_b8_resin_id(id), "{id} resin");
        }
        for id in ["t_LIXA_laser", "t_LIXA_portal_pulse", "t_LIXA_unfolded_portal_pulse"] {
            assert!(is_b8_directional_id(id), "{id} directional");
        }
        assert!(!is_b8_chamber_id("t_nm_brain"));
        assert!(!is_b8_resin_id("t_nm_brain"));
        assert!(!is_b8_directional_id("t_nm_brain"));
        // Chamber front faces the room off its wall.
        let wall = PanelNeighbour { wall: true, ..Default::default() };
        let open = PanelNeighbour { open: true, ..Default::default() };
        assert_eq!(chamber_quarter_turns(false, [open, open, wall, open]), 2);
        assert_eq!(chamber_quarter_turns(false, [wall, open, open, open]), 0);
        assert_eq!(chamber_quarter_turns(true, [open, open, open, wall]), 3);
        assert_eq!(chamber_quarter_turns(true, [open, wall, open, open]), 1);
    }
}

#[cfg(test)]
mod ground_stamping_gate {
    //! Ground-stamping lane (2026-12-28, Joey): code-3
    //! Ground models (lava / ichor / *_olight / utility
    //! light) stamp in the live wire route so their
    //! dormant source voxels recolour when an emitter
    //! seats; ordinary ground models keep the coarse slab
    //! (scope-b assistant default). Failing-first: on
    //! pre-lane main the lava tile stamps no volume and
    //! recolours 0 blocks.
    use super::*;
    use std::path::PathBuf;

    fn fixture_table() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engine_ground_stamping_gate_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        // t_floor: ground model, no emissive (control).
        // t_lava: ground model, top row code 3.
        let mats = ["t_floor", "t_grass", "t_lava"];
        let mat_json: Vec<String> = mats
            .iter()
            .enumerate()
            .map(|(i, id)| {
                format!(
                    r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{i},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":1,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
                )
            })
            .collect();
        let box_hex = vec!["0000"; 32 * 10 * 32].concat();
        // Lava palette: entry 0 plain, entry 1 code 3;
        // top model row (y=9) uses entry 1.
        let mut lava_vox = vec!["0000"; 32 * 10 * 32];
        for v in lava_vox.iter_mut().skip(32 * 9 * 32) {
            *v = "0001";
        }
        let json = format!(
            r#"{{"version":2,"materials":[{}],"macros":[],"models":[{{"material_index":0,"kind":"ground","size":[32,10,32],"palette":[[120,100,80]],"voxels":"{}"}},{{"material_index":2,"kind":"ground","size":[32,10,32],"palette":[[200,60,10],[255,120,20]],"emissive_palette":[0,3],"voxels":"{}"}}]}}"#,
            mat_json.join(","),
            box_hex,
            lava_vox.concat()
        );
        std::fs::write(dir.join("materials.json"), json).unwrap();
        dir
    }

    #[test]
    fn code3_ground_model_stamps_and_recolours_on_wire_route() {
        let dir = fixture_table();
        let scale = mesher::scale::WorldScale::default();
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        let block = |id: u32| mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        };
        let mut map = mesher::chunk::ChunkMap::new(scale);
        map.add_chunk([0, 0], 1);
        for x in 0..10 {
            for y in 0..10 {
                map.set_global_block(x, y, 0, block(1000)); // t_floor
            }
        }
        map.set_global_block(3, 3, 0, block(1002)); // t_lava slab
        let wire = crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: Some(empty.clone()),
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                [(1000, "t_floor"), (1001, "t_grass"), (1002, "t_lava")]
                    .iter()
                    .map(|(i, n)| (*i, n.to_string()))
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        };
        let scene = extend_prop_scene_with_wire_terrain(&mut map, &wire, &dir, scale, &empty)
            .expect("wire extend");
        let mut spec_opt = None;
        let prep = prep_prop_spec(&scene, &mut spec_opt);
        let mut layer =
            stamp_props_into(&mut map, &scene.placements, &scene, &prep, scale).expect("stamp");
        // Lava tile carries a fine volume flush with the
        // slab top (fine z 22..32); ordinary floor none.
        let vols = layer.volumes_for_tile((3, 3));
        assert_eq!(vols.len(), 1, "lava ground model stamps one volume");
        assert_eq!(vols[0].z0, 22, "ground model top flush with slab top");
        assert_eq!(vols[0].depth_z, 10);
        assert!(
            layer.volumes_for_tile((4, 4)).is_empty(),
            "ordinary ground floor keeps coarse slab (scope b)"
        );
        assert!(map.block_at(3, 3, 0).is_air(), "coarse lava slab aired");
        assert_eq!(map.block_at(4, 4, 0).id, 1000, "floor slab untouched");
        // Dormant off: top cells carry the code-3 marker.
        let top = layer
            .block_at_fine(3 * 32 + 5, 3 * 32 + 5, 31)
            .expect("lava top cell stamped");
        assert_eq!(top.emissive_code(), 3, "dormant source marker stamped");
        // Emitter on at the lava tile recolours exactly
        // the marked top row (32x32).
        let emitter = lighting::Emitter::new(
            [3.5, -3.5, 0.15],
            [0.0, 0.0, 1.0],
            180.0,
            8.0,
            2.0,
            [1.0, 0.45, 0.12],
        );
        let recoloured = apply_emitter_source_glow(&mut layer, &[emitter]);
        assert_eq!(recoloured, 32 * 32, "lava surface recolours under emitter");
        let top = layer
            .block_at_fine(3 * 32 + 5, 3 * 32 + 5, 31)
            .expect("lava top cell after glow");
        assert_eq!(top.emissive_code(), 4, "active source marker after glow");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod w1_wall_line_gate {
    use super::*;
    use std::collections::BTreeSet;

    /// Hermetic W1 wall west half: x 0..=25, panel z 6..=25,
    /// y 0..=3 (shape only; height irrelevant to masks),
    /// plus the full-footprint foundation skirt y 0..=1
    /// (floor fix 2026-12-29) in palette slot 1.
    fn half() -> materials::PropModelData {
        let mut voxels = vec![materials::PropModelData::EMPTY; 32 * 4 * 32];
        for y in 0..4usize {
            for x in 0..=25usize {
                for z in 6..=25usize {
                    voxels[(y * 32 + z) * 32 + x] = 0;
                }
            }
        }
        for y in 0..2usize {
            for x in 0..32usize {
                for z in 0..32usize {
                    let i = (y * 32 + z) * 32 + x;
                    if voxels[i] == materials::PropModelData::EMPTY {
                        voxels[i] = 1;
                    }
                }
            }
        }
        materials::PropModelData {
            size: [32, 4, 32],
            palette: vec![[228, 220, 205], [146, 142, 136]],
            emissive_palette: Vec::new(),
            voxels,
        }
    }

    /// Floor fix: whatever the mask, the composed tile's
    /// foundation covers the whole footprint at y 0..=1, so
    /// the slab dressed as interior floor cannot show past
    /// either panel face (straight/corner/T/end/isolated).
    fn assert_foundation(m: &materials::PropModelData, what: &str) {
        for x in 0..32u32 {
            for z in 0..32u32 {
                for y in 0..=1u32 {
                    assert!(m.get(x, y, z).is_some(), "{what}: foundation hole x{x} y{y} z{z}");
                }
            }
        }
    }

    fn compose(
        conns: &[(i32, i32, i32)],
        stubs: &[(i32, i32, i32)],
    ) -> materials::PropModelData {
        let tiles: BTreeSet<_> = [(5, 5, 0)].into_iter().collect();
        let conns: BTreeSet<_> = conns.iter().copied().collect();
        let stubs: BTreeSet<_> = stubs.iter().copied().collect();
        let (mut models, mut placements, mut suppress) = (Vec::new(), Vec::new(), Vec::new());
        let mut next = 0;
        compose_fence_models(
            &half(),
            &tiles,
            &conns,
            ComposeMode::GateLeaf,
            &stubs,
            &mut next,
            &mut models,
            &mut placements,
            &mut suppress,
        );
        assert_eq!(placements.len(), 1);
        models.into_iter().next().unwrap().1
    }

    fn solid(m: &materials::PropModelData, x: u32, z: u32) -> bool {
        // Above the foundation skirt: panel shape only.
        m.get(x, 2, z).is_some()
    }

    #[test]
    fn w1_compose_masks() {
        // Straight E-W: full panel, reveals north/south.
        let m = compose(&[(4, 5, 0), (6, 5, 0)], &[]);
        assert!(solid(&m, 0, 15) && solid(&m, 31, 15), "straight spans tile");
        assert!(!solid(&m, 15, 5) && !solid(&m, 15, 26), "panel reveals");
        assert!(solid(&m, 15, 6) && solid(&m, 15, 25), "panel 20 deep");
        assert_foundation(&m, "straight");
        // Corner W+N: L arms, corner square filled, no
        // protrusion east/south past the panel faces.
        let m = compose(&[(4, 5, 0), (5, 4, 0)], &[]);
        assert!(solid(&m, 0, 15) && solid(&m, 15, 0), "corner arms");
        assert!(solid(&m, 20, 20), "corner square filled");
        assert!(!solid(&m, 30, 15), "no east protrusion");
        assert!(!solid(&m, 15, 30), "no south protrusion");
        assert!(!solid(&m, 30, 30), "notch empty above foundation");
        assert_foundation(&m, "corner");
        // T W+E+S: bar + stem.
        let m = compose(&[(4, 5, 0), (6, 5, 0), (5, 6, 0)], &[]);
        assert!(solid(&m, 0, 15) && solid(&m, 31, 15) && solid(&m, 15, 31));
        assert!(!solid(&m, 15, 0), "no north arm");
        assert_foundation(&m, "T");
        // Free end (W only) completes the axis: panel end
        // flush with the tile edge. Isolated: full E-W.
        let m = compose(&[(4, 5, 0)], &[]);
        assert!(solid(&m, 31, 15), "end flush east");
        assert_foundation(&m, "free end");
        let m = compose(&[], &[]);
        assert!(solid(&m, 0, 15) && solid(&m, 31, 15), "isolated full panel");
        assert_foundation(&m, "isolated");
        // N-S end completes north-south.
        let m = compose(&[(5, 4, 0)], &[]);
        assert!(solid(&m, 15, 0) && solid(&m, 15, 31), "ns end flush");
        assert!(!solid(&m, 0, 15), "no west arm");
    }

    #[test]
    fn w1_destroyed_wall_leaves_no_remnant() {
        // Joey 2026-12-29: "Ensure destroying a wall still
        // works after this." The foundation skirt lives in
        // the wall model, so a destroyed tile (no longer a
        // W1 tile, no longer a connection) seats nothing
        // and suppresses nothing: its slab keeps whatever
        // flooring/ground the sim put there, continuous
        // through the breach, and the surviving neighbours
        // compose as run ends with their own foundations.
        let tiles: BTreeSet<_> = [(4, 5, 0), (6, 5, 0)].into_iter().collect();
        let conns: BTreeSet<_> = [(3, 5, 0), (4, 5, 0), (6, 5, 0), (7, 5, 0)]
            .into_iter()
            .collect();
        let (mut models, mut placements, mut suppress) = (Vec::new(), Vec::new(), Vec::new());
        let mut next = 0;
        compose_fence_models(
            &half(),
            &tiles,
            &conns,
            ComposeMode::GateLeaf,
            &BTreeSet::new(),
            &mut next,
            &mut models,
            &mut placements,
            &mut suppress,
        );
        assert_eq!(placements.len(), 2, "only surviving walls seat");
        assert!(
            placements.iter().all(|p| (p.x, p.y) != (5, 5)),
            "no skirt/panel remnant at the breach tile"
        );
        assert_eq!(suppress.len(), 2);
        assert!(
            !suppress.contains(&(5, 5, 0)),
            "breach slab untouched: flooring restored, not dressed/clipped"
        );
        for (_, m) in &models {
            assert_foundation(m, "breach neighbour");
        }
    }

    #[test]
    fn w1_stub_as_fine() {
        // Stubbed straight wall: truncated + capped top
        // (top layer colour differs from the face colour).
        let mut tall = half();
        tall.size = [32, 64, 32];
        tall.voxels = vec![materials::PropModelData::EMPTY; 32 * 64 * 32];
        for y in 0..64usize {
            for x in 0..=25usize {
                for z in 6..=25usize {
                    tall.voxels[(y * 32 + z) * 32 + x] = 0;
                }
            }
        }
        tall.palette.push([146, 142, 136]);
        for y in 0..2usize {
            for x in 0..32usize {
                for z in 0..32usize {
                    let i = (y * 32 + z) * 32 + x;
                    if tall.voxels[i] == materials::PropModelData::EMPTY {
                        tall.voxels[i] = 1;
                    }
                }
            }
        }
        let tiles: BTreeSet<_> = [(5, 5, 0)].into_iter().collect();
        let conns: BTreeSet<_> = [(4, 5, 0), (6, 5, 0)].into_iter().collect();
        let stubs: BTreeSet<_> = [(5, 5, 0)].into_iter().collect();
        let (mut models, mut placements, mut suppress) = (Vec::new(), Vec::new(), Vec::new());
        let mut next = 0;
        compose_fence_models(
            &tall,
            &tiles,
            &conns,
            ComposeMode::GateLeaf,
            &stubs,
            &mut next,
            &mut models,
            &mut placements,
            &mut suppress,
        );
        let m = &models[0].1;
        assert_eq!(m.size[1], WALL_LINE_STUB_H, "stub 1 block");
        assert_foundation(m, "stub");
        assert!(m.get(15, 31, 15).is_some(), "stub solid to cap");
        assert_ne!(
            m.get(15, 31, 15),
            m.get(15, 30, 15),
            "cap recoloured toward cut tone"
        );
        // Stub door model: jambs + gap + fin survive the
        // truncation (hermetic: posts x2/x28, fin x5 z28).
        let mut door = materials::PropModelData {
            size: [32, 64, 32],
            palette: vec![[225, 218, 210], [140, 95, 55]],
            emissive_palette: Vec::new(),
            voxels: vec![materials::PropModelData::EMPTY; 32 * 64 * 32],
        };
        for y in 0..56usize {
            for z in 6..=25usize {
                door.voxels[(y * 32 + z) * 32 + 2] = 0;
                door.voxels[(y * 32 + z) * 32 + 28] = 0;
            }
            for z in 8..=31usize {
                door.voxels[(y * 32 + z) * 32 + 5] = 1;
            }
        }
        let stub = wall_line_stub_model(&door);
        assert_eq!(stub.size[1], 32);
        assert!(stub.get(2, 20, 15).is_some(), "stub jamb");
        assert!(stub.get(28, 20, 15).is_some(), "stub jamb east");
        assert!(stub.get(15, 20, 15).is_none(), "stub gap empty");
        assert!(stub.get(5, 20, 28).is_some(), "stub leaf fin into room");
    }

    /// Menu seating (wall-line menu lane, 2026-12-29):
    /// the effective value (env > menu setting > off)
    /// fed to the wire extend seats W1 panels menu-on
    /// and keeps coarse columns menu-off; destroying
    /// the middle wall menu-on leaves no remnant at the
    /// breach and the neighbours seat as run ends.
    #[test]
    fn w1_menu_on_seats_off_coarse_and_breach_clean() {
        use crate::video::{wall_panels_effective_from, wall_panels_env_override_from};
        let dir = std::env::temp_dir().join(format!(
            "engine_w1_menu_seating_gate_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        // t_floor, t_grass (no model), t_wall (fence
        // half), t_door_c (standing).
        let mats: [(&str, Option<(&str, [usize; 3])>); 4] = [
            ("t_floor", None),
            ("t_grass", None),
            ("t_wall", Some(("fence", [32, 64, 32]))),
            ("t_door_c", Some(("standing", [32, 64, 32]))),
        ];
        let mat_json: Vec<String> = mats
            .iter()
            .enumerate()
            .map(|(i, (id, _))| format!(
                r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{i},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":3,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
            ))
            .collect();
        let model_json: Vec<String> = mats
            .iter()
            .enumerate()
            .filter_map(|(i, (_, m))| m.map(|(kind, [w, h, d])| format!(
                r#"{{"material_index":{i},"kind":"{kind}","size":[{w},{h},{d}],"palette":[[200,190,170]],"voxels":"{}"}}"#,
                vec!["0000"; w * h * d].concat()
            )))
            .collect();
        std::fs::write(
            dir.join("materials.json"),
            format!(
                r#"{{"version":2,"materials":[{}],"macros":[],"models":[{}]}}"#,
                mat_json.join(","),
                model_json.join(",")
            ),
        )
        .unwrap();
        let scale = mesher::scale::WorldScale::default();
        let block = |id: u32| mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        };
        // Wall run x=2..4 at y=2 plus a door at x=5;
        // `breach` destroys x=3 (floor instead of wall).
        let build = |breach: bool| {
            let mut map = mesher::chunk::ChunkMap::new(scale);
            map.add_chunk([0, 0], 1);
            for x in 0..12 {
                for y in 0..8 {
                    map.set_global_block(x, y, 0, block(1000));
                }
            }
            for x in [2, 3, 4] {
                if breach && x == 3 {
                    continue;
                }
                for bz in 0..3 {
                    map.set_global_block(x, 2, bz, block(1002));
                }
            }
            for bz in 0..3 {
                map.set_global_block(5, 2, bz, block(1003));
            }
            map
        };
        let names = ["t_floor", "t_grass", "t_wall", "t_door_c"];
        let wire = crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: None,
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (1000 + i as u32, n.to_string()))
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: None,
        };
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        let seat = |breach: bool, wall_line: bool| {
            let mut map = build(breach);
            let (scene, _lod_stats) = extend_prop_scene_with_wire_terrain_mode(
                &mut map,
                &wire,
                &dir,
                scale,
                &empty,
                PanelCutawayMode::Full,
                wall_line,
                None,
            )
            .expect("wire extend");
            (map, scene)
        };
        // Menu off (and env 0 over menu on): coarse.
        for wall_line in [
            wall_panels_effective_from(false, None),
            wall_panels_effective_from(true, wall_panels_env_override_from(Some("0"))),
        ] {
            let (map, scene) = seat(false, wall_line);
            assert!(scene.placements.is_empty(), "off: no panel placements");
            assert_eq!(map.block_at(3, 2, 2).id, 1002, "off: coarse wall column kept");
            assert_eq!(map.block_at(5, 2, 2).id, 1003, "off: coarse door column kept");
        }
        // Menu on (and env 1 over menu off): panels seat.
        for wall_line in [
            wall_panels_effective_from(true, None),
            wall_panels_effective_from(false, wall_panels_env_override_from(Some("1"))),
        ] {
            let (map, scene) = seat(false, wall_line);
            for x in [2, 3, 4, 5] {
                assert!(
                    scene.placements.iter().any(|p| p.x == x && p.y == 2),
                    "on: panel/door seats at x={x}"
                );
                assert!(map.block_at(x, 2, 1).is_air(), "on: fill aired at x={x}");
            }
        }
        // Destruction menu-on: breach tile seats and
        // suppresses nothing, slab flooring untouched,
        // neighbours + door still seat.
        let (map, scene) = seat(true, wall_panels_effective_from(true, None));
        assert!(
            scene.placements.iter().all(|p| !(p.x == 3 && p.y == 2)),
            "breach: no remnant placement"
        );
        assert_eq!(map.block_at(3, 2, 0).id, 1000, "breach: floor slab restored");
        for x in [2, 4, 5] {
            assert!(
                scene.placements.iter().any(|p| p.x == x && p.y == 2),
                "breach: survivor seats at x={x}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn w1_orientation_and_gate() {
        let enclosed = PanelNeighbour {
            open: true,
            enclosed: true,
            ..Default::default()
        };
        let bare = PanelNeighbour::default();
        // E-W run, room south -> interior south (0);
        // room north -> 2. N-S run, room east -> 3,
        // room west -> 1. Freestanding -> south fallback.
        assert_eq!(
            wall_line_quarter_turns([false, true, false, true], [bare, bare, enclosed, bare]),
            0
        );
        assert_eq!(
            wall_line_quarter_turns([false, true, false, true], [enclosed, bare, bare, bare]),
            2
        );
        assert_eq!(
            wall_line_quarter_turns([true, false, true, false], [bare, enclosed, bare, bare]),
            3
        );
        assert_eq!(
            wall_line_quarter_turns([true, false, true, false], [bare, bare, bare, enclosed]),
            1
        );
        assert_eq!(
            wall_line_quarter_turns([false; 4], [bare; 4]),
            0
        );
        // D8 gate via the menu precedence: default off,
        // explicit env on only, env 0 beats menu on.
        use crate::video::{wall_panels_effective_from, wall_panels_env_override_from};
        assert!(!wall_panels_effective_from(false, wall_panels_env_override_from(None)));
        assert!(!wall_panels_effective_from(true, wall_panels_env_override_from(Some("0"))));
        assert!(!wall_panels_effective_from(true, wall_panels_env_override_from(Some("off"))));
        assert!(wall_panels_effective_from(false, wall_panels_env_override_from(Some("1"))));
        assert!(wall_panels_effective_from(false, wall_panels_env_override_from(Some("on"))));
        assert!(wall_panels_effective_from(true, None), "menu on seats");
        // Allowlists: 13 + 8, disjoint from other batches.
        assert_eq!(W1_WALL_IDS.len(), 13);
        assert_eq!(W1_OPENING_IDS.len(), 8);
        for id in W1_WALL_IDS.iter().chain(W1_OPENING_IDS.iter()) {
            assert!(!is_panel_terrain_id(id), "{id} not panel");
            assert!(!B3_FENCE_IDS.contains(id), "{id} not B3 fence");
            assert!(!B3_STANDING_IDS.contains(id), "{id} not B3 standing");
            assert!(!PANEL_TERRAIN_MODEL_IDS.contains(id), "{id} not B1/B2");
        }
        // Neighbour batches stay out of W1.
        for id in ["t_concrete_wall", "t_wall_wood", "t_door_metal_c", "t_curtains"] {
            assert!(!is_w1_wall_id(id) && !is_w1_opening_id(id), "{id} not W1");
        }
    }
}

#[cfg(test)]
mod wall_lod_gate {
    //! Wall-line distance LOD (perf programme slice 3,
    //! design 2026-12-29): stateless radius seating +
    //! hysteresis band. Gates G1-G9 from the design plus
    //! Joey's destruction addendum ("Ensure destroying a
    //! wall still works after this"): near/far/boundary
    //! destruction, no reappearance on tier flip,
    //! neighbour masks recompose, no ghost in either
    //! render path's seating inputs (raster placements +
    //! suppressed map; RT coarse map + fine placements
    //! are the same two objects).
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    const FLOOR: u32 = 1000;
    const WALL: u32 = 1002;
    const DOOR: u32 = 1003;
    const WINDOW: u32 = 1004;

    fn hex_voxels(
        h: usize,
        mut solid: impl FnMut(usize, usize, usize) -> Option<u16>,
    ) -> String {
        let mut out = String::with_capacity(32 * h * 32 * 4);
        for y in 0..h {
            for z in 0..32usize {
                for x in 0..32usize {
                    match solid(x, y, z) {
                        Some(v) => out.push_str(&format!("{v:04x}")),
                        None => out.push_str("ffff"),
                    }
                }
            }
        }
        out
    }

    fn fixture_table(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engine_wall_lod_gate_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("blocks.json"),
            r#"{"format":"png-layers","tile_size":32,"layer_count":3}"#,
        )
        .unwrap();
        // Wall west half + foundation skirt (W1 shape);
        // door jambs + swung fin; window panel. All
        // 64 tall so the stub truncation to 32 is visible.
        let wall = hex_voxels(64, |x, y, z| {
            if y < 2 {
                Some(1)
            } else if x <= 25 && (6..=25).contains(&z) {
                Some(0)
            } else {
                None
            }
        });
        let door = hex_voxels(64, |x, y, z| {
            if y < 2 {
                Some(1)
            } else if y < 56 && ((x == 2 || x == 28) && (6..=25).contains(&z)) {
                Some(0)
            } else if y < 56 && x == 5 && (8..=31).contains(&z) {
                Some(0)
            } else {
                None
            }
        });
        let window = hex_voxels(64, |x, y, z| {
            if y < 2 {
                Some(1)
            } else if (10..=50).contains(&y) && (6..=25).contains(&z) {
                Some(0)
            } else if y < 10 && (6..=25).contains(&z) {
                Some(0)
            } else {
                let _ = x;
                None
            }
        });
        let mats: [(&str, Option<(&str, &str)>); 5] = [
            ("t_floor", None),
            ("t_grass", None),
            ("t_wall", Some(("fence", &wall))),
            ("t_door_o", Some(("standing", &door))),
            ("t_window_domestic", Some(("standing", &window))),
        ];
        let mat_json: Vec<String> = mats
            .iter()
            .enumerate()
            .map(|(i, (id, _))| format!(
                r#"{{"id":"{id}","resolved_id":"{id}","resolution":"exact","material_index":{i},"top_layer":0,"side_layer":1,"bottom_layer":2,"height_voxels":3,"transparency":"opaque","cutout":false,"transparent":false,"tint":[255,255,255],"sub_model":null,"multitile":false,"subtile_layers":{{}}}}"#
            ))
            .collect();
        let model_json: Vec<String> = mats
            .iter()
            .enumerate()
            .filter_map(|(i, (_, m))| {
                m.map(|(kind, voxels)| format!(
                    r#"{{"material_index":{i},"kind":"{kind}","size":[32,64,32],"palette":[[228,220,205],[146,142,136]],"voxels":"{voxels}"}}"#
                ))
            })
            .collect();
        std::fs::write(
            dir.join("materials.json"),
            format!(
                r#"{{"version":2,"materials":[{}],"macros":[],"models":[{}]}}"#,
                mat_json.join(","),
                model_json.join(",")
            ),
        )
        .unwrap();
        dir
    }

    fn block(id: u32) -> mesher::block::Block {
        mesher::block::Block {
            id,
            ..mesher::block::block_for_tile(mesher::block::TILE_GROUND)
        }
    }

    /// Tiles: (x, y, id, stubbed). Floor slab everywhere
    /// else; a listed tile is a full column (slab + fill)
    /// or, stubbed, the marked bottom block only.
    fn build_map(tiles: &[(i32, i32, u32, bool)]) -> mesher::chunk::ChunkMap {
        let scale = mesher::scale::WorldScale::default();
        let mut map = mesher::chunk::ChunkMap::new(scale);
        for cx in 0..4 {
            for cy in 0..2 {
                map.add_chunk([cx, cy], 1);
            }
        }
        for x in 0..48 {
            for y in 0..24 {
                map.set_global_block(x, y, 0, block(FLOOR));
            }
        }
        for &(x, y, id, stub) in tiles {
            if stub {
                let mut b = block(id);
                b.color[3] = mesher::block::CUT_STUB_ALPHA;
                map.set_global_block(x, y, 0, b);
            } else {
                for bz in 0..3 {
                    map.set_global_block(x, y, bz, block(id));
                }
            }
        }
        map
    }

    fn wire(player: Option<[i32; 3]>) -> crate::wire::WireScene {
        let scale = mesher::scale::WorldScale::default();
        let names = ["t_floor", "t_grass", "t_wall", "t_door_o", "t_window_domestic"];
        crate::wire::WireScene {
            map: std::sync::Arc::new(mesher::chunk::ChunkMap::new(scale)),
            min_game_z: 0,
            props: None,
            environment: None,
            lighting: None,
            fields: Vec::new(),
            emitters: Vec::new(),
            items: Vec::new(),
            material_ids: Some(
                names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (1000 + i as u32, n.to_string()))
                    .collect(),
            ),
            entities: Vec::new(),
            trees: None,
            tree_roof_ids: std::collections::HashSet::new(),
            shrubs: None,
            stairs: None,
            vehicles: None,
            roof_cuts: std::collections::HashSet::new(),
            roof_cut_player_z: None,
            outside_present: false,
            wall_inputs: player.map(|p| crate::cutaway::WallCutInputs {
                player: p,
                ..Default::default()
            }),
        }
    }

    fn run(
        dir: &Path,
        tiles: &[(i32, i32, u32, bool)],
        player: Option<[i32; 3]>,
        wall_line: bool,
        lod: Option<&WallLod>,
    ) -> (
        mesher::chunk::ChunkMap,
        crate::frame::PropScene,
        WallLodStats,
    ) {
        let scale = mesher::scale::WorldScale::default();
        let empty = crate::frame::PropScene {
            models: Vec::new(),
            placements: Vec::new(),
            ground_placements: Vec::new(),
        };
        let mut map = build_map(tiles);
        let (scene, stats) = extend_prop_scene_with_wire_terrain_mode(
            &mut map,
            &wire(player),
            dir,
            scale,
            &empty,
            PanelCutawayMode::Full,
            wall_line,
            lod,
        )
        .expect("wire extend");
        (map, scene, stats)
    }

    fn placed(scene: &crate::frame::PropScene) -> BTreeSet<(i32, i32)> {
        scene.placements.iter().map(|p| (p.x, p.y)).collect()
    }

    fn model_at<'a>(
        scene: &'a crate::frame::PropScene,
        x: i32,
        y: i32,
    ) -> &'a materials::PropModelData {
        let p = scene
            .placements
            .iter()
            .find(|p| p.x == x && p.y == y)
            .unwrap_or_else(|| panic!("placement at ({x},{y})"));
        scene
            .models
            .iter()
            .find(|(id, _)| *id == p.furn_id)
            .map(|(_, m)| m)
            .expect("placement model")
    }

    #[test]
    fn g1_radius_seating() {
        let dir = fixture_table("g1");
        let lod = WallLod::new(4.0, BTreeSet::new());
        let tiles = [
            (2, 5, DOOR, false),
            (3, 5, WALL, false),
            (4, 5, WALL, false), // d = R: fine
            (5, 5, WALL, false), // d = R+1: coarse
            (5, 6, DOOR, false), // beyond: coarse opening
        ];
        let (map, scene, stats) = run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        assert_eq!(
            placed(&scene),
            [(2, 5), (3, 5), (4, 5)].into_iter().collect(),
            "only within-R W1 tiles seat fine"
        );
        // Coarse beyond R: column intact, slab not dressed.
        assert_eq!(map.block_at(5, 5, 0).id, WALL, "coarse slab kept");
        assert_eq!(map.block_at(5, 5, 1).id, WALL, "coarse fill kept");
        assert_eq!(map.block_at(5, 6, 1).id, DOOR, "coarse door column kept");
        // Fine within R: suppressed, slab dressed as floor.
        assert_eq!(map.block_at(4, 5, 0).id, FLOOR, "fine slab dressed");
        assert!(map.block_at(4, 5, 1).is_air(), "fine fill aired");
        assert_eq!(stats.fine, 3);
        assert_eq!(stats.coarse, 2);
        assert_eq!(stats.centre, Some([0, 5]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn g2_connection_blindness() {
        // Fine corner tile (4,5): west neighbour fine,
        // north neighbour (4,4) beyond R (d=sqrt(17)>4)
        // coarse. The mask must still count the north
        // tile: corner L (north arm, no east protrusion),
        // not a W-only run end completing east.
        let dir = fixture_table("g2");
        let lod = WallLod::new(4.0, BTreeSet::new());
        let tiles = [
            (3, 5, WALL, false),
            (4, 5, WALL, false),
            (4, 4, WALL, false),
        ];
        let (map, scene, _stats) = run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        assert_eq!(placed(&scene), [(3, 5), (4, 5)].into_iter().collect());
        assert_eq!(map.block_at(4, 4, 1).id, WALL, "north neighbour coarse");
        let m = model_at(&scene, 4, 5);
        assert!(m.get(15, 2, 0).is_some(), "north arm toward coarse tile");
        assert!(m.get(0, 2, 15).is_some(), "west arm");
        assert!(m.get(30, 2, 15).is_none(), "no run-end fin east");
        assert!(m.get(15, 2, 30).is_none(), "no south arm");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn g3_stub_exemption() {
        // Stubbed wall + stubbed door far beyond R seat
        // fine (stub models); non-stub neighbours at the
        // same distance stay coarse.
        let dir = fixture_table("g3");
        let lod = WallLod::new(4.0, BTreeSet::new());
        let tiles = [
            (20, 5, WALL, true),
            (21, 5, WALL, false),
            (20, 7, DOOR, true),
            (21, 7, DOOR, false),
        ];
        let (map, scene, stats) = run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        assert_eq!(placed(&scene), [(20, 5), (20, 7)].into_iter().collect());
        assert_eq!(model_at(&scene, 20, 5).size[1], WALL_LINE_STUB_H);
        assert_eq!(model_at(&scene, 20, 7).size[1], WALL_LINE_STUB_H);
        assert_eq!(map.block_at(21, 5, 1).id, WALL, "non-stub far wall coarse");
        assert_eq!(map.block_at(21, 7, 1).id, DOOR, "non-stub far door coarse");
        assert_eq!((stats.fine, stats.coarse), (2, 2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn g4_bake_agreement() {
        // South face of wall tile (4,5): coarse plane at
        // grid y=6, fine panel plane inset 6/32
        // (y=5+26/32). Same grid sample => identical bake.
        let mut grid = lighting::LightGrid::filled(
            [0, 0, 0],
            [12, 12, 1],
            lighting::TileLight::new(proto::LitLevel::DARK, 255),
        );
        for x in 0..12 {
            grid.set(
                x,
                6,
                0,
                lighting::TileLight::new(proto::LitLevel::BRIGHT, 255),
            );
        }
        let scale = mesher::scale::WorldScale::default();
        let bake = |plane_y: f32| -> Vec<[f32; 4]> {
            let mut meshes = PassMeshes::default();
            // World (x, height, -y_grid); south normal
            // grid +y = world -z.
            meshes.meshes[0].push_quad(
                [
                    [4.0, 1.0, -plane_y],
                    [5.0, 1.0, -plane_y],
                    [5.0, 2.0, -plane_y],
                    [4.0, 2.0, -plane_y],
                ],
                [0.0, 0.0, -1.0],
                [0.8, 0.8, 0.8, 1.0],
            );
            lighting::bake_pass_meshes(
                &mut meshes,
                &grid,
                lighting::Environment::neutral(),
                scale,
                0,
            );
            meshes.meshes[0].colors.clone()
        };
        let coarse = bake(6.0);
        let fine = bake(5.0 + 26.0 / 32.0);
        assert_eq!(coarse, fine, "fine/coarse side-face bake agrees");
        assert!(
            coarse.iter().all(|c| c[0] > 0.5),
            "bake sampled the bright air tile, not the dark wall tile: {coarse:?}"
        );
    }

    #[test]
    fn g5_mask_interaction() {
        // Unseen (BLANK) near-fine and far-coarse tiles:
        // the visibility mask airs both slabs; the kept
        // filter then drops the fine placement. Neither
        // arm resurrects geometry in unseen space.
        let dir = fixture_table("g5");
        let lod = WallLod::new(4.0, BTreeSet::new());
        let tiles = [(2, 5, WALL, false), (20, 5, WALL, false)];
        let (mut map, scene, _stats) =
            run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        assert_eq!(placed(&scene), [(2, 5)].into_iter().collect());
        let lit = crate::frame::LightingScene::from_grid(
            lighting::LightGrid::new([0, 0, 0], [48, 24, 1]),
            lighting::Environment::neutral(),
            0,
        );
        apply_visibility_mask(&mut map, &lit);
        assert!(map.block_at(2, 5, 0).is_air(), "fine slab masked out");
        assert!(map.block_at(20, 5, 0).is_air(), "coarse slab masked out");
        assert!(map.block_at(20, 5, 1).is_air(), "coarse fill masked out");
        let kept: Vec<_> = scene
            .placements
            .iter()
            .filter(|p| !map.block_at(p.x, p.y, 0).is_air())
            .collect();
        assert!(kept.is_empty(), "masked fine placement drops");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn g6_default_off_identity() {
        let dir = fixture_table("g6");
        let tiles = [
            (2, 5, WALL, false),
            (3, 5, DOOR, false),
            (20, 5, WALL, false),
        ];
        // Wall-line off: LOD config present but inert;
        // identical seating + map to no-LOD.
        let lod = WallLod::new(1.0, BTreeSet::new());
        let (map_a, scene_a, stats_a) =
            run(&dir, &tiles, Some([0, 5, 0]), false, Some(&lod));
        let (map_b, scene_b, _stats_b) = run(&dir, &tiles, Some([0, 5, 0]), false, None);
        assert!(scene_a.placements.is_empty(), "wall-line off seats no W1");
        assert_eq!(placed(&scene_a), placed(&scene_b));
        for x in 0..24 {
            for bz in 0..3 {
                assert_eq!(
                    map_a.block_at(x, 5, bz).id,
                    map_b.block_at(x, 5, bz).id,
                    "off identity at x{x} bz{bz}"
                );
            }
        }
        assert_eq!((stats_a.fine, stats_a.coarse), (0, 3));
        // Wall-line on + LOD off: full fine (W1 today).
        let (_map, scene, stats) = run(&dir, &tiles, Some([0, 5, 0]), true, None);
        assert_eq!(placed(&scene).len(), 3, "LOD off = all fine");
        assert_eq!((stats.fine, stats.coarse), (3, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn g7_centre_none_fail_open() {
        let dir = fixture_table("g7");
        let lod = WallLod::new(1.0, BTreeSet::new());
        let tiles = [(20, 5, WALL, false), (21, 5, DOOR, false)];
        let (_map, scene, stats) = run(&dir, &tiles, None, true, Some(&lod));
        assert_eq!(placed(&scene).len(), 2, "no centre: seat everything");
        assert_eq!(stats.centre, None);
        assert_eq!((stats.fine, stats.coarse), (2, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn g8_hysteresis() {
        let dir = fixture_table("g8");
        let tiles = [(5, 5, WALL, false)];
        let seat = |player_x: i32, prev: BTreeSet<(i32, i32, i32)>| {
            let lod = WallLod::new(4.0, prev);
            let (_m, scene, stats) =
                run(&dir, &tiles, Some([player_x, 5, 0]), true, Some(&lod));
            (placed(&scene).contains(&(5, 5)), stats.fine_set)
        };
        // d=5 in the band: fine iff previously fine.
        let (fine, set) = seat(0, BTreeSet::new());
        assert!(!fine && set.is_empty(), "band tile, no history: coarse");
        let (fine, set) = seat(0, [(5, 5, 0)].into_iter().collect());
        assert!(fine && set.contains(&(5, 5, 0)), "band tile, was fine: fine");
        // d=7 beyond R+band: never fine, history dropped.
        let (fine, set) = seat(-2, [(5, 5, 0)].into_iter().collect());
        assert!(!fine && set.is_empty(), "beyond band: coarse, forgotten");
        // Oscillation walk: approach, retreat through
        // the band, return — flips once per direction.
        let mut prev = BTreeSet::new();
        let mut seq = Vec::new();
        for px in [1, 0, -1, -2, -1, 0, 1] {
            let (fine, set) = seat(px, prev);
            seq.push(fine);
            prev = set;
        }
        assert_eq!(
            seq,
            vec![true, true, true, false, false, false, true],
            "hysteresis walk d=4,5,6,7,6,5,4"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn g9_env_parse() {
        assert_eq!(wall_lod_parse(None).unwrap(), Some(16.0), "unset: AD 16");
        assert_eq!(wall_lod_parse(Some("0")).unwrap(), None);
        assert_eq!(wall_lod_parse(Some("off")).unwrap(), None);
        assert_eq!(wall_lod_parse(Some("16")).unwrap(), Some(16.0));
        assert_eq!(wall_lod_parse(Some("12.5")).unwrap(), Some(12.5));
        for bad in ["", "abc", "-4", "NaN", "inf", "16x"] {
            assert!(wall_lod_parse(Some(bad)).is_err(), "{bad:?} fails loud");
        }
    }

    #[test]
    fn destruction_near_far_boundary() {
        let dir = fixture_table("destroy");
        // NEAR (fine): row x2..6, destroy x4 (floor).
        let lod = WallLod::new(16.0, BTreeSet::new());
        let row: Vec<_> = (2..=6).map(|x| (x, 5, WALL, false)).collect();
        let (_m, scene, stats) = run(&dir, &row, Some([0, 5, 0]), true, Some(&lod));
        assert_eq!(placed(&scene).len(), 5);
        let breached: Vec<_> = row.iter().copied().filter(|t| t.0 != 4).collect();
        let lod2 = WallLod::new(16.0, stats.fine_set.clone());
        let (map, scene, stats2) =
            run(&dir, &breached, Some([0, 5, 0]), true, Some(&lod2));
        assert!(!placed(&scene).contains(&(4, 5)), "near breach: no remnant");
        assert_eq!(map.block_at(4, 5, 0).id, FLOOR, "flooring restored");
        assert!(map.block_at(4, 5, 1).is_air(), "no ghost column (RT coarse)");
        assert!(!stats2.fine_set.contains(&(4, 5, 0)), "forgotten by LOD state");
        // Neighbours recompose as run ends flush to breach.
        assert!(model_at(&scene, 3, 5).get(31, 2, 15).is_some(), "west end flush");
        assert!(model_at(&scene, 5, 5).get(0, 2, 15).is_some(), "east end flush");

        // FAR (coarse): row x18..20 beyond R=4, destroy
        // x19. Coarse neighbours keep columns; breach is
        // plain floor, no placement either path.
        let lod = WallLod::new(4.0, BTreeSet::new());
        let far: Vec<_> = (18..=20).map(|x| (x, 5, WALL, false)).collect();
        let (_m, scene, stats) = run(&dir, &far, Some([0, 5, 0]), true, Some(&lod));
        assert!(scene.placements.is_empty(), "far row coarse");
        assert_eq!(stats.coarse, 3);
        let far_breached: Vec<_> =
            far.iter().copied().filter(|t| t.0 != 19).collect();
        let (map, scene, stats) =
            run(&dir, &far_breached, Some([0, 5, 0]), true, Some(&lod));
        assert!(scene.placements.is_empty(), "far breach: nothing seats");
        assert_eq!(map.block_at(19, 5, 0).id, FLOOR);
        assert!(map.block_at(19, 5, 1).is_air(), "far breach: no ghost");
        assert_eq!(map.block_at(18, 5, 1).id, WALL, "coarse neighbour intact");
        assert_eq!(map.block_at(20, 5, 1).id, WALL, "coarse neighbour intact");
        assert_eq!(stats.coarse, 2);

        // BOUNDARY: x5 in the hysteresis band, was fine;
        // destroy it, then walk toward it across the
        // boundary (tier flip): never reappears.
        let tiles = [(4, 5, WALL, false), (5, 5, WALL, false), (6, 5, WALL, false)];
        let lod = WallLod::new(4.0, [(5, 5, 0)].into_iter().collect());
        let (_m, scene, stats) = run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        assert!(placed(&scene).contains(&(5, 5)), "band wall fine before");
        let breached: Vec<_> = tiles.iter().copied().filter(|t| t.0 != 5).collect();
        let mut prev = stats.fine_set;
        for px in [0, 1, 2, 3] {
            let lod = WallLod::new(4.0, prev);
            let (map, scene, stats) =
                run(&dir, &breached, Some([px, 5, 0]), true, Some(&lod));
            assert!(
                !placed(&scene).contains(&(5, 5)),
                "destroyed band wall reappeared at player x{px}"
            );
            assert_eq!(map.block_at(5, 5, 0).id, FLOOR);
            assert!(map.block_at(5, 5, 1).is_air(), "no ghost at x{px}");
            prev = stats.fine_set;
        }
        // Neighbour mask after breach, player near: x4
        // connects west only (x3 absent here, x5 gone)
        // and completes as an end toward the breach; x6
        // likewise from the east. No arm into the breach
        // beyond the tile edge, no north/south fin.
        let lod = WallLod::new(4.0, prev);
        let (_m, scene, _s) = run(&dir, &breached, Some([3, 5, 0]), true, Some(&lod));
        let m4 = model_at(&scene, 4, 5);
        assert!(m4.get(31, 2, 15).is_some(), "x4 end flush to breach");
        assert!(m4.get(15, 2, 0).is_none(), "x4 no north fin");
        let m6 = model_at(&scene, 6, 5);
        assert!(m6.get(0, 2, 15).is_some(), "x6 end flush to breach");
        assert!(m6.get(15, 2, 30).is_none(), "x6 no south fin");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn destruction_door_window() {
        // Openings destroy like walls in both tiers:
        // near door (fine) and far window (coarse) leave
        // floor only; surviving neighbours still seat /
        // keep columns as their tier dictates.
        let dir = fixture_table("destroy_open");
        let lod = WallLod::new(4.0, BTreeSet::new());
        let tiles = [
            (2, 5, WALL, false),
            (3, 5, DOOR, false),
            (4, 5, WALL, false),
            (20, 5, WALL, false),
            (21, 5, WINDOW, false),
            (22, 5, WALL, false),
        ];
        let (_m, scene, stats) = run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        assert_eq!(placed(&scene).len(), 3, "near run fine incl door");
        assert_eq!(stats.coarse, 3, "far run coarse incl window");
        let breached: Vec<_> = tiles
            .iter()
            .copied()
            .filter(|t| t.0 != 3 && t.0 != 21)
            .collect();
        let lod2 = WallLod::new(4.0, stats.fine_set);
        let (map, scene, _s) = run(&dir, &breached, Some([0, 5, 0]), true, Some(&lod2));
        assert!(!placed(&scene).contains(&(3, 5)), "door gone, no remnant");
        assert!(!placed(&scene).contains(&(21, 5)), "window gone, no remnant");
        assert_eq!(map.block_at(3, 5, 0).id, FLOOR);
        assert!(map.block_at(3, 5, 1).is_air());
        assert_eq!(map.block_at(21, 5, 0).id, FLOOR);
        assert!(map.block_at(21, 5, 1).is_air(), "no coarse window ghost");
        assert_eq!(placed(&scene), [(2, 5), (4, 5)].into_iter().collect());
        assert_eq!(map.block_at(20, 5, 1).id, WALL, "far neighbour coarse");
        assert_eq!(map.block_at(22, 5, 1).id, WALL, "far neighbour coarse");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// Stamp + greedy-mesh a seated scene exactly as the
    /// raster wire path does (prep -> stamp -> fine mesh,
    /// greedy default on), for meshed-geometry assertions.
    fn mesh_seated(
        map: &mut mesher::chunk::ChunkMap,
        scene: &crate::frame::PropScene,
    ) -> PassMeshes {
        let scale = mesher::scale::WorldScale::default();
        let mut spec = None;
        let prep = prep_prop_spec(scene, &mut spec);
        let layer =
            stamp_props_into(map, &scene.placements, scene, &prep, scale)
                .expect("stamp seated scene");
        mesh_filtered_fine(map, &layer, None, None).0
    }

    /// Quad centroids in grid coords (gx, gy, height):
    /// world (x, up, z) -> grid (x, -z, up).
    fn quad_centroids(meshes: &PassMeshes) -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        for mesh in &meshes.meshes {
            for quad in mesh.indices.chunks_exact(6) {
                let mut c = [0.0f32; 3];
                for &i in &quad[..4] {
                    let p = mesh.positions[i as usize];
                    c[0] += p[0] / 4.0;
                    c[1] += -p[2] / 4.0;
                    c[2] += p[1] / 4.0;
                }
                out.push(c);
            }
        }
        out
    }

    /// No meshed quad above the floor slab inside tile
    /// (tx, ty): the ghost-geometry assertion on the
    /// actual greedy mesh, not just seating inputs.
    fn assert_no_ghost_above_slab(meshes: &PassMeshes, tx: i32, ty: i32) {
        for c in quad_centroids(meshes) {
            // Strict interior (epsilon): a neighbour's end
            // face lies ON the breach boundary plane
            // (centroid exactly tx) and is legitimate
            // exposed geometry, not a ghost.
            assert!(
                !(c[0] > tx as f32 + 0.01
                    && c[0] < (tx + 1) as f32 - 0.01
                    && c[1] > ty as f32 + 0.01
                    && c[1] < (ty + 1) as f32 - 0.01
                    && c[2] > 1.01),
                "ghost quad above slab in destroyed tile ({tx},{ty}): centroid {c:?}"
            );
        }
    }

    #[test]
    fn destruction_greedy_lod_meshed() {
        // Integration (2026-12-29): greedy meshing + LOD
        // seating together, destruction near (fine) / far
        // (coarse) / boundary (hysteresis band), asserted
        // on the MESHED geometry: no ghost quads in the
        // breach, neighbour end faces present in the
        // merged mesh, flooring quad restored.
        let dir = fixture_table("destroy_meshed");

        // NEAR: row x2..6 fine at R=16, destroy x4.
        let lod = WallLod::new(16.0, BTreeSet::new());
        let row: Vec<_> = (2..=6).map(|x| (x, 5, WALL, false)).collect();
        let (mut map, scene, stats) =
            run(&dir, &row, Some([0, 5, 0]), true, Some(&lod));
        let before = mesh_seated(&mut map, &scene);
        // Greedy actually merged: 5 panels naive would be
        // ~19k quads; merged (incl. the whole map's coarse
        // floor mesh) measures 3,726.
        assert!(
            before.total_quads() < 4000,
            "greedy merged the row: {} quads",
            before.total_quads()
        );
        let breached: Vec<_> =
            row.iter().copied().filter(|t| t.0 != 4).collect();
        let lod2 = WallLod::new(16.0, stats.fine_set.clone());
        let (mut map, scene, _s) =
            run(&dir, &breached, Some([0, 5, 0]), true, Some(&lod2));
        let after = mesh_seated(&mut map, &scene);
        assert_no_ghost_above_slab(&after, 4, 5);
        // Neighbour end faces exposed in merged mesh:
        // +x-normal quads on plane gx=4 (west neighbour's
        // east end) and -x-normal on gx=5, panel band.
        let end_quads = |nx: f32, plane: f32| {
            after
                .meshes
                .iter()
                .flat_map(|m| {
                    m.indices.chunks_exact(6).filter(move |q| {
                        let n = m.normals[q[0] as usize];
                        (n[0] - nx).abs() < 1e-6
                            && (m.positions[q[0] as usize][0] - plane).abs()
                                < 1e-4
                            && m.positions[q[0] as usize][1] > 1.01
                    })
                })
                .count()
        };
        assert!(end_quads(1.0, 4.0) > 0, "west end face exposed");
        assert!(end_quads(-1.0, 5.0) > 0, "east end face exposed");
        // Flooring restored: an up-facing quad at slab
        // top inside the breach tile.
        let floor_quad = after.meshes.iter().any(|m| {
            m.indices.chunks_exact(6).any(|q| {
                let n = m.normals[q[0] as usize];
                if n[1] <= 0.99 {
                    return false;
                }
                let (mut cx, mut gy) = (0.0f32, 0.0f32);
                for &i in &q[..4] {
                    cx += m.positions[i as usize][0] / 4.0;
                    gy += -m.positions[i as usize][2] / 4.0;
                }
                cx >= 4.0 && cx < 5.0 && gy >= 5.0 && gy < 6.0
            })
        });
        assert!(floor_quad, "floor quad restored in breach");

        // FAR: row x18..20 coarse at R=4, destroy x19;
        // meshed breach has no ghost, coarse neighbours
        // still mesh as columns.
        let lod = WallLod::new(4.0, BTreeSet::new());
        let far: Vec<_> = (18..=20).map(|x| (x, 5, WALL, false)).collect();
        let far_breached: Vec<_> =
            far.iter().copied().filter(|t| t.0 != 19).collect();
        let (mut map, scene, _s) =
            run(&dir, &far_breached, Some([0, 5, 0]), true, Some(&lod));
        let after = mesh_seated(&mut map, &scene);
        assert_no_ghost_above_slab(&after, 19, 5);
        assert!(
            quad_centroids(&after).iter().any(|c| {
                c[0] >= 18.0 && c[0] < 19.0 && c[2] > 1.01
            }),
            "coarse west neighbour still meshes"
        );

        // BOUNDARY: x5 in band was fine, destroyed, then
        // player walks across the boundary: meshed
        // geometry never regrows the wall at any step.
        let tiles = [(4, 5, WALL, false), (5, 5, WALL, false), (6, 5, WALL, false)];
        let lod = WallLod::new(4.0, [(5, 5, 0)].into_iter().collect());
        let (_m, _scene, stats) =
            run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        let breached: Vec<_> =
            tiles.iter().copied().filter(|t| t.0 != 5).collect();
        let mut prev = stats.fine_set;
        for px in [0, 1, 2, 3] {
            let lod = WallLod::new(4.0, prev);
            let (mut map, scene, stats) =
                run(&dir, &breached, Some([px, 5, 0]), true, Some(&lod));
            let meshes = mesh_seated(&mut map, &scene);
            assert_no_ghost_above_slab(&meshes, 5, 5);
            prev = stats.fine_set;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hysteresis_fixed_point() {
        // The RT cache key excludes the hysteresis
        // previous set on this invariant: seating with
        // prev = the set the last seating produced
        // reproduces that set exactly (same wire/centre/
        // radius), so a cache hit under the fed-back set
        // serves the scene a rebuild would seat.
        let dir = fixture_table("hyst_fixed");
        let tiles: Vec<_> = (2..=10).map(|x| (x, 5, WALL, false)).collect();
        // R=4, player x0: x2..4 inside, x5..6 band.
        let lod = WallLod::new(4.0, [(5, 5, 0)].into_iter().collect());
        let (_m, _s, stats) =
            run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        assert!(stats.fine_set.contains(&(5, 5, 0)), "band tile kept fine");
        assert!(!stats.fine_set.contains(&(6, 5, 0)), "band tile not in prev stays coarse");
        let lod2 = WallLod::new(4.0, stats.fine_set.clone());
        let (_m, _s, stats2) =
            run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod2));
        assert_eq!(stats2.fine_set, stats.fine_set, "fixed point");
        assert_eq!(stats2.fine, stats.fine);
        assert_eq!(stats2.coarse, stats.coarse);
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// Stamp + mesh through the chunk mesh cache, the
    /// live raster path's shape.
    fn mesh_seated_cached(
        map: &mut mesher::chunk::ChunkMap,
        scene: &crate::frame::PropScene,
        cache: &mut mesher::chunk_cache::ChunkMeshCache,
    ) -> PassMeshes {
        let scale = mesher::scale::WorldScale::default();
        let mut spec = None;
        let prep = prep_prop_spec(scene, &mut spec);
        let layer =
            stamp_props_into(map, &scene.placements, scene, &prep, scale)
                .expect("stamp seated scene");
        mesh_filtered_fine(map, &layer, None, Some(cache)).0
    }

    fn meshes_equal(a: &PassMeshes, b: &PassMeshes) -> bool {
        a.meshes.iter().zip(b.meshes.iter()).all(|(x, y)| {
            x.positions == y.positions
                && x.indices == y.indices
                && x.normals == y.normals
                && x.colors == y.colors
                && x.layers == y.layers
        })
    }

    #[test]
    fn chunk_mesh_cache_destruction_invalidation() {
        // Cache slice gate (greedy report spec): prime
        // with a wall run, destroy middle + chunk-border
        // tiles, assert the stale wall mesh is not
        // served, exposed neighbour faces are present,
        // unchanged chunks hit, and border destruction
        // invalidates BOTH adjacent chunks.
        let dir = fixture_table("chunk_cache");
        // Row x2..6 (chunk 0), row x11..13 straddling
        // the chunk 0/1 border (x11 edge, x12 border
        // tile of chunk 1), wall x30 (chunk 2, coarse
        // at R=16 from player x0). Map is 48x24 =
        // 4x2 chunks, all meshed (no frustum).
        let mut tiles: Vec<(i32, i32, u32, bool)> =
            (2..=6).map(|x| (x, 5, WALL, false)).collect();
        tiles.extend((11..=13).map(|x| (x, 5, WALL, false)));
        tiles.push((30, 5, WALL, false));
        let lod = WallLod::new(16.0, BTreeSet::new());
        let mut cache = mesher::chunk_cache::ChunkMeshCache::new();

        let (mut map, scene, stats) =
            run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        let prime = mesh_seated_cached(&mut map, &scene, &mut cache);
        assert_eq!(cache.misses(), 8, "prime meshes every chunk");
        assert_eq!(cache.hits(), 0);

        // Unchanged republish (restamp from scratch):
        // every chunk hits, mesh identical.
        let (mut map, scene, _s) =
            run(&dir, &tiles, Some([0, 5, 0]), true, Some(&lod));
        let again = mesh_seated_cached(&mut map, &scene, &mut cache);
        assert_eq!(cache.hits(), 8, "unchanged chunks all hit");
        assert_eq!(cache.misses(), 8, "no remesh on republish");
        assert!(meshes_equal(&prime, &again), "hit mesh identical");

        // Destroy middle x4 + border x12.
        let breached: Vec<_> = tiles
            .iter()
            .copied()
            .filter(|t| t.0 != 4 && t.0 != 12)
            .collect();
        let lod2 = WallLod::new(16.0, stats.fine_set.clone());
        let (mut map, scene, _s) =
            run(&dir, &breached, Some([0, 5, 0]), true, Some(&lod2));
        let after = mesh_seated_cached(&mut map, &scene, &mut cache);
        // Exactly chunk 0 (x4 + border ring x12) and
        // chunk 1 (x12) remesh; the other 6 hit,
        // including chunk 2 with the far wall.
        assert_eq!(cache.misses(), 10, "exactly affected chunks remesh");
        assert_eq!(cache.hits(), 14, "unchanged chunks still hit");
        // No stale wall served: no ghost quads in either
        // breach, neighbour end faces exposed.
        assert_no_ghost_above_slab(&after, 4, 5);
        assert_no_ghost_above_slab(&after, 12, 5);
        let end_quads = |nx: f32, plane: f32| {
            after
                .meshes
                .iter()
                .flat_map(|m| {
                    m.indices.chunks_exact(6).filter(move |q| {
                        let n = m.normals[q[0] as usize];
                        (n[0] - nx).abs() < 1e-6
                            && (m.positions[q[0] as usize][0] - plane).abs()
                                < 1e-4
                            && m.positions[q[0] as usize][1] > 1.01
                    })
                })
                .count()
        };
        assert!(end_quads(1.0, 4.0) > 0, "x3 end face exposed");
        assert!(end_quads(-1.0, 5.0) > 0, "x5 end face exposed");
        assert!(end_quads(1.0, 12.0) > 0, "x11 end face exposed");
        assert!(end_quads(-1.0, 13.0) > 0, "x13 end face exposed");
        // Cached result equals a from-scratch mesh of
        // the breached scene, quad for quad.
        let (mut map, scene, _s) =
            run(&dir, &breached, Some([0, 5, 0]), true, Some(&lod2));
        let fresh = mesh_seated(&mut map, &scene);
        assert!(
            meshes_equal(&after, &fresh),
            "cached mesh equals uncached mesh after destruction"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod fp_raster_policy_tests {
    use super::*;
    use crate::scene_policy::ScenePolicy;

    /// Same scene shape as rt::fp_policy_tests: player
    /// [2, 2, 0], window z -1..=1 (min_game_z -1, block
    /// bases 0/3/6), [3, 2, *] Hidden at all levels,
    /// ceiling tile [2, 1, 1] Hidden over a visible room.
    fn lit_scene() -> crate::frame::LightingScene {
        let visible = lighting::TileLight::new(proto::LitLevel::BRIGHT, 1).outside(true);
        let mut grid = lighting::LightGrid::filled([0, 0, -1], [5, 5, 3], visible);
        for z in [-1, 0, 1] {
            grid.set(3, 2, z, lighting::TileLight::BLANK.outside(true));
        }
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

    fn block(id: u32) -> mesher::block::Block {
        mesher::block::Block {
            id,
            color: [0.5, 0.5, 0.5, 1.0],
            pass: mesher::block::Pass::Opaque,
            tex_layers: None,
        }
    }

    /// Map with real contents on the Hidden tile, a ceiling
    /// slab + upper wall over the room, player floor.
    fn base_map() -> mesher::chunk::ChunkMap {
        let scale = mesher::scale::WorldScale::default();
        let mut map = mesher::chunk::ChunkMap::new(scale);
        map.add_chunk([0, 0], 3);
        for bz in 3..6 {
            map.set_global_block(3, 2, bz, block(42));
        }
        map.set_global_block(2, 1, 6, block(7)); // ceiling slab
        map.set_global_block(2, 1, 7, block(42)); // upper wall
        map.set_global_block(2, 2, 3, block(9)); // player floor
        map
    }

    #[test]
    fn fp_raster_unseen_black_volume_floor_and_empty_air_above() {
        let lit = lit_scene();
        let mut map = base_map();
        apply_visibility_mask_ceiling(&mut map, &lit, Some(0));
        for bz in 3..6 {
            assert!(map.block_at(3, 2, bz).is_air(), "hidden contents masked at {bz}");
        }
        stamp_fp_unseen_raster(&mut map, &lit, fp());
        for bz in 3..6 {
            let b = map.block_at(3, 2, bz);
            assert_eq!(b.id, u32::MAX, "black volume sentinel at {bz}");
            assert_eq!(b.color, [0.0, 0.0, 0.0, 1.0]);
            assert!(b.tex_layers.is_none());
        }
        // Black floor slab below: base block only.
        assert_eq!(map.block_at(3, 2, 0).id, u32::MAX);
        assert!(map.block_at(3, 2, 1).is_air() && map.block_at(3, 2, 2).is_air());
        // Nothing stamped above the player.
        for bz in 6..9 {
            assert!(map.block_at(3, 2, bz).is_air(), "air above at {bz}");
        }
        // Orbit stamps nothing.
        let mut orbit = base_map();
        apply_visibility_mask(&mut orbit, &lit);
        stamp_fp_unseen_raster(&mut orbit, &lit, ScenePolicy::Orbit);
        assert!(orbit.block_at(3, 2, 3).is_air());
    }

    #[test]
    fn fp_raster_ceiling_slab_kept_orbit_drops_it() {
        let lit = lit_scene();
        let mut map = base_map();
        apply_visibility_mask_ceiling(&mut map, &lit, Some(0));
        assert_eq!(map.block_at(2, 1, 6).id, 7, "ceiling slab kept in FP");
        assert!(map.block_at(2, 1, 7).is_air(), "upper wall still masked");
        let mut orbit = base_map();
        apply_visibility_mask(&mut orbit, &lit);
        assert!(orbit.block_at(2, 1, 6).is_air(), "orbit drops the slab");
    }

    #[test]
    fn fp_raster_own_tile_fine_omitted_neighbour_and_above_kept() {
        let mut map = base_map();
        let mut layer = FineLayer::new(3 * FINE);
        // Volumes at the player tile level 1 (game z 0,
        // min -1), the neighbour tile, and the level above.
        for (tile, z0) in [((2, 2), 3 * FINE), ((3, 2), 3 * FINE), ((2, 2), 6 * FINE)] {
            layer.insert(mesher::fine::FineVolume::new(tile, z0, 3 * FINE));
        }
        remove_own_tile_fine_raster(&mut map, &mut layer, -1, fp());
        assert_eq!(layer.volumes_for_tile((2, 2)).len(), 1, "above volume kept");
        assert_eq!(layer.volumes_for_tile((2, 2))[0].z0, 6 * FINE);
        assert_eq!(layer.volumes_for_tile((3, 2)).len(), 1, "neighbour kept");
        // Orbit removes nothing.
        let mut layer = FineLayer::new(3 * FINE);
        layer.insert(mesher::fine::FineVolume::new((2, 2), 3 * FINE, 3 * FINE));
        remove_own_tile_fine_raster(&mut map, &mut layer, -1, ScenePolicy::Orbit);
        assert_eq!(layer.volumes_for_tile((2, 2)).len(), 1);
    }

    #[test]
    fn fp_raster_radius_prune_airs_beyond_bound_only() {
        let scale = mesher::scale::WorldScale::default();
        let mut map = mesher::chunk::ChunkMap::new(scale);
        // Player [2, 2, 0], radius 48: x=50 inside, x=51 out.
        for x in [2, 50, 51] {
            map.add_chunk(mesher::chunk::ChunkMap::chunk_coord_of(x, 2), 3);
            map.set_global_block(x, 2, 3, block(9));
        }
        prune_beyond_fp_radius(&mut map, fp());
        assert_eq!(map.block_at(2, 2, 3).id, 9);
        assert_eq!(map.block_at(50, 2, 3).id, 9, "at the bound: kept");
        assert!(map.block_at(51, 2, 3).is_air(), "past the bound: aired");
        // Orbit prunes nothing.
        let mut orbit = mesher::chunk::ChunkMap::new(scale);
        orbit.add_chunk(mesher::chunk::ChunkMap::chunk_coord_of(51, 2), 3);
        orbit.set_global_block(51, 2, 3, block(9));
        prune_beyond_fp_radius(&mut orbit, ScenePolicy::Orbit);
        assert_eq!(orbit.block_at(51, 2, 3).id, 9);
    }
}
