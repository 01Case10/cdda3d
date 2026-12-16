//! Overmap (Classic-menus slice 4): the synthetic,
//! scene-derived overmap behind CDDA's `m` (DEFAULTMODE
//! "View map") and its OVERMAP input context.
//!
//! DECLARED MODEL (missing-menus M4 cap, honest no
//! worldgen): the sim has no overmap generation, so the
//! overmap is DERIVED from the scene/world extent the sim
//! actually knows. One overmap tile (omt) covers 24x24 map
//! tiles (CDDA: 2x2 submaps of 12, map_scale_constants.h).
//! Each omt cell overlapping world blocks at that z is
//! classified from its real tiles (terrain/furniture string
//! ids) into a real CDDA overmap-terrain (oter) id by the
//! dominance rules in [`classify`]; cells with no world
//! data, and cells the player has not explored (no tile
//! memory / visibility in the cell, modulo the
//! TOGGLE_EXPLORED override), publish as `unexplored` —
//! CDDA's own unseen cell. Nothing is invented beyond the
//! classification: no cities, roads or forests exist where
//! the scene has none.
//!
//! SPRITE-ID PUBLISHING (Joey 2026-12-15: "The map should
//! use sprites from ultica like the game does when a
//! tileset is installed"): CDDA with a tileset draws
//! overmap cells from tileset sprites, glyphs only as
//! fallback (overmap_ui.cpp `draw()` -> sdltiles.cpp
//! `draw_om` when `use_tiles_overmap`). The tileset id of
//! a cell is its oter type id: `oter_t::get_tileset_id`
//! returns `"om#" + type->id` (overmap.cpp) and
//! `get_omt_id_rotation_and_subtile` strips the prefix
//! before `draw_from_id_string`. So [`OvermapCellView`]
//! publishes `oter_id` + `sprite_id` (= oter id) +
//! `sprite_fallback` (the declared fallback chain when
//! UltiCa has no entry for the id, e.g. `forest_thick` ->
//! `forest`) + note/danger/cursor/player/destination
//! overlays, in [`OvermapView`], built by
//! `World::overmap_view` and carried on `UiView::overmap`
//! while the Overmap state is up. The Classic glyph grid
//! is the no-tileset fallback + parity oracle.
//!
//! NAMED REMAINDER (engine sprite layer, not landed):
//! the wire has no overmap message yet, so the published
//! view is sim-side only. The exact seam for the engine
//! slice: add an additive proto table `OvermapView`
//! (schema/cdda_ipc.fbs, mirroring this module's
//! `OvermapView`/`OvermapCellView`: cells with pos,
//! sprite_id, sprite_fallback, glyph, explored, note
//! glyph/text, danger radius; cursor/player/destination)
//! as a new `Message` union member sent immediately
//! before the `UiFrame` whose state is Overmap (the
//! HudView/MenuView pairing shape, world.rs
//! `ui_pre_frame_messages`), ingest it in
//! crates/engine/src/client.rs beside the pending
//! HudView/MenuView slots, and composite it in the
//! engine's UI-frame draw (the site that blits the UiFrame
//! cell grid) when a tileset is installed: per cell,
//! resolve `sprite_id` (then `sprite_fallback`, then the
//! glyph) through the tileset crate's tile_config fg
//! lookup exactly as terrain sprites resolve, draw
//! `cursor`/`highlight` overlays for cursor/destination
//! (sdltiles.cpp draw_om), and the note glyph as text.
//! Until then the glyph grid is what renders in both
//! styles (interim rule) — glyphs-only is NOT the final
//! state, this declaration is the remainder.

use std::collections::HashMap;

/// Map tiles per overmap tile edge (CDDA omt = 2x2
/// submaps of 12x12).
pub const OMT_TILES: i32 = 24;
/// CDDA OVERMAP_DEPTH / OVERMAP_HEIGHT
/// (map_scale_constants.h): cursor z bounds.
pub const OVERMAP_DEPTH: i32 = 10;
pub const OVERMAP_HEIGHT: i32 = 10;
/// CDDA FAST_SCROLL_OFFSET option default (options.cpp).
pub const FAST_SCROLL_OFFSET: i32 = 5;

