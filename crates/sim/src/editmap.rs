//! Classic-menus slice 12: the map editor — CDDA
//! `editmap.cpp` / `editmap.h` (EDITMAP context) on the
//! 0.I-1 base, bounded to the sim's scene tiles.
//!
//! Keys are CDDA's EDITMAP bindings exactly
//! (keybindings.json): directions, wide moves
//! `H`/`J`/`K`/`L`, level `<`/`>` (PgUp/PgDn),
//! `e` EDIT_TERRAIN, `r` EDIT_FURNITURE, `t` EDIT_TRAPS,
//! `f` EDIT_FIELDS, `a` EDIT_RADS, `i` EDIT_ITEMS,
//! `m` EDIT_MONSTER, `o` EDIT_OVERMAP, `v`
//! EDITMAP_SHOW_ALL, `?` HELP_KEYBINDINGS, Esc QUIT.
//! Shape selection follows `select_shape`: Tab
//! (EDITMAP_TAB) enters resizing, `m` (EDITMAP_MOVE)
//! toggles moving the whole selection, `s` (RESIZE)
//! opens the Selection type menu (`r` Rectangle, `f`
//! Filled Rectangle, `l` Line, `c` Filled Circle, `p`
//! Point), `y` (SWAP) swaps origin/target, `z` (START)
//! jumps to the origin, Enter (CONFIRM) keeps the
//! shape, Esc (QUIT) restores the pre-shape cursor.
//! Feature pickers apply to the whole target list
//! (CDDA `apply(...)` over `target_list`); bounded
//! deviation: Enter applies and returns to the editor
//! (CDDA stays in the feature list until CONFIRM_QUIT).
//! `o` (mapgen/overmap edit) is declared unavailable:
//! the sim has no mapgen. Radiation is real stored
//! per-tile state published in the view; it has no
//! gameplay effect in the sim yet (declared).
//!
//! Sprite publishing (Joey's map-surface rule, slice-4
//! overmap shape): `EditmapView` publishes one cell per
//! scene tile in the cursor window with the terrain /
//! furniture / trap / field / item / creature string
//! ids — the CDDA tileset ids the engine resolves
//! against UltiCa — plus the topmost `sprite_id`, its
//! `looks_like` fallback, and a glyph+colour fallback
//! for the Classic grid. ENGINE SEAM (named remainder,
//! mirroring overmap.rs): there is no wire message for
//! this view yet. Landing it means an additive proto
//! `EditmapView` table mirroring these structs, a new
//! Message union member sent before the UiFrame while
//! the EditMap state is up, ingest in the engine client
//! beside the HudView/MenuView/overmap seam, and
//! compositing in the engine UI-frame draw (resolve
//! sprite_id -> sprite_fallback -> glyph through the
//! tileset tile_config, cursor/shape highlight over).
//! M9: the Modern editmap document carries these cells
//! as a MenuGrid (terrain base + furniture/trap/creature
//! overlays, glyph fallback); Classic glyph grid
//! unchanged.

/// CDDA `shapetype` (editmap.h) plus the single point
/// (`select_shape`'s Point entry clears to one tile).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditShape {
    #[default]
    Point,
    Rect,
    RectFilled,
    Line,
    CircleFilled,
}

impl EditShape {
    pub fn label(self) -> &'static str {
        match self {
            EditShape::Point => "Point",
            EditShape::Rect => "Rectangle",
            EditShape::RectFilled => "Filled Rectangle",
            EditShape::Line => "Line",
            EditShape::CircleFilled => "Filled Circle",
        }
    }
}

