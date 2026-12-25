//! Material heuristics: wall detection, furniture heights, extrusion.

use image::RgbaImage;
use tileset::TileEntry;

/// Coloured-wall family (Mockup C, Joey 2026-12-25): CDDA's
/// parametrized interior walls roll a colour variant
/// (`t_wall_b` blue, `t_wall_p` purple, ...) whose UltiCa sprite
/// is ~70% one solid saturated colour (blue/orange S=0.83) —
/// faithful in 2D, a flat neon slab stretched over a voxel
/// block. Joey picked saturation x0.35 (hue/value preserved)
/// over the current look and the x0.6/x0.15 variants, family
/// sheet (incl. pastel washout) in view. The family is 5 bases
/// x 12 colour suffixes = 60 terrain ids; the scale applies to
/// the sprite before any layer/model baking, so side, top cap,
/// subtile variants, prop-model palette and atlas all agree.
/// Returns the saturation scale for a family id, else None.
/// Exact id match only: `t_wall` (beige) and near-misses like
/// `t_wall_broken` are not recoloured.
pub const COLOURED_WALL_SATURATION_SCALE: f32 = 0.35;

const COLOURED_WALL_BASES: [&str; 5] = [
    "t_wall",
    "t_concrete_wall",
    "t_sconc_wall",
    "t_strconc_wall",
    "t_wood_wall",
];
const COLOURED_WALL_COLOURS: [&str; 12] = [
    "b", "g", "p", "P", "r", "w", "y", "gray", "brown", "cyan", "black",
    "orange",
];

pub fn coloured_wall_saturation_scale(id: &str) -> Option<f32> {
    for base in COLOURED_WALL_BASES {
        if let Some(suffix) = id
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('_'))
        {
            if COLOURED_WALL_COLOURS.contains(&suffix) {
                return Some(COLOURED_WALL_SATURATION_SCALE);
            }
        }
    }
    None
}

/// Atlas form of the family rule: billboard/menu sprites are
/// named by family id plus a variant tail (`t_wall_b_edge_ew`,
/// season variants, ...). The `_` boundary keeps `t_wall_brown`
/// from matching `t_wall_b` and `t_wall_broken` out entirely.
pub fn coloured_wall_sprite_saturation_scale(sprite_name: &str) -> Option<f32> {
    for base in COLOURED_WALL_BASES {
        if let Some(rest) = sprite_name
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('_'))
        {
            for colour in COLOURED_WALL_COLOURS {
                if rest == colour
                    || rest
                        .strip_prefix(colour)
                        .is_some_and(|tail| tail.starts_with('_'))
                {
                    return Some(COLOURED_WALL_SATURATION_SCALE);
                }
            }
        }
    }
    None
}

pub fn is_wall_like(id: &str, entry: &TileEntry) -> bool {
    entry.multitile
        && (id.contains("wall")
            || id.contains("fence")
            || id.contains("bench")
            || id.contains("conduit"))
        || id.contains("_wall")
        || id.ends_with("wall")
}

/// Tiling plan P3 (D2-A): terrain doors and windows are single
/// OBJECTS set into a wall line, not field textures — their
/// sprite is a picture of the whole object (frame, panels, knob)
/// and belongs on the vertical faces, once per tile at full
/// height. The generic face rules instead put the picture on the
/// TOP layer (it rendered lying flat on the column) and an
/// edge-stretched strip on the sides, so a coarse door face never
/// showed a door at all. Terrain ids only: furniture (f_) keeps
/// its sub-model path and vehicle parts (vp_) their composer.
pub fn is_door_window_object(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.starts_with("t_") && (id.contains("door") || id.contains("window"))
}

/// Furniture height heuristic (plan §8): tables 1, bookcases 3,
/// beds 1, appliances 2 (in voxels; one z-level = 3 voxels).
pub fn furniture_height(id: &str, ov: Option<&crate::OverrideEntry>) -> u32 {
    if let Some(o) = ov {
        if let Some(h) = o.height {
            return h;
        }
    }
    let id = id.to_ascii_lowercase();
    if id.contains("bookcase")
        || id.contains("bookshelf")
        || id.contains("locker")
        || id.contains("wardrobe")
        || id.contains("cabinet")
    {
        3
    } else if id.contains("fridge")
        || id.contains("oven")
        || id.contains("washer")
        || id.contains("dryer")
        || id.contains("appliance")
        || id.contains("freezer")
    {
        2
    } else {
        // tables, beds, chairs, desks, counters, everything else
        1
    }
}

/// Extruded-silhouette columns: every sprite pixel whose alpha exceeds
/// the cutout threshold is a solid sub-voxel column. Sorted by (y, x)
/// for determinism (pixels() iterates row-major already).
pub fn extrusion_columns(img: &RgbaImage) -> Vec<[u32; 2]> {
    let mut cols = Vec::new();
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 127 {
            cols.push([x, y]);
        }
    }
    cols
}