/// One real map note (CDDA overmap note): text plus the
/// danger radius when marked dangerous
/// (`mark_note_dangerous`, radius 0..=20). Real bounded
/// sim state, keyed by omt cell in [`OvermapState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OvermapNote {
    pub text: String,
    pub danger_radius: Option<i32>,
}

/// World-side overmap state: notes/danger, the chosen
/// destination marker (CHOOSE_DESTINATION — marker state
/// only; travel execution is refused, declared in
/// rules.rs, because there is no worldgen travel), and
/// per-cell explored overrides (TOGGLE_EXPLORED flips a
/// cell against its memory-derived explored state).
#[derive(Debug, Clone, Default)]
pub struct OvermapState {
    pub notes: HashMap<[i32; 3], OvermapNote>,
    pub destination: Option<[i32; 3]>,
    pub explored_override: HashMap<[i32; 3], bool>,
}

/// CDDA `uistate` overmap toggles (overmap_ui.cpp
/// display()): view state, session-only like CDDA's.
/// Defaults follow CDDA's uistate defaults where known:
/// overlays/map-notes/city-labels on, blinking on,
/// hordes/weather/trails/reveals/land-use off, fast
/// travel off, fast scroll off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OvermapToggles {
    pub overlays: bool,
    pub blinking: bool,
    pub map_notes: bool,
    pub city_labels: bool,
    pub land_use_codes: bool,
    pub map_reveals: bool,
    pub hordes: bool,
    pub weather: bool,
    pub forest_trails: bool,
    pub fast_travel: bool,
    pub fast_scroll: bool,
}

impl Default for OvermapToggles {
    fn default() -> Self {
        OvermapToggles {
            overlays: true,
            blinking: true,
            map_notes: true,
            city_labels: true,
            land_use_codes: false,
            map_reveals: false,
            hordes: false,
            weather: false,
            forest_trails: false,
            fast_travel: false,
            fast_scroll: false,
        }
    }
}

/// One published overmap cell: everything the engine
/// sprite layer (named remainder, module docs) and the
/// Classic glyph grid need. `sprite_id` is the CDDA
/// tileset id (oter type id); `sprite_fallback` is the
/// next id in the declared chain when UltiCa lacks an
/// entry for `sprite_id` (None = resolve `sprite_id`
/// itself, or glyph-only for `unexplored`, which UltiCa
/// has no entry for — CDDA draws it from the glyph/
/// placeholder path too).
#[derive(Debug, Clone, PartialEq)]
pub struct OvermapCellView {
    /// Omt coordinates.
    pub pos: [i32; 3],
    pub oter_id: String,
    pub sprite_id: String,
    pub sprite_fallback: Option<String>,
    pub name: String,
    pub glyph: char,
    pub color: [u8; 4],
    /// Land-use-code glyph (TOGGLE_LAND_USE_CODES;
    /// overmap_land_use_codes.json), when the oter has one.
    pub land_use_glyph: Option<char>,
    pub explored: bool,
    pub note: Option<String>,
    pub note_glyph: Option<char>,
    pub danger_radius: Option<i32>,
    pub is_player: bool,
    pub is_cursor: bool,
    pub is_destination: bool,
    /// Slice 7: name of a displayed zone whose center
    /// omt is this cell (zones manager display toggle /
    /// SHOW_ZONE_ON_MAP marker). No sprite id is
    /// invented for it — glyph + legend only.
    pub zone_marker: Option<String>,
}

/// The published overmap: cells covering the world extent
/// at the cursor's z (plus an unexplored margin ring so
/// the cursor can travel), cursor/player/destination,
/// and the place label (scene `place` name; CDDA city
/// labels come from city generation the sim does not
/// have, so this is the only honest label).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OvermapView {
    pub cells: Vec<OvermapCellView>,
    pub cursor: [i32; 3],
    pub player: [i32; 3],
    pub destination: Option<[i32; 3]>,
    pub place_name: String,
    /// (pos, note) at the cursor's z, sorted by pos —
    /// LIST_NOTES' rows.
    pub notes: Vec<([i32; 3], OvermapNote)>,
}