/// The target list for a shape between origin and
/// cursor (CDDA `recalc_target`), same z. Bounded:
/// circle radius is capped so a stray cursor cannot
/// paint the whole scene unboundedly (CDDA caps by the
/// bubble; the sim caps at 24).
pub fn target_cells(shape: EditShape, origin: [i32; 3], cursor: [i32; 3]) -> Vec<[i32; 3]> {
    let z = cursor[2];
    match shape {
        EditShape::Point => vec![cursor],
        EditShape::Rect | EditShape::RectFilled => {
            let (x0, x1) = (origin[0].min(cursor[0]), origin[0].max(cursor[0]));
            let (y0, y1) = (origin[1].min(cursor[1]), origin[1].max(cursor[1]));
            let mut out = Vec::new();
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if shape == EditShape::RectFilled || x == x0 || x == x1 || y == y0 || y == y1 {
                        out.push([x, y, z]);
                    }
                }
            }
            out
        }
        EditShape::Line => {
            // Bresenham (CDDA line_to shape).
            let (mut x, mut y) = (origin[0], origin[1]);
            let (dx, dy) = ((cursor[0] - x).abs(), -(cursor[1] - y).abs());
            let (sx, sy) = (if x < cursor[0] { 1 } else { -1 }, if y < cursor[1] { 1 } else { -1 });
            let mut err = dx + dy;
            let mut out = Vec::new();
            loop {
                out.push([x, y, z]);
                if x == cursor[0] && y == cursor[1] {
                    break;
                }
                let e2 = 2 * err;
                if e2 >= dy {
                    err += dy;
                    x += sx;
                }
                if e2 <= dx {
                    err += dx;
                    y += sy;
                }
                if out.len() > 512 {
                    break;
                }
            }
            out
        }
        EditShape::CircleFilled => {
            let r = ((cursor[0] - origin[0]).pow(2) + (cursor[1] - origin[1]).pow(2)) as f64;
            let r = r.sqrt().min(24.0);
            let ri = r.ceil() as i32;
            let mut out = Vec::new();
            for y in origin[1] - ri..=origin[1] + ri {
                for x in origin[0] - ri..=origin[0] + ri {
                    let d = (((x - origin[0]).pow(2) + (y - origin[1]).pow(2)) as f64).sqrt();
                    if d <= r + 0.5 {
                        out.push([x, y, z]);
                    }
                }
            }
            out
        }
    }
}

/// One published editmap cell: sprite ids for the
/// engine seam (above) + glyph fallback for Classic.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditmapCellView {
    pub pos: [i32; 3],
    pub terrain_id: String,
    /// "" when no furniture.
    pub furniture_id: String,
    /// "" when no trap.
    pub trap_id: String,
    pub field_ids: Vec<String>,
    pub item_ids: Vec<String>,
    /// Creature sprite id at the tile ("" = none).
    pub creature_id: String,
    /// Topmost sprite: creature > furniture > terrain
    /// (CDDA draw order, bounded).
    pub sprite_id: String,
    /// `looks_like` fallback of the topmost def.
    pub sprite_fallback: Option<String>,
    pub glyph: char,
    pub color: [u8; 4],
    pub in_target: bool,
    pub is_cursor: bool,
    pub is_player: bool,
    pub remembered: bool,
    pub radiation: i32,
}

/// The published editmap surface (world-built plain
/// data; only built while EditMap is up, plus the
/// gate-facing `World::editmap_view`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditmapView {
    pub cells: Vec<EditmapCellView>,
    pub cursor: [i32; 3],
    pub origin: [i32; 3],
    pub shape: EditShape,
    pub show_all: bool,
    pub target_cells: Vec<[i32; 3]>,
}

/// Glyph fallback for a terrain/furniture id pair —
/// the minimap's terrain-class shape, never an invented
/// sprite: ids stay authoritative, glyphs only draw the
/// Classic grid when no tileset compositing exists.
pub fn glyph_for(terrain_id: &str, furniture_id: &str) -> char {
    let id = if furniture_id.is_empty() { terrain_id } else { furniture_id };
    if id.contains("wall") {
        '#'
    } else if id.contains("door") {
        '+'
    } else if id.contains("window") {
        '='
    } else if id.contains("floor") {
        '.'
    } else if id.contains("grass") {
        '"'
    } else if id.contains("dirt") {
        ','
    } else if id.contains("water") || id.contains("swamp") {
        '~'
    } else if id.contains("tree") || id.contains("forest") {
        'T'
    } else if id.contains("road") || id.contains("pavement") || id.contains("asphalt") {
        '-'
    } else if id.contains("table") {
        'n'
    } else if id.contains("chair") {
        'h'
    } else if id.contains("bookcase") {
        'B'
    } else if id.contains("locker") || id.contains("crate") {
        'C'
    } else if id.contains("rock") || id.contains("stone") {
        '*'
    } else if furniture_id.is_empty() {
        '.'
    } else {
        'f'
    }
}
