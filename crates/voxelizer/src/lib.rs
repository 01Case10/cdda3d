//! Voxelizer core (plan §8): turns tileset sprites into block face
//! textures, a material table, a billboard sprite atlas, furniture
//! extrusion models, attribution, a contact sheet and a missing log.
//! Everything iterates in sorted order so reruns are byte-identical.

pub mod analyze;
pub mod archetypes;
pub mod classify;
pub mod color;
pub mod decor;
pub mod effects;
pub mod faces;
pub mod generate;
pub mod material;
pub mod multitile;
pub mod noise;
pub mod overrides;
pub mod props;
pub mod quilt;
pub mod shore;
pub mod vehicle;

use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tileset::{resolve, Stage, TileEntry, Tileset};

pub use analyze::*;
pub use archetypes::*;
pub use classify::*;
pub use color::*;
pub use decor::*;
pub use effects::*;
pub use faces::*;
pub use generate::*;
pub use material::*;
pub use multitile::*;
pub use noise::*;
pub use overrides::*;
pub use props::*;
pub use quilt::*;
pub use shore::*;

/// Deterministic placeholder: magenta/black checker (plan §8 fallback).
pub fn placeholder_image(size: u32) -> RgbaImage {
    let mut img = RgbaImage::new(size, size);
    let cell = (size / 4).max(1);
    for y in 0..size {
        for x in 0..size {
            let on = ((x / cell) + (y / cell)) % 2 == 0;
            img.put_pixel(
                x,
                y,
                if on {
                    Rgba([255, 0, 255, 255])
                } else {
                    Rgba([0, 0, 0, 255])
                },
            );
        }
    }
    img
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpriteUv {
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub sheet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialOut {
    pub id: String,
    pub resolved_id: String,
    pub resolution: String,
    pub material_index: usize,
    pub top_layer: usize,
    pub side_layer: usize,
    pub bottom_layer: usize,
    /// The vehicle composer's sprite: for a rotation-list
    /// fg this is the _rotE element's own layer; for every
    /// other entry it equals top_layer.
    pub sprite_layer: usize,
    pub height_voxels: u32,
    pub transparency: String, // "opaque" | "cutout" | "transparent"
    pub cutout: bool,
    pub transparent: bool,
    pub tint: [u8; 3],
    pub sub_model: Option<SubModel>,
    pub multitile: bool,
    /// Tiling plan P2: subtile name -> one layer PER fg variant,
    /// in fg-list (rotation-index) order. Serialized as a JSON
    /// array; the engine loader also accepts the pre-plan single
    /// number (a one-variant list).
    pub subtile_layers: BTreeMap<String, Vec<usize>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubModel {
    pub mode: String, // "extruded" | "box" | "full_block"
    pub height_voxels: u32,
    /// [x, y] sprite-pixel columns that are solid (extruded mode).
    pub columns: Vec<[u32; 2]>,
}

#[derive(Debug, Default)]
pub struct RunReport {
    pub materials: usize,
    pub missing: Vec<(String, String)>, // (id, failed stage note)
    pub stage_counts: BTreeMap<String, usize>,
    pub layers: usize,
    pub sprites: usize,
}

pub struct VoxelizerConfig {
    pub season: String,
    pub tile_size: u32,
    pub overrides: Overrides,
    pub looks_like: BTreeMap<String, String>,
    /// Extra ids to materialize beyond the tileset's own entry ids.
    pub extra_ids: Vec<String>,
    pub tileset_license_text: Option<String>,
    /// Stage F: emit `materials.json` in the v2 form (a
    /// `{"version": 2, "materials": [...], "macros": [...]}` object
    /// plus `macro_<layer>_color.png` / `macro_<layer>_height.png`
    /// files beside it) instead of the v1 bare array. Stage G: the
    /// v2 object also gains a `models` table (solid prop models
    /// for segmentable furniture) when any furniture segments.
    /// Stage F part 2: the v2 object also gains a `shores` table
    /// (per-mask shoreline top-face variants for the primary
    /// water material, §10.1) plus `shore_<layer>.png` files
    /// beside it, when water/dirt/grass families all pool.
    /// Default false: the v1 output stays byte-identical to the
    /// pre-v2 pipeline.
    pub emit_v2: bool,
}

impl Default for VoxelizerConfig {
    fn default() -> Self {
        VoxelizerConfig {
            season: "spring".into(),
            tile_size: 32,
            overrides: Overrides::default(),
            looks_like: BTreeMap::new(),
            extra_ids: Vec::new(),
            tileset_license_text: None,
            emit_v2: false,
        }
    }
}

/// Load a sprite image for a reference: decomposed PNG file, resized
/// (nearest) is NOT done here — the raw sprite is returned at its real
/// size; face generation crops/anchors it.
pub fn load_sprite_image(
    ts: &Tileset,
    entry: &TileEntry,
    r: &tileset::SpriteRef,
) -> Option<RgbaImage> {
    let p = r.primary()?;
    if let Some(name) = p.name() {
        let geom = ts.sprites_by_name.get(name)?;
        let path = geom.png_path.as_ref()?;
        image::open(path).ok().map(|i| i.to_rgba8())
    } else if let Some(idx) = p.index() {
        // Composed form: slice the sheet image.
        let file = entry.sheet_file.as_ref()?;
        let geom = ts.sprites_by_index.get(&(file.clone(), idx))?;
        let sheet_path = ts.root.join(file);
        let sheet = image::open(&sheet_path).ok()?.to_rgba8();
        let across = ts
            .sheets
            .get(file)
            .and_then(|s| s.sprites_across)
            .unwrap_or_else(|| sheet.width() / geom.width.max(1));
        let sx = (idx % across) * geom.width;
        let sy = (idx / across) * geom.height;
        if sx + geom.width > sheet.width() || sy + geom.height > sheet.height() {
            return None;
        }
        Some(image::imageops::crop_imm(&sheet, sx, sy, geom.width, geom.height).to_image())
    } else {
        None
    }
}

/// The FG sprite a terrain model is built from. For a
/// multitile entry the base fg is often just the
/// unconnected variant (a lone fence post); the model
/// builders want the "center" variant -- the full
/// straight segment / connected face. Falls back to the
/// entry's own fg when no center variant exists.
pub fn terrain_fg_image(ts: &Tileset, entry: &TileEntry) -> Option<RgbaImage> {
    // "_olight" variants are a floor plus a drawn
    // overhead light fixture (fg = "overhead_light",
    // bg = the floor sprite). The fixture belongs to
    // the lighting system, not the terrain model:
    // build from the floor alone. (Building from the
    // lamp produced a black slab with a grey smudge.)
    if !entry.ids.is_empty()
        && entry.ids.iter().all(|i| i.ends_with("_olight"))
    {
        if let Some(bg) = entry
            .bg
            .as_ref()
            .and_then(|r| load_sprite_image(ts, entry, r))
        {
            return Some(bg);
        }
    }
    let img = if let Some(center) = entry.additional_tiles.get("center") {
        center
            .fg
            .as_ref()
            .and_then(|r| load_sprite_image(ts, center, r))
            .or_else(|| {
                entry.fg.as_ref().and_then(|r| load_sprite_image(ts, entry, r))
            })
    } else {
        entry.fg.as_ref().and_then(|r| load_sprite_image(ts, entry, r))
    }?;
    // Overlay entries (locked / pickable / alarmed
    // variants): the fg is a small status icon
    // ("pickable", "armed_trap") and the object itself
    // is the bg sprite, named by tile id. Composite the
    // icon over the object, exactly as the 2D tile
    // draws -- building from the icon alone produced a
    // modal-colour slab with a glyph on it.
    let opaque = img.pixels().filter(|px| px[3] >= 128).count();
    if opaque < 64 {
        if let Some(bg) = entry
            .bg
            .as_ref()
            .and_then(|r| load_sprite_image(ts, entry, r))
        {
            return Some(composite_over(&bg, &img));
        }
    }
    Some(img)
}

/// The image a material's block faces are generated from.
/// A wall-like entry (the `is_wall_like` set: walls, fences,
/// benches, conduits — sprites that are SIDE elevations)
/// whose fg is genuinely see-through — alpha holes in the
/// cutout band `alpha_flags` recognises, over a substantial
/// opaque body (a fence: posts and mesh, with the holes and
/// the sky above the mesh line transparent) — is used
/// ALONE: the entry's bg is the ground the 2D tile stands
/// on (t_chainfence's bg is t_pavement), and compositing
/// over it bakes that ground into every face, fills the
/// holes, and leaves `analyze_alpha` nothing to classify,
/// so the material exports opaque and the coarse renderer
/// draws a solid wall. Every other entry keeps the
/// fg-over-bg composite: wall-like entries whose fg is
/// fully opaque are byte-identical either way (alpha-over
/// with an opaque fg returns the fg verbatim); ground and
/// floor entries keep the composite because their bg
/// showing through a sparse fg IS the tile (grass blades
/// over dirt, gate 5.3); and overlay entries — fg a small
/// status icon, the object itself in bg, the same
/// <64-opaque-pixel shape `terrain_fg_image` guards — keep
/// the composite because their fg alone is not the object.
pub fn face_entry_image(
    ts: &Tileset,
    entry: &TileEntry,
    wall_like: bool,
) -> Option<RgbaImage> {
    face_entry_image_fg(ts, entry, wall_like, entry.fg.as_ref())
}

/// [`face_entry_image`] for one SPECIFIC fg ref instead of the
/// entry's primary fg (composed tiling-P2 × fence-alpha merge):
/// the multitile variant export walks each fg-list item in
/// turn, and the alpha-preservation rule must apply per
/// variant — a see-through variant (the chainfence edge
/// drawings) is used alone, exactly as the primary fg would
/// be, while opaque variants keep the fg-over-bg composite
/// (byte-identical either way).
pub fn face_entry_image_fg(
    ts: &Tileset,
    entry: &TileEntry,
    wall_like: bool,
    fg_ref: Option<&tileset::SpriteRef>,
) -> Option<RgbaImage> {
    if wall_like {
        let fg = fg_ref.and_then(|r| load_sprite_image(ts, entry, r));
        if let Some(f) = fg {
            let a = analyze_alpha(&f);
            let opaque = f.pixels().filter(|px| px[3] >= 128).count();
            if opaque >= 64 && a.has_holes && a.transparent_fraction > 0.02 {
                return Some(f);
            }
        }
    }
    composite_entry_fg(ts, entry, fg_ref)
}

/// Composite an entry's fg over its bg (either may be absent).
pub fn composite_entry(ts: &Tileset, entry: &TileEntry) -> Option<RgbaImage> {
    composite_entry_fg(ts, entry, entry.fg.as_ref())
}

/// Composite an entry with a SPECIFIC fg ref instead of the
/// entry's primary fg (tiling plan P2): the multitile variant
/// export composites each fg-list item in turn, so the dedicated
/// per-orientation drawings all reach the layer set. The bg is
/// still the entry's own (primary) bg.
pub fn composite_entry_fg(
    ts: &Tileset,
    entry: &TileEntry,
    fg_ref: Option<&tileset::SpriteRef>,
) -> Option<RgbaImage> {
    let bg = entry
        .bg
        .as_ref()
        .and_then(|r| load_sprite_image(ts, entry, r));
    let fg = fg_ref.and_then(|r| load_sprite_image(ts, entry, r));
    match (bg, fg) {
        (Some(b), Some(f)) => Some(composite_over(&b, &f)),
        (None, Some(f)) => Some(f),
        (Some(b), None) => Some(b),
        (None, None) => None,
    }
}

/// The _rotE element's image when an entry's fg is
/// exactly a rotation-variant list (every name ending in
/// _rotE/_rotN/_rotS/_rotW): the canonical side elevation
/// a vehicle part is composed from. The block faces are
/// built from primary(), which for such a list is the
/// first element — for the bicycle wheel the edge-on
/// _rotN drawing, 4px wide. Returns None for any other fg.
fn rotation_east_image(ts: &Tileset, entry: &TileEntry) -> Option<RgbaImage> {
    // Wheel entries only: their rotation variants are
    // viewpoints (side elevation vs edge-on), while other
    // parts' variants are same-projection redraws whose
    // primary the composition is already built on.
    if !entry.ids.iter().any(|id| id.contains("wheel")) {
        return None;
    }
    let fg = entry.fg.as_ref()?;
    let mut names = Vec::new();
    fg.all_names(&mut names);
    if names.len() < 2 {
        return None;
    }
    fn rot_tail(n: &str) -> &str {
        n.rsplit('_').next().unwrap_or("")
    }
    if !names
        .iter()
        .all(|n| matches!(rot_tail(n), "rotE" | "rotN" | "rotS" | "rotW"))
    {
        return None;
    }
    let east = names.iter().find(|n| rot_tail(n) == "rotE")?;
    load_sprite_image(ts, entry, &tileset::SpriteRef::Name(east.clone()))
}

/// Stage G: encode one prop model for the v2 `models` table.
///
/// Encoding (the engine loader in crates/engine/src/materials.rs
/// is the other half of this contract): `palette` holds the
/// model's distinct RGB colors in first-appearance order over
/// the voxel scan; `voxels` is a hex string with exactly four
/// lowercase hex digits per voxel — the voxel's palette index —
/// in [`PropModel`]'s own layout (index `(y * depth + z) *
/// width + x`, i.e. y-major, then z, then x). Index `0xFFFF` is
/// the reserved EMPTY marker (no voxel), so a palette may hold
/// at most 0xFFFF entries. Alpha is dropped: model voxels are
/// opaque solids by construction (cutout/transparency stay with
/// the material's texture layers, which serve unmodeled
/// materials). Returns `None` if the palette overflows the
/// index space — not reachable for real sprites (a 32x64 sprite
/// has at most 2048 pixels), but the encoding must never wrap
/// an index into the EMPTY marker.
fn encode_prop_model(
    material_index: usize,
    model: &PropModel,
    kind: Option<crate::props::TerrainModelKind>,
    surface: Option<crate::props::TerrainSurface>,
) -> Option<serde_json::Value> {
    use std::collections::HashMap;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    // Palette key includes the emissive code: the same
    // RGB glowing and plain are distinct palette entries,
    // so per-voxel emissive survives palette encoding.
    let mut emissive_palette: Vec<u8> = Vec::new();
    let mut index_of: HashMap<([u8; 3], u8), u16> = HashMap::new();
    let mut hex = String::with_capacity(model.voxels.len() * 4);
    for (vi, v) in model.voxels.iter().enumerate() {
        let idx = match v {
            None => u16::MAX,
            Some(px) => {
                let rgb = [px[0], px[1], px[2]];
                let code = model.emissive.get(vi).copied().unwrap_or(0);
                match index_of.get(&(rgb, code)) {
                    Some(&i) => i,
                    None => {
                        if palette.len() >= u16::MAX as usize {
                            return None;
                        }
                        let i = palette.len() as u16;
                        palette.push(rgb);
                        emissive_palette.push(code);
                        index_of.insert((rgb, code), i);
                        i
                    }
                }
            }
        };
        hex.push_str(&format!("{idx:04x}"));
    }
    let mut entry = serde_json::json!({
        "material_index": material_index,
        "size": model.size,
        "palette": palette,
        "voxels": hex,
    });
    // Terrain wiring (2026-11-18): terrain entries record
    // how the engine seats the model on the snapshot path
    // (ground / fence / standing). Furniture entries omit
    // the field -- absence means standing, the pre-wiring
    // behaviour, so older readers are unaffected.
    if let Some(kind) = kind {
        entry["kind"] = serde_json::json!(kind.as_str());
    }
    // Surface treatment (terrain item 2 follow-up,
    // 2026-11-23): a terrain model whose surface is
    // shaded specially by the engine (puddles: water)
    // records it the same additive way; absence means
    // no treatment.
    if let Some(surface) = surface {
        entry["surface"] = serde_json::json!(surface.as_str());
    }
    // Per-voxel emissive (card readers): parallel to
    // `palette`, omitted when all zero so plain models
    // encode byte-identically to before.
    if emissive_palette.iter().any(|&c| c != 0) {
        entry["emissive_palette"] = serde_json::json!(emissive_palette);
    }
    Some(entry)
}

/// Run the full pipeline into `out_dir`.
pub fn run(ts: &Tileset, cfg: &VoxelizerConfig, out_dir: &Path) -> Result<RunReport, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let blocks_dir = out_dir.join("blocks");
    std::fs::create_dir_all(&blocks_dir).map_err(|e| e.to_string())?;
    let tile = cfg.tile_size;

    // Id universe: tileset entries + extras, sorted. Overlay-dir
    // additions (`billboard_only`) are excluded: they resolve in
    // the billboard tables/atlas below, but an overlay alias is
    // not a voxel material (see tileset::Tileset::billboard_only).
    let mut ids: Vec<String> = ts
        .entries
        .keys()
        .filter(|id| !ts.billboard_only.contains(*id))
        .cloned()
        .collect();
    for e in &cfg.extra_ids {
        if !ids.contains(e) {
            ids.push(e.clone());
        }
    }
    ids.sort();
    ids.dedup();

    let mut report = RunReport::default();
    let mut materials: Vec<MaterialOut> = Vec::new();
    // Stage F (v2 only): generated ground macros, in material
    // order — (material_index, color, height). Filled during the
    // material loop when `cfg.emit_v2`; written after it.
    let mut macros: Vec<(usize, RgbaImage, image::GrayImage)> = Vec::new();
    // Stage G (v2 only): solid prop models for furniture materials
    // whose sprite segments, in material order —
    // (material_index, model). Filled during the material loop
    // when `cfg.emit_v2`; written after it.
    let mut models: Vec<(
        usize,
        PropModel,
        Option<crate::props::TerrainModelKind>,
        Option<crate::props::TerrainSurface>,
    )> = Vec::new();
    // Stage F part 2 (v2 only): the first poolable family per
    // ground class (grass/dirt/water), for the §10.1 shore set —
    // the shore textures are generated from the Stage C/E
    // generated textures of these families, not from sprites.
    let mut shore_families: BTreeMap<MaterialClass, Vec<RgbaImage>> = BTreeMap::new();
    // Stage F part 2 (v2 only): terrain materials classifying as
    // Water, in material order. The shore set attaches to ONE of
    // them (see the writing code below).
    let mut shore_water_materials: Vec<usize> = Vec::new();
    let mut layers: Vec<RgbaImage> = Vec::new(); // global layer list
    let mut missing_lines: Vec<String> = Vec::new();

    let push_layer = |layers: &mut Vec<RgbaImage>, img: RgbaImage| -> usize {
        layers.push(img);
        layers.len() - 1
    };

    for (mat_idx, id) in ids.iter().enumerate() {
        let res = resolve(ts, id, &cfg.looks_like, None, &cfg.season);
        *report
            .stage_counts
            .entry(res.stage.name().to_string())
            .or_insert(0) += 1;
        // Filler is a coverage stage (5.10), not a material: an id that
        // only reaches the generic filler has no real material, so it
        // gets the placeholder + a missing.log line (plan §8 fallback).
        if res.stage == Stage::Missing || res.stage == Stage::Filler {
            // Sprite-independent registry (2026-11-30):
            // a tiny set of terrain ids has NO tileset
            // entry in any tileset (the willows in
            // UltiCa) but a dedicated builder keyed by id
            // (props::sprite_independent_terrain). Consult
            // it BEFORE the placeholder: without this hook
            // the `continue` below skips all model
            // generation, so extra_ids alone could only
            // ever give these ids placeholder materials.
            // Any id not in the registry falls through to
            // the placeholder path byte-identically.
            if let Some((model, kind, (top_img, side_img, bottom_img))) =
                crate::props::sprite_independent_terrain(id)
            {
                let top = push_layer(&mut layers, top_img);
                let side = push_layer(&mut layers, side_img);
                let bottom = push_layer(&mut layers, bottom_img);
                materials.push(MaterialOut {
                    id: id.clone(),
                    resolved_id: id.clone(),
                    resolution: "sprite_independent".into(),
                    material_index: mat_idx,
                    top_layer: top,
                    side_layer: side,
                    bottom_layer: bottom,
                    sprite_layer: top,
                    height_voxels: 1,
                    transparency: "opaque".into(),
                    cutout: false,
                    transparent: false,
                    tint: [255, 255, 255],
                    sub_model: None,
                    multitile: false,
                    subtile_layers: BTreeMap::new(),
                });
                if cfg.emit_v2 {
                    models.push((mat_idx, model, Some(kind), None));
                }
                continue;
            }
            let note = format!("{id}\tmissing after exact/variant/season/looks_like (filler-only)");
            missing_lines.push(note.clone());
            report.missing.push((id.clone(), note));
            let ph = placeholder_image(tile);
            let top = push_layer(&mut layers, ph.clone());
            let side = push_layer(&mut layers, ph.clone());
            let bottom = push_layer(&mut layers, ph);
            materials.push(MaterialOut {
                id: id.clone(),
                resolved_id: id.clone(),
                resolution: "missing".into(),
                material_index: mat_idx,
                top_layer: top,
                side_layer: side,
                bottom_layer: bottom,
                sprite_layer: top,
                height_voxels: 3,
                transparency: "opaque".into(),
                cutout: false,
                transparent: false,
                tint: [255, 255, 255],
                sub_model: None,
                multitile: false,
                subtile_layers: BTreeMap::new(),
            });
            continue;
        }
        let entry = res.entry.unwrap().clone();
        let wall_like = is_wall_like(id, &entry);
        // Coloured-wall family (Mockup C): scale sprite
        // saturation x0.35 before ANY baking from it — layers,
        // wall cap, subtile variants, prop-model palette — so
        // every surface of the material agrees. Non-family ids
        // pass through untouched.
        let sat_scale = coloured_wall_saturation_scale(id);
        let recolour = |img: RgbaImage| -> RgbaImage {
            match sat_scale {
                Some(s) => scale_image_saturation(&img, s),
                None => img,
            }
        };
        let sprite = composite_entry(ts, &entry).map(&recolour);
        // Faces come from the face image (see-through
        // wall-like fg alone, everything else the composite);
        // `sprite` stays the composite for colour sampling
        // (palettes, macros, shores), where the bg is real
        // content.
        let face = face_entry_image(ts, &entry, wall_like).map(&recolour);
        let (sprite_top, alpha) = match &face {
            Some(img) => {
                let t = make_top_face(img, ts, &entry, tile);
                let a = analyze_alpha(&t);
                (t, a)
            }
            None => (
                placeholder_image(tile),
                analyze_alpha(&placeholder_image(tile)),
            ),
        };
        let is_furniture = id.starts_with("f_");
        // Side: wall sides stay the sprite verbatim (its trim band
        // sits at the wall's top and its baseboard at its bottom —
        // their correct positions on a side face; see the Stage F
        // part 2 record). Non-wall sides follow the edge-row rule.
        let side_img = make_side_face(&sprite_top, wall_like, mat_idx as u32);
        // Top: Stage F part 2 generated end-cap for wall materials.
        // A wall sprite has no top-face pixels (sprite-anatomy §4),
        // so a wall's top is generated from its family palette
        // (generate_wall_cap), never the sprite lying flat. Only
        // the top layer changes: side, bottom and subtile (side
        // variant) layers keep the sprite. Furniture is excluded —
        // its top feeds the extrusion columns.
        //
        // Multitile ground (terrain, fields, roads — not walls,
        // not furniture): the entry's base fg is the UNCONNECTED
        // variant by tileset convention — in the 2D game the base
        // sprite is what an isolated tile draws (for water, a
        // lone puddle composited over grass). A voxel block's
        // plain face is the opposite default: the fully-connected
        // CENTER variant, with connection shaping left to the
        // variant systems (shore tops for water). Taking the
        // base sprite as the plain top made every connected
        // water tile — interiors above all, which keep the plain
        // top by the shore rule — render as its own separate
        // puddle. The alpha flags follow the face actually used.
        let (top_img, alpha) = if wall_like && !is_furniture && tile == TEXTURE_SIZE {
            let family: Vec<RgbaImage> = family_sprites(ts, &entry)
                .into_iter()
                .map(&recolour)
                .collect();
            if family.is_empty() {
                (sprite_top.clone(), alpha)
            } else {
                let palette = analyze_image(&sprite_top, 5).palette;
                let class = classify(
                    id,
                    Some(TileKind::from_id_prefix(id)),
                    Some(&palette),
                    &cfg.overrides,
                )
                .class;
                (generate_wall_cap(class, &family).image, alpha)
            }
        } else if entry.multitile && !wall_like && !is_furniture {
            match entry.additional_tiles.get("center").and_then(|sub| {
                face_entry_image(ts, sub, wall_like)
                    .map(&recolour)
                    .map(|img| make_top_face(&img, ts, sub, tile))
            }) {
                Some(t) => {
                    let a = analyze_alpha(&t);
                    (t, a)
                }
                None => (sprite_top.clone(), alpha),
            }
        } else {
            (sprite_top.clone(), alpha)
        };
        let bottom_img = darken(&side_img, 0.5);
        // Tiling plan P3 (D2-A): doors and windows are objects —
        // the picture goes on the SIDE faces (front and back; the
        // wall-parallel faces are culled against the neighbouring
        // wall blocks, so no separate jamb layer is ever visible
        // in a wall line), and the top of the column becomes the
        // thin frame edge. The bottom keeps the darkened
        // edge-stretch (a door's bottom rail in shadow).
        let (top_img, side_img) = if is_door_window_object(id) && !is_furniture {
            (door_frame_top(&sprite_top, tile), sprite_top.clone())
        } else {
            (top_img, side_img)
        };
        let top_layer = push_layer(&mut layers, top_img.clone());
        let side_layer = push_layer(&mut layers, side_img);
        let bottom_layer = push_layer(&mut layers, bottom_img);
        let sprite_layer = rotation_east_image(ts, &entry)
            .map(|img| push_layer(&mut layers, img))
            .unwrap_or(top_layer);

        // Multitile subtile layers (sorted subtile order).
        // Tiling plan P2 (amended): EVERY fg variant of each
        // subtile becomes its own layer, in fg-list order — the
        // game's rotation index selects from that list (edge =
        // [ns, ew], corner = [nw, ne, se, sw], end_piece /
        // t_connection = [n, e, s, w]), and the variants are
        // dedicated drawings, not rotations of one another
        // (edge_ew is clean courses; edge_ns rotated would put an
        // end-grain band across the face). The pre-plan export
        // collapsed each list to its primary variant via
        // `composite_entry`, discarding the rest. A `rotates`
        // subtile carrying a single drawing gets baked
        // quarter-turn copies as variants 1..=3 instead — that
        // flag is the tileset's own contract that the one sprite
        // is drawn rotated.
        let mut subtile_layers = BTreeMap::new();
        if entry.multitile {
            for (sub_id, sub) in &entry.additional_tiles {
                let mut variant_layers: Vec<usize> = Vec::new();
                match &sub.fg {
                    Some(fg) => {
                        for variant in fg.variants() {
                            if let Some(img) =
                                face_entry_image_fg(ts, sub, wall_like, Some(&variant))
                                    .map(&recolour)
                            {
                                let t = make_top_face(&img, ts, sub, tile);
                                variant_layers.push(push_layer(&mut layers, t));
                            }
                        }
                    }
                    None => {
                        if let Some(img) =
                            face_entry_image(ts, sub, wall_like).map(&recolour)
                        {
                            let t = make_top_face(&img, ts, sub, tile);
                            variant_layers.push(push_layer(&mut layers, t));
                        }
                    }
                }
                if sub.rotates && variant_layers.len() == 1 {
                    let base = layers[variant_layers[0]].clone();
                    for k in 1..=3 {
                        let rotated = match k {
                            1 => image::imageops::rotate90(&base),
                            2 => image::imageops::rotate180(&base),
                            _ => image::imageops::rotate270(&base),
                        };
                        variant_layers.push(push_layer(&mut layers, rotated));
                    }
                }
                if !variant_layers.is_empty() {
                    subtile_layers.insert(sub_id.clone(), variant_layers);
                }
            }
        }

        let ov = cfg.overrides.entries.get(id);
        if let Some(o) = ov {
            o.validate()
                .map_err(|e| format!("override for {id}: {e}"))?;
        }
        let (height, sub_model) = if is_furniture {
            let h = furniture_height(id, ov);
            let mode = ov
                .map(|o| o.mode.clone())
                .unwrap_or_else(|| "extruded".into());
            let cols = if mode == "extruded" {
                extrusion_columns(&top_img)
            } else {
                Vec::new()
            };
            (
                h,
                Some(SubModel {
                    mode,
                    height_voxels: h,
                    columns: cols,
                }),
            )
        } else if wall_like {
            (3, None)
        } else {
            (1, None)
        };
        let height = ov.and_then(|o| o.height).unwrap_or(height);
        let (cutout, transparent) = alpha_flags(id, &alpha, ov);
        materials.push(MaterialOut {
            id: id.clone(),
            resolved_id: res.resolved_id.clone(),
            resolution: res.stage.name().into(),
            material_index: mat_idx,
            top_layer,
            side_layer,
            bottom_layer,
            sprite_layer,
            height_voxels: height,
            transparency: if transparent {
                "transparent".into()
            } else if cutout {
                "cutout".into()
            } else {
                "opaque".into()
            },
            cutout,
            transparent,
            tint: ov.map(|o| o.tint).unwrap_or([255, 255, 255]),
            sub_model,
            multitile: entry.multitile,
            subtile_layers,
        });

        // Stage F (v2 only): a Grass/Dirt material whose family
        // pools gets a generated macro (Stage D's generate_macro).
        // Classification follows the preview's recipe: palette from
        // the composited sprite's analysis, kind from the id
        // prefix. A family that can't be pooled (no sprites) omits
        // the macro — the engine then keeps the v1 per-tile top
        // face for this material.
        if cfg.emit_v2 {
            if let Some(img) = &sprite {
                let palette = analyze_image(img, 5).palette;
                let class = classify(
                    id,
                    Some(TileKind::from_id_prefix(id)),
                    Some(&palette),
                    &cfg.overrides,
                )
                .class;
                let kind = match class {
                    MaterialClass::Grass => Some(RecipeKind::Grass),
                    MaterialClass::Dirt => Some(RecipeKind::Dirt),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let family = family_sprites(ts, &entry);
                    if !family.is_empty() {
                        let m = generate_macro(kind, &family);
                        macros.push((mat_idx, m.image, m.height));
                    }
                }
            }
        }

        // Stage F part 2 (v2 only): pool the first Grass/Dirt/
        // Water family of the run for the shore set, and remember
        // the terrain water materials. Classification mirrors the
        // macro block above (palette from the composited sprite,
        // kind from the id prefix).
        if cfg.emit_v2 {
            if let Some(img) = &sprite {
                let palette = analyze_image(img, 5).palette;
                let class = classify(
                    id,
                    Some(TileKind::from_id_prefix(id)),
                    Some(&palette),
                    &cfg.overrides,
                )
                .class;
                // First poolable family per class wins, except
                // the canonical source ids (t_grass / t_dirt /
                // t_water_dp — the trio the Stage E gate composes)
                // always take over their class, so the shore
                // set's sources are named, not accidental.
                let canonical = matches!(
                    (class, id.as_str()),
                    (MaterialClass::Grass, "t_grass")
                        | (MaterialClass::Dirt, "t_dirt")
                        | (MaterialClass::Water, "t_water_dp")
                );
                if matches!(
                    class,
                    MaterialClass::Grass | MaterialClass::Dirt | MaterialClass::Water
                ) && (canonical || !shore_families.contains_key(&class))
                {
                    let family = family_sprites(ts, &entry);
                    if !family.is_empty() {
                        shore_families.insert(class, family);
                    }
                }
                if class == MaterialClass::Water && id.starts_with("t_") {
                    shore_water_materials.push(mat_idx);
                }
            }
        }

        // Stage G (v2 only): a furniture material gets its prop
        // model in the v2 `models` table via the view-routed
        // props::model_for (front-view archetype/solid for most
        // ids; the G.3 rework's view-faithful builders for the
        // pinned top-down / end-on ids); the engine loader
        // documents the encoding (crates/engine/src/materials.rs).
        // Furniture model_for declines (no segmentation, no
        // readable plan/cap) keeps the extruded-sprite sub_model
        // it already carries — models replace the extrusion only
        // where a prop model exists.
        if cfg.emit_v2 {
            if let Some(img) = &sprite {
                // Furniture takes the prop builders; terrain
                // takes the terrain builders (fence, trees --
                // ids whose block rendering is a textured
                // cube). Each declines ids it does not serve.
                let model: Option<(
                    PropModel,
                    Option<crate::props::TerrainModelKind>,
                    Option<crate::props::TerrainSurface>,
                )> = if is_furniture {
                    model_for(id, img).map(|m| (m, None, None))
                } else {
                    // Terrain builders read the FG sprite
                    // alone: the composite bakes the bg
                    // (grass under a tree) into the
                    // silhouette they measure.
                    // t_chainfence keeps its base fg: its
                    // approved model samples colours from
                    // it and the builder is geometric.
                    let fg = if id == "t_chainfence"
                        || id.starts_with("t_chainfence_season")
                    {
                        entry
                            .fg
                            .as_ref()
                            .and_then(|r| load_sprite_image(ts, &entry, r))
                    } else {
                        terrain_fg_image(ts, &entry).map(&recolour)
                    };
                        // Puddles (terrain item 2) are an
                        // overlay on their entry's bg
                        // ground: the builder needs the
                        // underlay sprite as well as the
                        // FG. Other terrain reads FG alone.
                        // Card readers (B1): bg is the reader
                        // housing, fg only the zone emblem —
                        // the panel builder composites them.
                        let underlay = if id.starts_with("t_puddle")
                            || id.starts_with("t_card_")
                        {
                            entry
                                .bg
                                .as_ref()
                                .and_then(|r| load_sprite_image(ts, &entry, r))
                        } else {
                            None
                        };
                        crate::props::terrain_model_for(
                            id,
                            fg.as_ref().unwrap_or(img),
                            underlay.as_ref(),
                        )
                        .map(|(m, k, s)| (m, Some(k), s))
                    };
                if let Some((model, kind, surface)) = model {
                    models.push((mat_idx, model, kind, surface));
                }
            }
        }
    }
    report.materials = materials.len();
    report.layers = layers.len();

    // Write block layers as PNGs (documented choice: PNG layers instead
    // of ktx2 — no dependency-free ktx2 encoder exists for this offline
    // pipeline; PNG is lossless and the engine uploads each PNG as one
    // texture-array layer, so the layer indexing is identical).
    for (i, img) in layers.iter().enumerate() {
        img.save(blocks_dir.join(format!("layer_{i:04}.png")))
            .map_err(|e| e.to_string())?;
    }
    let blocks_manifest = serde_json::json!({
        "format": "png-layers",
        "note": "Each PNG is one texture-array layer (tile_size x tile_size). PNG chosen over ktx2: lossless, no external encoder dependency; layer indices match materials.json exactly.",
        "tile_size": tile,
        "layer_count": layers.len(),
    });
    std::fs::write(
        out_dir.join("blocks.json"),
        serde_json::to_string_pretty(&blocks_manifest).unwrap(),
    )
    .map_err(|e| e.to_string())?;

    // Materials. v1 (default) is the bare array, byte-identical to
    // the pre-v2 pipeline. v2 wraps the same array in an object
    // with a version field and the macro table, and writes each
    // macro's color/height PNGs beside it: macro layer indices are
    // assigned in material order, color = 2j, height = 2j + 1 for
    // the j-th macro, and the files are named by that layer index
    // (`macro_<layer>_color.png` / `macro_<layer>_height.png`).
    if cfg.emit_v2 {
        let mut macro_entries = Vec::new();
        for (j, (mat_idx, color, height)) in macros.iter().enumerate() {
            let (color_layer, height_layer) = (2 * j, 2 * j + 1);
            color
                .save(out_dir.join(format!("macro_{color_layer:04}_color.png")))
                .map_err(|e| e.to_string())?;
            height
                .save(out_dir.join(format!("macro_{height_layer:04}_height.png")))
                .map_err(|e| e.to_string())?;
            macro_entries.push(serde_json::json!({
                "material_index": mat_idx,
                "color_layer": color_layer,
                "height_layer": height_layer,
                "span_tiles": color.width() / tile.max(1),
            }));
        }
        let mut v2 = serde_json::json!({
            "version": 2,
            "materials": serde_json::to_value(&materials).unwrap(),
            "macros": macro_entries,
        });
        // Stage F part 2: the `shores` table (§10.1 engine half).
        // Design, decided for this slice and recorded here:
        // - ONE shore set per run, generated from the Stage C/E
        //   generated textures of the run's first poolable
        //   water/dirt/grass families (the same trio the Stage E
        //   gate composes), attached to the primary water
        //   material: `t_water_dp` when the run has it, else the
        //   first terrain water material in material order. The
        //   other water ids (season/underground/moving variants)
        //   keep their plain top faces in this slice — a shore
        //   set per water id would multiply the layer count by
        //   the ~40 water ids of a real tileset for variants the
        //   sample scenes never select.
        // - Mask set: every mask except 0xFF (all-water = an
        //   interior tile, which keeps the plain water texture
        //   byte-for-byte — shore_texture(0xFF) is the identity
        //   by the Stage E gate, so emitting it would waste a
        //   layer). 255 variants, one 32x32 PNG each
        //   (`shore_<layer>.png` beside materials.json, layer
        //   indices assigned in ascending mask order).
        // - The table is present only when all three families
        //   pooled and a terrain water material exists, so a v2
        //   file with no shore set stays byte-identical to the
        //   Stage F/G form.
        if !shore_water_materials.is_empty() {
            let trio = (
                shore_families.get(&MaterialClass::Water),
                shore_families.get(&MaterialClass::Dirt),
                shore_families.get(&MaterialClass::Grass),
            );
            if let (Some(water_fam), Some(dirt_fam), Some(grass_fam)) = trio {
                let primary = shore_water_materials
                    .iter()
                    .copied()
                    .find(|&i| materials[i].id == "t_water_dp")
                    .unwrap_or(shore_water_materials[0]);
                let water = generate(RecipeKind::Water, water_fam).image;
                let dirt = generate(RecipeKind::Dirt, dirt_fam).image;
                let grass = generate(RecipeKind::Grass, grass_fam).image;
                let mut shore_entries = Vec::new();
                for mask in 0..=254u8 {
                    let layer = shore_entries.len();
                    shore_texture(mask, &water, &dirt, &grass)
                        .save(out_dir.join(format!("shore_{layer:04}.png")))
                        .map_err(|e| e.to_string())?;
                    shore_entries.push(serde_json::json!({
                        "material_index": primary,
                        "mask": mask,
                        "layer": layer,
                    }));
                }
                v2["shores"] = serde_json::Value::Array(shore_entries);
            }
        }
        // Stage G: the `models` table is present only when at
        // least one furniture material segmented, so a v2 file
        // with nothing to model stays byte-identical to the
        // Stage F form.
        if !models.is_empty() {
            let entries: Vec<serde_json::Value> = models
                .iter()
                .filter_map(|(mat_idx, m, kind, surface)| {
                    encode_prop_model(*mat_idx, m, *kind, *surface)
                })
                .collect();
            if !entries.is_empty() {
                v2["models"] = serde_json::Value::Array(entries);
            }
        }
        std::fs::write(
            out_dir.join("materials.json"),
            serde_json::to_string_pretty(&v2).unwrap(),
        )
        .map_err(|e| e.to_string())?;
    } else {
        std::fs::write(
            out_dir.join("materials.json"),
            serde_json::to_string_pretty(&materials).unwrap(),
        )
        .map_err(|e| e.to_string())?;
    }

    // Sprite atlas for billboards: pack every named sprite sorted by
    // name, shelf packing at real sizes, carrying w/h/offset.
    let (atlas, uvs) = build_atlas(ts)?;
    atlas
        .save(out_dir.join("sprites.png"))
        .map_err(|e| e.to_string())?;
    std::fs::write(
        out_dir.join("sprites.json"),
        serde_json::to_string_pretty(&uvs).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    report.sprites = uvs.len();

    // Tile-entry -> billboard sprite table (`tile_sprites.json`):
    // the atlas above is keyed by sprite NAME, but creatures are
    // named by tile-entry ID on the wire (a monster type id, the
    // avatar's `player_male`/`player_female`), and an entry's fg
    // is often a different name entirely (`player_male` -> the
    // sprite `skin_brown_m`) or a weighted variant list
    // (`mon_zombie` -> `mon_zombie_1..5`). The billboard atlas
    // resolves ids through this table at load time; without it
    // those creatures composite to nothing.
    let table = tile_sprite_table(ts, &cfg.looks_like, &cfg.season);
    std::fs::write(
        out_dir.join("tile_sprites.json"),
        serde_json::to_string_pretty(&table).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    // M5 MenuGrid layers (`tile_layers.json`): bg + fg
    // rotation/multitile variants per entry, so the
    // engine composites map cells as CDDA draws them
    // with a tileset (tile_sprites carries fg primary
    // only — forest/house/river/road fg over a field bg
    // would show transparent holes without this).
    let tile_layers = tile_layer_table(ts, &cfg.looks_like, &cfg.season);
    std::fs::write(
        out_dir.join("tile_layers.json"),
        serde_json::to_string_pretty(&tile_layers).unwrap(),
    )
    .map_err(|e| e.to_string())?;

    // Contact sheet: one top face per material, grid.
    let contact = build_contact_sheet(&layers, &materials, tile);
    contact
        .save(out_dir.join("contact.png"))
        .map_err(|e| e.to_string())?;

    // Missing log (sorted, one line per id).
    missing_lines.sort();
    std::fs::write(out_dir.join("missing.log"), missing_lines.join("\n") + "\n")
        .map_err(|e| e.to_string())?;

    // Attribution
    let attribution = build_attribution(ts, cfg);
    std::fs::write(out_dir.join("ATTRIBUTION.md"), attribution).map_err(|e| e.to_string())?;

    Ok(report)
}

/// The tile-entry -> sprite-name table written as
/// `tile_sprites.json` beside the billboard atlas. For every
/// tile entry whose fg has a named primary sprite, map the
/// entry id to that sprite name (`SpriteRef::primary`: highest
/// weight, ties by list order — the voxelizer's deterministic
/// stand-in for the game's weighted random pick). Game ids
/// with no entry of their own are then resolved through the
/// full chain (variant/season/`looks_like`, via `resolve`) and
/// mapped the same way, so an id the game would draw via a
/// `looks_like` hop still lands on a real sprite.
pub fn tile_sprite_table(
    ts: &Tileset,
    looks_like: &BTreeMap<String, String>,
    season: &str,
) -> BTreeMap<String, String> {
    let fg_name = |e: &TileEntry| -> Option<String> {
        e.fg.as_ref()
            .and_then(|fg| fg.primary())
            .and_then(|p| p.name().map(|s| s.to_string()))
    };
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (id, e) in &ts.entries {
        if let Some(name) = fg_name(e) {
            out.insert(id.clone(), name);
        }
    }
    for id in looks_like.keys() {
        if out.contains_key(id) {
            continue;
        }
        let res = resolve(ts, id, looks_like, None, season);
        if let Some(e) = res.entry {
            if let Some(name) = fg_name(e) {
                out.insert(id.clone(), name);
            }
        }
    }
    out
}

/// One entry's draw layers in `tile_layers.json`
/// (billboard::atlas::TileLayers shape; duplicated here
/// so the voxelizer does not depend on billboard).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TileLayerOut {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default)]
    pub fg: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multitile: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotates: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub additional: BTreeMap<String, TileLayerOut>,
}

fn layer_out(entry: &TileEntry, subtile: bool) -> TileLayerOut {
    let bg = entry
        .bg
        .as_ref()
        .and_then(|bg| bg.primary())
        .and_then(|p| p.name().map(|s| s.to_string()))
        .filter(|s| !s.is_empty());
    // Rotation-variant lists (rotates entries and
    // multitile subtiles) keep every fg choice in CDDA
    // order; a plain weighted fg collapses to its
    // primary (the deterministic pick, tile_sprites
    // shape) so weighted choices are never mistaken
    // for rotations.
    let fg: Vec<String> = match &entry.fg {
        Some(fg) if entry.rotates || subtile => fg
            .variants()
            .iter()
            .filter_map(|v| v.name().map(|s| s.to_string()))
            .collect(),
        Some(fg) => fg
            .primary()
            .and_then(|p| p.name().map(|s| vec![s.to_string()]))
            .unwrap_or_default(),
        None => Vec::new(),
    };
    TileLayerOut {
        bg,
        fg,
        multitile: entry.multitile,
        rotates: entry.rotates,
        additional: entry
            .additional_tiles
            .iter()
            .map(|(id, sub)| (id.clone(), layer_out(sub, true)))
            .collect(),
    }
}

/// The tile-entry -> draw-layers table written as
/// `tile_layers.json` beside the billboard atlas (M5):
/// every entry with a bg or fg, plus looks_like ids
/// resolved through the full chain (same rule as
/// `tile_sprite_table`).
pub fn tile_layer_table(
    ts: &Tileset,
    looks_like: &BTreeMap<String, String>,
    season: &str,
) -> BTreeMap<String, TileLayerOut> {
    let mut out: BTreeMap<String, TileLayerOut> = BTreeMap::new();
    for (id, e) in &ts.entries {
        let layers = layer_out(e, false);
        if layers.bg.is_some() || !layers.fg.is_empty() {
            out.insert(id.clone(), layers);
        }
    }
    for id in looks_like.keys() {
        if out.contains_key(id) {
            continue;
        }
        let res = resolve(ts, id, looks_like, None, season);
        if let Some(e) = res.entry {
            let layers = layer_out(e, false);
            if layers.bg.is_some() || !layers.fg.is_empty() {
                out.insert(id.clone(), layers);
            }
        }
    }
    out
}

fn build_atlas(ts: &Tileset) -> Result<(RgbaImage, Vec<SpriteUv>), String> {
    // Shelf pack, sorted by name. Width = max sprite width * 8 shelves.
    let mut items: Vec<(&String, &tileset::SpriteGeom)> = ts.sprites_by_name.iter().collect();
    items.sort_by(|a, b| a.0.cmp(b.0));
    let atlas_w: u32 = 512;
    let mut x = 0u32;
    let mut y = 0u32;
    let mut shelf_h = 0u32;
    let mut placements: Vec<(String, u32, u32)> = Vec::new();
    for (name, g) in &items {
        if g.width > atlas_w {
            continue;
        }
        if x + g.width > atlas_w {
            x = 0;
            y += shelf_h;
            shelf_h = 0;
        }
        placements.push(((*name).clone(), x, y));
        x += g.width;
        shelf_h = shelf_h.max(g.height);
    }
    let atlas_h = (y + shelf_h).max(1);
    let mut atlas = RgbaImage::new(atlas_w, atlas_h);
    let mut uvs = Vec::new();
    for (name, px, py) in &placements {
        let g = &ts.sprites_by_name[name];
        if let Some(path) = &g.png_path {
            if let Ok(img) = image::open(path) {
                let img = img.to_rgba8();
                // Coloured-wall family sprites desaturate in
                // the atlas too (Mockup C), so menu/billboard
                // surfaces agree with the voxel material.
                let img = match coloured_wall_sprite_saturation_scale(name) {
                    Some(s) => scale_image_saturation(&img, s),
                    None => img,
                };
                image::imageops::replace(&mut atlas, &img, *px as i64, *py as i64);
            }
        }
        uvs.push(SpriteUv {
            name: name.clone(),
            x: *px,
            y: *py,
            width: g.width,
            height: g.height,
            offset_x: g.offset_x,
            offset_y: g.offset_y,
            sheet: g.sheet_file.clone(),
        });
    }
    Ok((atlas, uvs))
}

fn build_contact_sheet(layers: &[RgbaImage], materials: &[MaterialOut], tile: u32) -> RgbaImage {
    let n = materials.len().max(1);
    let cols = (n as f64).sqrt().ceil() as u32;
    let rows = (n as u32 + cols - 1) / cols;
    let mut img = RgbaImage::new(cols * tile, rows * tile);
    for (i, m) in materials.iter().enumerate() {
        let cx = (i as u32 % cols) * tile;
        let cy = (i as u32 / cols) * tile;
        if let Some(layer) = layers.get(m.top_layer) {
            image::imageops::replace(&mut img, layer, cx as i64, cy as i64);
        }
    }
    img
}

fn build_attribution(ts: &Tileset, cfg: &VoxelizerConfig) -> String {
    let mut s = String::new();
    s.push_str("# Attribution\n\n");
    s.push_str(&format!(
        "Tileset: {} ({})\n\n",
        if ts.name.is_empty() {
            "unknown"
        } else {
            &ts.name
        },
        ts.root.display()
    ));
    s.push_str("Derived textures in this directory are derivative works of the tileset sprites and are licensed under **CC BY-SA 3.0**, with attribution to the original tileset authors (CDDA-Tilesets, I-am-Erk and contributors).\n\n");
    s.push_str("## Per-sheet sources (from tile_info.json)\n\n");
    for (file, sheet) in &ts.sheets {
        s.push_str(&format!(
            "- `{file}`: {}x{} offset ({}, {}){} {}\n",
            sheet.sprite_width,
            sheet.sprite_height,
            sheet.sprite_offset_x,
            sheet.sprite_offset_y,
            if sheet.filler { " [filler]" } else { "" },
            sheet
                .source
                .as_ref()
                .map(|src| format!("source: {src}"))
                .unwrap_or_default()
        ));
    }
    s.push_str("\n## License\n\n");
    s.push_str("Cataclysm: Dark Days Ahead and CDDA-Tilesets are licensed under the Creative Commons Attribution-ShareAlike 3.0 Unported License (http://creativecommons.org/licenses/by-sa/3.0/).\n\n");
    s.push_str("## Third-party notices (from the Tilesets LICENSE.txt)\n\n");
    if let Some(text) = &cfg.tileset_license_text {
        // Everything after the CC BY-SA header paragraph is notices.
        let body = text.splitn(2, "\n\n").nth(1).unwrap_or(text.as_str());
        s.push_str(body);
        if !body.ends_with('\n') {
            s.push('\n');
        }
    } else {
        s.push_str("(LICENSE.txt not supplied to this run.)\n");
    }
    s
}

/// Collect output file list (for golden tests).
pub fn list_outputs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.filter_map(|e| e.ok()) {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push(p);
                }
            }
        }
    }
    out.sort();
    out
}