impl OvermapView {
    pub fn cell(&self, pos: [i32; 3]) -> Option<&OvermapCellView> {
        self.cells.iter().find(|c| c.pos == pos)
    }
    pub fn cursor_cell(&self) -> Option<&OvermapCellView> {
        self.cell(self.cursor)
    }
}

/// Static oter presentation data for the ids the
/// derivation can produce: (id, name, glyph, colour name,
/// land-use glyph, sprite fallback). Glyph/colour/name
/// from CDDA 0.I-1 data/json/overmap/overmap_terrain/
/// (abstracts resolved: generic_city_building sym `^`,
/// generic_city_house name "house" colour light_green,
/// road_abstract colour dark_gray); land-use glyphs from
/// overmap_land_use_codes.json (residential_low `h`,
/// forest `F`, open_land `.`, water `~`, transportation
/// `*`, wetland_forest `F`).
pub struct OterInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub glyph: char,
    pub color: &'static str,
    pub land_use_glyph: Option<char>,
    pub sprite_fallback: Option<&'static str>,
}

pub const OTERS: &[OterInfo] = &[
    OterInfo { id: "unexplored", name: "Unexplored", glyph: '#', color: "dark_gray", land_use_glyph: None, sprite_fallback: None },
    OterInfo { id: "house_01", name: "house", glyph: '^', color: "light_green", land_use_glyph: Some('h'), sprite_fallback: None },
    OterInfo { id: "field", name: "field", glyph: '.', color: "brown", land_use_glyph: Some('.'), sprite_fallback: None },
    OterInfo { id: "forest", name: "forest", glyph: 'F', color: "green", land_use_glyph: Some('F'), sprite_fallback: None },
    // UltiCa has no forest_thick entry; CDDA's own
    // looks_like-style fallback is forest.
    OterInfo { id: "forest_thick", name: "forest", glyph: 'F', color: "green", land_use_glyph: Some('F'), sprite_fallback: Some("forest") },
    OterInfo { id: "forest_water", name: "swamp", glyph: 'F', color: "cyan", land_use_glyph: Some('F'), sprite_fallback: None },
    OterInfo { id: "river", name: "river", glyph: '~', color: "blue", land_use_glyph: Some('~'), sprite_fallback: None },
    OterInfo { id: "road", name: "road", glyph: '+', color: "dark_gray", land_use_glyph: Some('*'), sprite_fallback: None },
    OterInfo { id: "cave", name: "cave", glyph: 'C', color: "brown", land_use_glyph: None, sprite_fallback: None },
    OterInfo { id: "empty_rock", name: "solid rock", glyph: '%', color: "dark_gray", land_use_glyph: None, sprite_fallback: None },
    OterInfo { id: "solid_earth", name: "solid earth", glyph: '#', color: "brown", land_use_glyph: None, sprite_fallback: None },
    OterInfo { id: "open_air", name: "open air", glyph: '.', color: "blue", land_use_glyph: None, sprite_fallback: None },
];

pub fn oter_info(id: &str) -> &'static OterInfo {
    OTERS.iter().find(|o| o.id == id).unwrap_or(&OTERS[0])
}

/// UltiCa overmap sprite ids verified present in
/// fork-src/tilesets/gfx/UltimateCataclysm
/// pngs_normal_32x32/overmap/**/*.json (2026-12-15):
/// the resolution set for the ids this derivation can
/// publish. `unexplored` is deliberately absent —
/// glyph-only, declared in the module docs. The engine
/// slice resolves against the real tile_config; this set
/// is the sim-side gate's ground truth for the fallback
/// chain, not a substitute tileset index.
pub const ULTICA_OMT_SPRITES: &[&str] = &[
    "cave", "empty_rock", "field", "forest", "forest_water",
    "house_01", "open_air", "river", "road", "solid_earth",
];

pub fn sprite_resolves(sprite_id: &str) -> bool {
    ULTICA_OMT_SPRITES.contains(&sprite_id)
}

/// Tile-category counts for one omt cell, gathered by the
/// world from real tiles; [`classify`] turns them into an
/// oter id. Categories are terrain/furniture string-id
/// families (world.rs `overmap_cell_counts`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CellCounts {
    pub total: u32,
    pub building: u32,
    pub water: u32,
    pub trees: u32,
    pub road: u32,
    pub rock: u32,
    pub floor: u32,
}

/// Dominance rules (declared model): a cell is a house
/// when building tiles (walls/floors/doors/windows/roofs)
/// cover >= 1/8 of its known tiles — one roofed room in a
/// 24x24 cell qualifies, as CDDA's city lots do; water
/// >= 1/2 is a river, trees+water is swamp
/// (forest_water), trees >= 2/5 thick forest, >= 1/8
/// forest; road/pavement >= 1/8 is road; rock >= 1/2 is
/// solid rock; underground floor is cave, other
/// underground is solid earth; above-ground empty is
/// open air; the rest is field. No known tiles =
/// unexplored.
pub fn classify(counts: &CellCounts, z: i32) -> &'static str {
    if counts.total == 0 {
        return if z > 0 { "open_air" } else if z < 0 { "solid_earth" } else { "unexplored" };
    }
    let frac = |n: u32| n as f64 / counts.total as f64;
    if z < 0 {
        if frac(counts.rock) >= 0.5 {
            return "empty_rock";
        }
        if counts.floor > 0 || counts.building > 0 {
            return "cave";
        }
        return "solid_earth";
    }
    if frac(counts.building) >= 0.125 {
        return "house_01";
    }
    if frac(counts.water) >= 0.5 {
        return "river";
    }
    if counts.trees > 0 && frac(counts.water) >= 0.125 {
        return "forest_water";
    }
    if frac(counts.trees) >= 0.4 {
        return "forest_thick";
    }
    if frac(counts.trees) >= 0.125 {
        return "forest";
    }
    if frac(counts.road) >= 0.125 {
        return "road";
    }
    if frac(counts.rock) >= 0.5 {
        return "empty_rock";
    }
    "field"
}

/// CDDA note display info (overmap_ui.cpp
/// `get_note_display_info`): default glyph `N`; a
/// `GLYPH:` prefix sets the glyph, a `COLOR;` prefix the
/// colour (colour names are display-only here — the grid
/// uses the note colour family). Returns (glyph, text
/// offset). Simplified to the same two-prefix scan.
pub fn note_display(note: &str) -> (char, usize) {
    let bytes = note.as_bytes();
    let mut glyph = 'N';
    let mut offset = 0usize;
    let mut pos = 0usize;
    let mut set_symbol = false;
    let mut set_color = false;
    for _ in 0..2 {
        // First non-delimiter within the next 3 chars.
        let mut start = None;
        for i in pos..(pos + 3).min(bytes.len()) {
            if !matches!(bytes[i], b' ' | b':' | b';') {
                start = Some(i);
                break;
            }
        }
        let Some(start) = start else { break };
        let mut end = None;
        for i in start..(start + 3).min(bytes.len()) {
            if matches!(bytes[i], b' ' | b':' | b';') {
                end = Some(i);
                break;
            }
        }
        let Some(end) = end else { break };
        if !set_symbol && bytes[end] == b':' && end > start {
            glyph = bytes[end - 1] as char;
            offset = end + 1;
            set_symbol = true;
        } else if !set_color && bytes[end] == b';' {
            offset = end + 1;
            set_color = true;
        } else {
            break;
        }
        pos = end + 1;
    }
    (glyph, offset)
}

/// Omt cell containing a map-tile position.
pub fn omt_of(pos: [i32; 3]) -> [i32; 3] {
    [
        pos[0].div_euclid(OMT_TILES),
        pos[1].div_euclid(OMT_TILES),
        pos[2],
    ]
}
