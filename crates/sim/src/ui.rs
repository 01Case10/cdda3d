//! UI state machine + real-font rendering (slice S4, plan §3.3
//! — Joey's decision: real rendered text, not the synthetic
//! bar-glyph stand-ins).
//!
//! The sim renders its UI the way the fork does: a
//! catacurses-style character-cell grid (per-cell char + fg/bg +
//! bold/underline), rasterised with a real font into an RGBA
//! frame, written into the shared-memory store in the
//! `crates/ui-share` format (double-buffered, header + slot
//! checksums — `UiShmStore` is the writer, exactly the contract
//! the engine reads). Pixels never travel on the socket; every
//! publish is announced by one `UiFrame` message carrying the
//! buffer index, seq, dirty rect, mode, and terrain rect.
//!
//! Font (S4 decision, recorded in docs/test-sim-engine.md §3.3):
//! **Liberation Mono Regular**, SIL Open Font License 1.1 (the
//! §3.3 documented fallback — CDDA's ensured fallback is
//! Unifont, whose licence/embedding is awkward), bundled at
//! `crates/sim/assets/LiberationMono-Regular.ttf` (licence text
//! alongside it). SHA-256 of the bundled file:
//! 395fa5ab8d40c8eba390ced528744ea75a7f69aabf3e68b6f925ca0e39a27370.
//! UI goldens are font-version-sensitive (§3.3): the FNV-1a of
//! the exact bytes is pinned in `FONT_FNV1A` and asserted by a
//! unit test, so a silent font swap fails loudly.
//!
//! Rasteriser: `ab_glyph` (§3.3 names fontdue / ab_glyph;
//! ab_glyph 0.2 is already in the workspace lock and the local
//! registry cache — fontdue is not fetchable here). Glyphs are
//! rasterised once into a cache; bold is a 1px double-strike
//! (the bundle ships the regular face only). Wide chars are
//! deferred (§3.3): every char occupies one cell.
//!
//! States (§3.3): Gameplay (mode MapInput, sidebar frame,
//! terrain rect = `synthetic_terrain_rect`), Inventory,
//! Crafting, LookAround, MainMenu (all mode UiInput).
//! Inventory/Crafting/MainMenu are full-frame; LookAround is
//! NOT — mirroring CDDA 0.I-1's `game::look_around`, it paints
//! only a sidebar panel over the still-visible terrain and
//! carries the same terrain rect as Gameplay (see
//! `render_look` / `publish`). Transitions: `i` → Inventory, `&` → Crafting,
//! `;` → LookAround, Esc/`q` → back to Gameplay. MainMenu is an
//! entry state only (scene `ui_start` key / sim-server
//! `--ui-start`): it is NOT on Esc-from-Gameplay (T2 pins Esc
//! semantics), and its entries are display-only.
//!
//! Lane M1 states (missing-menus plan, 2026-11-30):
//! MessageLog (`P`), Examine (`e` + direction), Pickup (`g`),
//! Drop (`d`), DropAdjacent (`D`) — geometry verdicts per
//! state are recorded at `publish`'s terrain-rect rule.
//! MessageLog is the first consumer of the reusable
//! scrollable-text path (`scroll_up` + `render_messages`);
//! Pickup/Drop are selector menus whose Enter confirmation
//! is executed by the WORLD (rules.rs `confirm_selector`) —
//! this state machine only tracks cursor + marks.

use std::collections::HashMap;
use std::path::PathBuf;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use proto::{UiFrameT, UiMode};
use ui_share::frame::frame_notification;
use ui_share::store::{DirtyRect, StoreError, UiShmStore};
use ui_share::synthetic::synthetic_terrain_rect;
use ui_share::TerrainRect;

pub use ui_share::input::{
    KEY_BACKSPACE, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN,
    KEY_PAGE_UP, KEY_RIGHT, KEY_TAB, KEY_UP,
};

/// The bundled font file's bytes (see module docs for the
/// licence + SHA-256).
pub const FONT_BYTES: &[u8] = include_bytes!("../assets/LiberationMono-Regular.ttf");

/// FNV-1a 64 of `FONT_BYTES` — the golden pin (§3.3: goldens
/// pin the bundled font file's hash).
pub const FONT_FNV1A: u64 = 0x0b0d_852d_c58d_8cc0;

/// Font size in pixels the cell grid is derived from.
pub const FONT_PX: f32 = 16.0;

/// In-process default UI size (the server replaces it with the
/// HelloAck screen size; a Resize replaces it again).
pub const DEFAULT_UI_SIZE: (u32, u32) = (1280, 720);

// Palette: the synthetic frames' colours (ui_share::synthetic),
// so the real-font frames read as the same screens.
pub const COL_BG: [u8; 4] = [24, 24, 32, 255];
pub const COL_FG: [u8; 4] = [210, 210, 200, 255];
pub const COL_ACCENT: [u8; 4] = [90, 180, 255, 255];
pub const COL_DIM: [u8; 4] = [110, 110, 120, 255];
pub const COL_HILITE_BG: [u8; 4] = [50, 70, 110, 255];
pub const COL_CLEAR: [u8; 4] = [0, 0, 0, 0];
pub const COL_GREEN: [u8; 4] = [120, 220, 120, 255];
pub const COL_RED: [u8; 4] = [230, 110, 110, 255];
pub const COL_YELLOW: [u8; 4] = [230, 200, 90, 255];

/// Crafting geometry (Parity P4), mirroring CDDA 0.I-1's
/// `crafting_gui.cpp` at the sim's grid: tab boxes on rows
/// 0..2 over a main window whose top border is row 2, the
/// subtab row at row 3, the head-info row (filter echo /
/// can-craft indicator) at row 4, list + detail from row 5.
/// The detail text starts at column 32 — CDDA's
/// `xpos = 1 + 1 + max_recipe_name_width(27) + 3`.
pub const CRAFT_DETAIL_COL: usize = 32;
/// First list/detail row of the crafting screen.
pub const CRAFT_LIST_TOP: usize = 5;
/// CDDA's list name field width (`max_recipe_name_width`).
pub const CRAFT_NAME_W: usize = 27;

/// One recipe in display-ready form (Parity P4): everything
/// `render_crafting` prints, resolved from the registry once
/// (item names/descriptions looked up at index build, never
/// per frame). Built by [`CraftingIndex::build`].
#[derive(Debug, Clone)]
pub struct CraftRecipe {
    /// Recipe id (result + suffix/variant, importer-assigned).
    pub id: String,
    /// Result item id.
    pub result: String,
    /// Result item display name.
    pub result_name: String,
    /// Result item prose description ("" when the def has
    /// none).
    pub description: String,
    pub skill_used: Option<String>,
    pub difficulty: Option<i32>,
    pub time_seconds: Option<i64>,
    /// Component groups: alternatives of (item id, name,
    /// count).
    pub components: Vec<Vec<(String, String, i64)>>,
    /// Tool groups: alternatives of (item id, name, count);
    /// count -1 = the tool itself, count > 0 = charges.
    pub tools: Vec<Vec<(String, String, i64)>>,
    /// (quality id, display name, required level).
    pub qualities: Vec<(String, String, i32)>,
    pub flags: Vec<String>,
    /// Nested recipes (CSC_*_NESTED): CDDA prints no craft
    /// time for them.
    pub nested: bool,
    // Result item-info fields (the "Recipe Result" block).
    pub materials: Vec<String>,
    pub price_cents: Option<i64>,
    pub volume_ml: Option<u64>,
    pub weight_g: Option<u64>,
    pub length_mm: Option<u64>,
    /// Result item category display name (item-category
    /// table), if the item carries a category.
    pub item_category: Option<String>,
}

/// One crafting category tab: id, tab label, and its
/// subcategory tabs (ids + labels) in the game's order.
#[derive(Debug, Clone)]
pub struct CraftTab {
    pub id: String,
    pub label: String,
    pub subs: Vec<(String, String)>,
}

/// The crafting screen's static data (Parity P4): the full
/// P1 recipe corpus organised the way CDDA's crafting GUI
/// organises it — category tabs from the recipe-category
/// table (the game's order), subcategory tabs from each
/// category's declared list, and per-(tab, subtab) recipe
/// lists. Built ONCE from the registry (the world installs
/// it into the Ui lazily at first publish) so opening or
/// rendering the screen never rescans the corpus: per frame
/// the renderer touches only the current list's visible
/// window plus the selected recipe's detail.
///
/// List order is CDDA's static tiers (crafting_gui.cpp's
/// stable sort minus its live-availability tier, which the
/// Ui applies as a cached re-sort — see
/// `Ui::craft_ensure_list`): difficulty descending, result
/// name ascending, craft time descending, recipe id.
#[derive(Debug)]
pub struct CraftingIndex {
    pub tabs: Vec<CraftTab>,
    /// `lists[tab][sub]` = recipe indices into `recipes`,
    /// statically sorted. The CC_* tab's FAVORITE subtab list
    /// is empty here — favourites are session state and the
    /// Ui composes that list dynamically.
    pub lists: Vec<Vec<Vec<usize>>>,
    /// Every recipe index, statically sorted (the filtered
    /// list's base order).
    pub all: Vec<usize>,
    pub recipes: Vec<CraftRecipe>,
}

/// Category tab label: `CC_WEAPON` -> "WEAPON", the wildcard
/// category `CC_*` -> "*".
fn craft_cat_label(id: &str) -> String {
    id.strip_prefix("CC_").unwrap_or(id).to_string()
}

/// Subcategory tab label: `CSC_ALL` -> "ALL",
/// `CSC_WEAPON_BASHING` -> "BASHING", `CSC_*_FAVORITE` ->
/// "FAVORITE" (strip `CSC_`, then the category's own label
/// prefix).
fn craft_sub_label(cat_id: &str, sub_id: &str) -> String {
    if sub_id == "CSC_ALL" {
        return "ALL".to_string();
    }
    let body = sub_id.strip_prefix("CSC_").unwrap_or(sub_id);
    let prefix = format!("{}_", craft_cat_label(cat_id));
    body.strip_prefix(&prefix).unwrap_or(body).to_string()
}

impl CraftingIndex {
    /// Build the index from the registry's recipe store.
    /// Costs one pass over the corpus plus per-list sorts;
    /// called once per world (lazily, at first publish).
    pub fn build(reg: &crate::defs::DefRegistry) -> CraftingIndex {
        use crate::defs::Kind;
        let item_name = |id: &str| -> String {
            match reg.def_by_string(Kind::Item, id) {
                Some(d) if !d.name.is_empty() => d.name.clone(),
                _ => id.to_string(),
            }
        };
        let mut recipes: Vec<CraftRecipe> = Vec::with_capacity(reg.recipe_count());
        // Corpus position per recipe (for list assembly).
        let mut by_cat_sub: HashMap<(String, String), Vec<usize>> = HashMap::new();
        for r in reg.recipes() {
            let idx = recipes.len();
            let result_def = reg.def_by_string(Kind::Item, &r.result);
            let (materials, price_cents, volume_ml, weight_g, length_mm, item_category) =
                match result_def.and_then(|d| d.item.as_ref()) {
                    Some(info) => (
                        info.materials.clone(),
                        info.price_cents,
                        info.volume_ml,
                        info.weight_g,
                        info.length_mm,
                        info.category
                            .as_deref()
                            .and_then(|c| reg.item_category_name(c))
                            .map(str::to_string),
                    ),
                    None => (Vec::new(), None, None, None, None, None),
                };
            let map_groups = |groups: &Vec<Vec<(String, i64)>>| -> Vec<Vec<(String, String, i64)>> {
                groups
                    .iter()
                    .map(|g| {
                        g.iter()
                            .map(|(id, n)| (id.clone(), item_name(id), *n))
                            .collect()
                    })
                    .collect()
            };
            recipes.push(CraftRecipe {
                id: r.id.clone(),
                result: r.result.clone(),
                result_name: item_name(&r.result),
                description: result_def
                    .and_then(|d| d.description.clone())
                    .unwrap_or_default(),
                skill_used: r.skill_used.clone(),
                difficulty: r.difficulty,
                time_seconds: r.time_seconds,
                components: map_groups(&r.components),
                tools: map_groups(&r.tools),
                qualities: r
                    .qualities
                    .iter()
                    .map(|(q, lvl)| {
                        (
                            q.clone(),
                            reg.quality_name(q).unwrap_or(q.as_str()).to_string(),
                            *lvl,
                        )
                    })
                    .collect(),
                flags: r.flags.clone(),
                nested: r.subcategory.as_deref() == Some("CSC_*_NESTED"),
                materials,
                price_cents,
                volume_ml,
                weight_g,
                length_mm,
                item_category,
            });
            if let (Some(cat), Some(sub)) = (&r.category, &r.subcategory) {
                by_cat_sub
                    .entry((cat.clone(), sub.clone()))
                    .or_default()
                    .push(idx);
            }
        }
        // Static list order (see the type docs).
        let sort_key = |i: &usize| {
            let r = &recipes[*i];
            (
                std::cmp::Reverse(r.difficulty.unwrap_or(0)),
                r.result_name.to_lowercase(),
                std::cmp::Reverse(r.time_seconds.unwrap_or(0)),
                r.id.clone(),
            )
        };
        let mut all: Vec<usize> = (0..recipes.len()).collect();
        all.sort_by_key(&sort_key);
        // Tab organisation: the recipe-category table when
        // the defs carry it (P4 importer section); otherwise
        // derive tabs/subtabs from the corpus in first-seen
        // order (CSC_ALL first) so an older defs.json still
        // produces a working screen.
        let mut tabs: Vec<CraftTab> = Vec::new();
        if !reg.recipe_categories().is_empty() {
            for c in reg.recipe_categories() {
                tabs.push(CraftTab {
                    id: c.id.clone(),
                    label: craft_cat_label(&c.id),
                    subs: c
                        .subcategories
                        .iter()
                        .map(|s| (s.clone(), craft_sub_label(&c.id, s)))
                        .collect(),
                });
            }
        } else {
            let mut seen: Vec<String> = Vec::new();
            for r in reg.recipes() {
                if let Some(cat) = &r.category {
                    if !seen.contains(cat) {
                        seen.push(cat.clone());
                    }
                }
            }
            for cat in seen {
                let mut subs: Vec<(String, String)> = vec![(
                    "CSC_ALL".to_string(),
                    "ALL".to_string(),
                )];
                for r in reg.recipes() {
                    if r.category.as_deref() == Some(cat.as_str()) {
                        if let Some(sub) = &r.subcategory {
                            if !subs.iter().any(|(s, _)| s == sub) {
                                subs.push((sub.clone(), craft_sub_label(&cat, sub)));
                            }
                        }
                    }
                }
                tabs.push(CraftTab { label: craft_cat_label(&cat), id: cat, subs });
            }
        }
        let mut lists: Vec<Vec<Vec<usize>>> = Vec::with_capacity(tabs.len());
        for tab in &tabs {
            let mut sub_lists: Vec<Vec<usize>> = Vec::with_capacity(tab.subs.len());
            for (sub_id, _) in &tab.subs {
                let mut members: Vec<usize> = if sub_id == "CSC_ALL" {
                    // Every recipe of the category, any
                    // subcategory.
                    reg.recipes()
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| r.category.as_deref() == Some(tab.id.as_str()))
                        .map(|(i, _)| i)
                        .collect()
                } else {
                    by_cat_sub
                        .get(&(tab.id.clone(), sub_id.clone()))
                        .cloned()
                        .unwrap_or_default()
                };
                members.sort_by_key(&sort_key);
                sub_lists.push(members);
            }
            lists.push(sub_lists);
        }
        CraftingIndex { tabs, lists, all, recipes }
    }
}

/// Visible list/detail rows of the crafting screen: rows
/// `CRAFT_LIST_TOP` up to the footer (which sits at
/// rows-3 / rows-2 inside the window).
fn craft_content_rows(layout: &Layout) -> usize {
    layout
        .rows
        .saturating_sub(3)
        .saturating_sub(CRAFT_LIST_TOP)
        .max(1)
}

/// Trim a recipe name to the list field width (CDDA clips
/// the name column at `max_recipe_name_width`).
fn craft_trim_name(name: &str) -> String {
    if name.chars().count() <= CRAFT_NAME_W {
        return name.to_string();
    }
    let mut s: String = name.chars().take(CRAFT_NAME_W - 1).collect();
    s.push('…');
    s
}

/// Component / tool satisfaction of one recipe against the
/// view's crafting inventory (Parity P4). Components: a
/// group is satisfied when ANY alternative is on hand in
/// the required count. Tools: satisfied by PRESENCE (any
/// alternative on hand) — the sim has no charge model, so
/// charge counts are displayed but not enforced (named
/// simplification). Qualities: the best available level
/// must meet the requirement.
fn craft_availability(r: &CraftRecipe, view: &UiView) -> (bool, bool) {
    let have = |id: &str| view.craft_have.get(id).copied().unwrap_or(0) as i64;
    let comps_ok = r
        .components
        .iter()
        .all(|g| g.iter().any(|(id, _, n)| have(id) >= (*n).max(1)));
    let tools_ok = r
        .tools
        .iter()
        .all(|g| g.iter().any(|(id, _, _)| have(id) >= 1))
        && r
            .qualities
            .iter()
            .all(|(q, _, lvl)| view.craft_qualities.get(q).copied().unwrap_or(0) >= *lvl);
    (comps_ok, tools_ok)
}

/// Whether the recipe can be crafted from what's on hand
/// (both halves of `craft_availability`).
fn craft_can_craft(r: &CraftRecipe, view: &UiView) -> bool {
    let (c, t) = craft_availability(r, view);
    c && t
}

/// The head-row availability verdict for the selected
/// recipe: CDDA's can-craft indicator, as text. Darkness
/// wins over missing parts (CDDA checks light first).
fn craft_verdict(r: &CraftRecipe, view: &UiView) -> (&'static str, [u8; 4]) {
    if view.craft_too_dark {
        return ("too dark to craft", COL_RED);
    }
    match craft_availability(r, view) {
        (true, true) => ("craftable", COL_GREEN),
        (false, false) => ("missing components and tools", COL_RED),
        (false, true) => ("missing components", COL_RED),
        (true, false) => ("missing tools", COL_RED),
    }
}

/// FNV-1a fingerprint of the view's crafting inventory
/// (have-counts + quality levels + darkness) — the
/// inventory half of the `craft_ensure_list` cache key.
fn craft_view_fp(view: &UiView) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, v: u64| {
        *h = (*h ^ v).wrapping_mul(0x0000_0100_0000_01b3);
    };
    let mut ids: Vec<&String> = view.craft_have.keys().collect();
    ids.sort();
    for id in ids {
        for b in id.bytes() {
            mix(&mut h, b as u64);
        }
        mix(&mut h, view.craft_have[id] as u64);
    }
    let mut qids: Vec<&String> = view.craft_qualities.keys().collect();
    qids.sort();
    for id in qids {
        for b in id.bytes() {
            mix(&mut h, b as u64);
        }
        mix(&mut h, view.craft_qualities[id] as u64);
    }
    mix(&mut h, view.craft_too_dark as u64);
    h
}

/// Word-wrap `text` into detail-pane lines of at most
/// `width` cells; continuation lines are indented two
/// spaces (the sections' `>` items keep their shape).
fn craft_wrap(
    out: &mut Vec<(String, [u8; 4], bool)>,
    text: &str,
    width: usize,
    fg: [u8; 4],
    bold: bool,
) {
    let width = width.max(4);
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let wlen = word.chars().count();
        if cur.is_empty() {
            // A single over-wide word is hard-clipped.
            if wlen > width {
                let clipped: String = word.chars().take(width).collect();
                out.push((clipped, fg, bold));
            } else {
                cur = word.to_string();
            }
        } else if cur.chars().count() + 1 + wlen <= width {
            cur.push(' ');
            cur.push_str(word);
        } else {
            out.push((std::mem::take(&mut cur), fg, bold));
            cur = format!("  {word}");
            if cur.chars().count() > width {
                let clipped: String = cur.chars().take(width).collect();
                out.push((clipped, fg, bold));
                cur = String::new();
            }
        }
    }
    if !cur.is_empty() || text.is_empty() {
        out.push((cur, fg, bold));
    }
}

/// CDDA-style duration text: "8 minutes", "1 hour",
/// "1 hour 30 minutes", "45 seconds".
fn fmt_craft_duration(secs: i64) -> String {
    let secs = secs.max(0);
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    let mut parts: Vec<String> = Vec::new();
    if h > 0 {
        parts.push(format!("{h} hour{}", if h == 1 { "" } else { "s" }));
    }
    if m > 0 {
        parts.push(format!("{m} minute{}", if m == 1 { "" } else { "s" }));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s} second{}", if s == 1 { "" } else { "s" }));
    }
    parts.join(" ")
}

/// Trim a 2-decimal rendering ("0.25", "8.00" -> "8").
fn fmt_trim2(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Item volume the way CDDA's item info prints it (litres).
fn fmt_craft_volume(ml: u64) -> String {
    format!("{} L", fmt_trim2(ml as f64 / 1000.0))
}

/// Item weight in pounds (the sim's grid is CDDA's US
/// locale: the 0.I-1 captures show "0.13 lbs").
fn fmt_craft_weight(g: u64) -> String {
    format!("{} lbs", fmt_trim2(g as f64 / 453.59237))
}

/// Item length in whole inches (captures: "Length: 2 in.").
fn fmt_craft_length(mm: u64) -> String {
    format!("{} in.", (mm as f64 / 25.4).round() as i64)
}

/// Main-menu entries (display-only in the sim).
pub const MENU_ENTRIES: &[&str] = &["New Game", "Load Game", "Options", "Help", "Quit"];

/// FNV-1a 64 (same constants as `ui_share::store::frame_checksum`).
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// ---------------------------------------------------------------------
// Cell grid
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: [u8; 4],
    pub bg: [u8; 4],
    pub bold: bool,
    pub underline: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self { ch: ' ', fg: COL_FG, bg: COL_CLEAR, bold: false, underline: false }
    }
}

/// A catacurses-style character-cell grid: the UI's source of
/// truth. Frames are rasterised from it; the dirty rect is the
/// pixel bbox of cells that changed since the last publish;
/// gates assert on its text directly (the honest-text rule).
#[derive(Debug, Clone, PartialEq)]
pub struct CellGrid {
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
}

impl CellGrid {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self { cols, rows, cells: vec![Cell::default(); cols * rows] }
    }

    pub fn clear(&mut self, bg: [u8; 4]) {
        for c in &mut self.cells {
            *c = Cell { bg, ..Cell::default() };
        }
    }

    pub fn set(&mut self, x: usize, y: usize, cell: Cell) {
        if x < self.cols && y < self.rows {
            self.cells[y * self.cols + x] = cell;
        }
    }

    pub fn put(&mut self, x: usize, y: usize, ch: char, fg: [u8; 4], bg: [u8; 4]) {
        self.set(x, y, Cell { ch, fg, bg, bold: false, underline: false });
    }

    /// Write a string starting at (x, y); returns the next free
    /// column. Chars past the row edge are clipped (wide chars
    /// deferred — one char, one cell, §3.3).
    pub fn text(&mut self, x: usize, y: usize, s: &str, fg: [u8; 4], bg: [u8; 4]) -> usize {
        let mut cx = x;
        for ch in s.chars() {
            if cx >= self.cols {
                break;
            }
            self.put(cx, y, ch, fg, bg);
            cx += 1;
        }
        cx
    }

    pub fn text_bold(&mut self, x: usize, y: usize, s: &str, fg: [u8; 4], bg: [u8; 4]) -> usize {
        let mut cx = x;
        for ch in s.chars() {
            if cx >= self.cols {
                break;
            }
            self.set(cx, y, Cell { ch, fg, bg, bold: true, underline: false });
            cx += 1;
        }
        cx
    }

    pub fn fill_bg(&mut self, x: usize, y: usize, w: usize, h: usize, bg: [u8; 4]) {
        for yy in y..(y + h).min(self.rows) {
            for xx in x..(x + w).min(self.cols) {
                let c = &mut self.cells[yy * self.cols + xx];
                c.bg = bg;
            }
        }
    }

    /// Box-drawing border around the rect (x, y, w, h) in cells.
    pub fn border(&mut self, x: usize, y: usize, w: usize, h: usize, fg: [u8; 4], bg: [u8; 4]) {
        if w < 2 || h < 2 || x + w > self.cols || y + h > self.rows {
            return;
        }
        for xx in x..x + w {
            self.put(xx, y, '─', fg, bg);
            self.put(xx, y + h - 1, '─', fg, bg);
        }
        for yy in y..y + h {
            self.put(x, yy, '│', fg, bg);
            self.put(x + w - 1, yy, '│', fg, bg);
        }
        self.put(x, y, '┌', fg, bg);
        self.put(x + w - 1, y, '┐', fg, bg);
        self.put(x, y + h - 1, '└', fg, bg);
        self.put(x + w - 1, y + h - 1, '┘', fg, bg);
    }

    /// Row strings (trailing spaces trimmed) — the gate view of
    /// the frame's text.
    pub fn row_strings(&self) -> Vec<String> {
        (0..self.rows)
            .map(|y| {
                let row: String = self.cells[y * self.cols..(y + 1) * self.cols]
                    .iter()
                    .map(|c| c.ch)
                    .collect();
                row.trim_end().to_string()
            })
            .collect()
    }
}

// ---------------------------------------------------------------------
// Font + glyph cache
// ---------------------------------------------------------------------

struct GlyphImg {
    /// Coverage bitmap, row-major, `w * h` bytes (0..=255).
    cov: Vec<u8>,
    w: i32,
    h: i32,
    /// px_bounds().min relative to the glyph origin (pen at the
    /// cell's left edge, baseline at cell_top + ascent).
    min_x: i32,
    min_y: i32,
}

pub struct FontSet {
    font: FontRef<'static>,
    scale: PxScale,
    /// Cell advance in px (the font is monospace: one advance
    /// for every glyph).
    pub cell_w: u32,
    /// Cell height in px (ascent - descent + line gap).
    pub cell_h: u32,
    ascent_px: f32,
    // Arc (not Rc) so `Ui` is Send: the torn-frame gate races a
    // writer thread against a reader thread, mirroring the real
    // game/engine split.
    cache: HashMap<(char, bool), std::sync::Arc<GlyphImg>>,
}

impl FontSet {
    pub fn bundled() -> Self {
        let font = FontRef::try_from_slice(FONT_BYTES).expect("bundled font parses");
        let scale = PxScale::from(FONT_PX);
        let scaled = font.as_scaled(scale);
        let cell_w = scaled.h_advance(scaled.glyph_id('M')).ceil().max(1.0) as u32;
        let line = scaled.ascent() - scaled.descent() + scaled.line_gap();
        let cell_h = line.ceil().max(1.0) as u32;
        Self {
            scale,
            ascent_px: scaled.ascent(),
            font,
            cell_w,
            cell_h,
            cache: HashMap::new(),
        }
    }

    fn glyph(&mut self, ch: char, bold: bool) -> std::sync::Arc<GlyphImg> {
        if let Some(g) = self.cache.get(&(ch, bold)) {
            return g.clone();
        }
        let mut img = self.rasterise(ch);
        // Bold = double-strike: widen the coverage by OR-ing the
        // bitmap with itself shifted 1px right (done once, here,
        // so the blitter stays single-pass).
        if bold && img.w > 0 {
            let orig = img.cov.clone();
            for y in 0..img.h {
                for x in 0..img.w {
                    let i = (y * img.w + x) as usize;
                    let left = if x > 0 { orig[(y * img.w + x - 1) as usize] } else { 0 };
                    img.cov[i] = img.cov[i].max(left);
                }
            }
        }
        let img = std::sync::Arc::new(img);
        self.cache.insert((ch, bold), img.clone());
        img
    }

    fn rasterise(&self, ch: char) -> GlyphImg {
        let glyph: ab_glyph::Glyph = self
            .font
            .glyph_id(ch)
            .with_scale_and_position(self.scale, ab_glyph::point(0.0, 0.0));
        let Some(outlined) = self.font.outline_glyph(glyph) else {
            return GlyphImg { cov: Vec::new(), w: 0, h: 0, min_x: 0, min_y: 0 };
        };
        let bounds = outlined.px_bounds();
        let w = (bounds.max.x - bounds.min.x).ceil() as i32;
        let h = (bounds.max.y - bounds.min.y).ceil() as i32;
        let mut cov = vec![0u8; (w.max(0) * h.max(0)) as usize];
        outlined.draw(|x, y, c| {
            let i = (y as i32 * w + x as i32) as usize;
            if i < cov.len() {
                cov[i] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        GlyphImg { cov, w, h, min_x: bounds.min.x as i32, min_y: bounds.min.y as i32 }
    }

    /// Rasterise a grid into a tightly-packed RGBA buffer of
    /// `width * height` px (the grid's cell size times its
    /// cols/rows, clamped to the pixel size).
    fn rasterise_grid(&mut self, grid: &CellGrid, width: u32, height: u32, out: &mut Vec<u8>) {
        out.clear();
        out.resize((width * height * 4) as usize, 0);
        let (cw, chh) = (self.cell_w as i32, self.cell_h as i32);
        // Pass 1: cell backgrounds.
        for gy in 0..grid.rows {
            for gx in 0..grid.cols {
                let cell = grid.cells[gy * grid.cols + gx];
                if cell.bg[3] == 0 {
                    continue;
                }
                let (x0, y0) = (gx as i32 * cw, gy as i32 * chh);
                for yy in y0..(y0 + chh).min(height as i32) {
                    for xx in x0..(x0 + cw).min(width as i32) {
                        let o = ((yy as u32 * width + xx as u32) * 4) as usize;
                        out[o..o + 4].copy_from_slice(&cell.bg);
                    }
                }
            }
        }
        // Pass 2: glyphs (coverage-blended over the bg) +
        // underlines.
        for gy in 0..grid.rows {
            for gx in 0..grid.cols {
                let cell = grid.cells[gy * grid.cols + gx];
                if cell.ch == ' ' && !cell.underline {
                    continue;
                }
                let (x0, y0) = (gx as i32 * cw, gy as i32 * chh);
                if cell.underline {
                    let uy = y0 + chh - 2;
                    if uy >= 0 && uy < height as i32 {
                        for xx in x0..(x0 + cw).min(width as i32) {
                            let o = ((uy as u32 * width + xx as u32) * 4) as usize;
                            out[o..o + 4].copy_from_slice(&cell.fg);
                        }
                    }
                }
                if cell.ch == ' ' {
                    continue;
                }
                let img = self.glyph(cell.ch, cell.bold);
                let base_x = x0 + img.min_x;
                let base_y = y0 + self.ascent_px.round() as i32 + img.min_y;
                for row in 0..img.h {
                    let yy = base_y + row;
                    if yy < 0 || yy >= height as i32 {
                        continue;
                    }
                    for col in 0..img.w {
                        let xx = base_x + col;
                        if xx < 0 || xx >= width as i32 {
                            continue;
                        }
                        let cov = img.cov[(row * img.w + col) as usize] as u32;
                        if cov == 0 {
                            continue;
                        }
                        let o = ((yy as u32 * width + xx as u32) * 4) as usize;
                        for ch in 0..3 {
                            let fg = cell.fg[ch] as u32;
                            let bg = out[o + ch] as u32;
                            out[o + ch] = ((fg * cov + bg * (255 - cov)) / 255) as u8;
                        }
                        out[o + 3] = 255;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// State machine
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiState {
    Gameplay,
    Inventory,
    Crafting,
    LookAround,
    MainMenu,
    /// Message log (`P`): full-frame scrollable text over the
    /// world's message list (Lane M1).
    MessageLog,
    /// Examine (`e` + direction): sidebar info panel over the
    /// still-visible terrain, LookAround geometry (Lane M1).
    Examine,
    /// Pickup selector (`g`): the item stack(s) on the
    /// player's tile (Lane M1).
    Pickup,
    /// Drop selector (`d`): the carried list, drops onto the
    /// player's own tile (Lane M1).
    Drop,
    /// Drop-to-adjacent selector (`D`): the carried list,
    /// then a direction prompt (Lane M1).
    DropAdjacent,
}

impl UiState {
    pub fn mode(&self) -> UiMode {
        match self {
            UiState::Gameplay => UiMode::MapInput,
            _ => UiMode::UiInput,
        }
    }

    /// Parse a state name (scene `ui_start` key / `--ui-start`).
    pub fn parse(name: &str) -> Option<UiState> {
        match name {
            "gameplay" => Some(UiState::Gameplay),
            "inventory" => Some(UiState::Inventory),
            "crafting" => Some(UiState::Crafting),
            "look" | "lookaround" | "look_around" => Some(UiState::LookAround),
            "main-menu" | "main_menu" | "menu" => Some(UiState::MainMenu),
            "messages" | "message-log" | "message_log" | "log" => Some(UiState::MessageLog),
            "examine" => Some(UiState::Examine),
            "pickup" => Some(UiState::Pickup),
            "drop" => Some(UiState::Drop),
            "drop_adjacent" | "drop-adjacent" | "dropadjacent" => Some(UiState::DropAdjacent),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            UiState::Gameplay => "gameplay",
            UiState::Inventory => "inventory",
            UiState::Crafting => "crafting",
            UiState::LookAround => "look",
            UiState::MainMenu => "main-menu",
            UiState::MessageLog => "messages",
            UiState::Examine => "examine",
            UiState::Pickup => "pickup",
            UiState::Drop => "drop",
            UiState::DropAdjacent => "drop_adjacent",
        }
    }

    /// True for the Lane M1 selector states (Pickup / Drop /
    /// DropAdjacent): cursor + mark list states whose Enter
    /// confirmation the world executes.
    pub fn is_selector(&self) -> bool {
        matches!(self, UiState::Pickup | UiState::Drop | UiState::DropAdjacent)
    }
}

/// Where the UI store lives. In-process gates use memory; the
/// server uses a file (the engine opens the same path —
/// docs/phase4-ui.md's `--ui-shm <path>` convention).
#[derive(Debug, Clone)]
pub enum StoreKind {
    Memory,
    File(PathBuf),
}

/// Everything the renderer needs from the world, as plain data
/// (the world assembles it; ui.rs never touches world state).
#[derive(Debug, Clone, Default)]
pub struct UiView {
    pub scene_name: String,
    pub player_pos: Option<[i32; 3]>,
    pub player_hp: Option<u8>,
    /// "Day 1  12:00" — formatted by the world from its clock.
    pub clock: String,
    pub weather: String,
    /// Carried items as (display name, count), in list order.
    pub carried: Vec<(String, u16)>,
    /// Message-log lines, oldest first.
    pub messages: Vec<String>,
    /// Look-around tile description lines (world-built; only
    /// read in the LookAround state).
    pub look_lines: Vec<String>,
    /// Item stacks on the player's own tile as (display name,
    /// count) — the Pickup selector's rows (Lane M1). The
    /// sim's ground model is the wire's lossy pile (top item
    /// + count), so this holds at most one stack; the menu
    /// lists it honestly rather than inventing a per-item
    /// ground list (missing-menus plan §4, Lane M1.3).
    pub ground_items: Vec<(String, u16)>,
    /// Examine tile description lines (world-built for the
    /// examined tile; only read in the Examine state).
    pub examine_lines: Vec<String>,
    // ---- Lane P2 sidebar data (parity map §2.1) -----------
    /// Authored place name for the header (S4): the scene's
    /// `place` key or its name.
    pub place_name: String,
    /// Per-body-part HP (S1), `[head, torso, l_arm, r_arm,
    /// l_leg, r_leg]` on the 0..=100 part scale; `None` when
    /// the world has no player.
    pub body_parts: Option<[i32; 6]>,
    /// The player's stat block (S2): (str, dex, int, per) —
    /// carried as the sim's `PlayerStats` fields in order.
    pub stats: crate::world::PlayerStats,
    /// Derived speed (S2; `World::player_speed`).
    pub speed: i32,
    /// Move-point balance (S2's Move line).
    pub move_balance: i32,
    /// Whether the player is aboard a vehicle (the Move
    /// line's `(W)` walk-mode suffix is only claimed on
    /// foot).
    pub in_vehicle: bool,
    /// Carried weight / capacity in grams (the sidebar's
    /// Weight line, rendered in lbs like the capture).
    pub carried_weight_g: u64,
    pub weight_capacity_g: u64,
    /// Lighting word for the player's tile (S4), from the
    /// computed lit level.
    pub lighting: &'static str,
    /// Minimap glyph window (S5): rows of (glyph, fg) cells,
    /// player-centred, built by the world from its tile
    /// memory. Empty = no minimap (no player).
    pub minimap: Vec<Vec<(char, [u8; 4])>>,
    /// Parity P4: crafting availability inputs, filled by
    /// the world only while the Crafting state is up (empty
    /// otherwise). `craft_have` counts item stacks by item
    /// string id over the player's carried items plus ground
    /// piles within the crafting radius (CDDA's
    /// `PICKUP_RANGE` = 6, square, same level — the ground
    /// model is the sim's per-tile top stack; see
    /// `World::ui_view`).
    pub craft_have: HashMap<String, u32>,
    /// Parity P4: best available level per tool quality id,
    /// over the same carried+nearby set as `craft_have`.
    pub craft_qualities: HashMap<String, i32>,
    /// Parity P4: the player stands on a BLANK-lit tile —
    /// CDDA's "too dark to craft" input (its crafting light
    /// check reads the player's own tile).
    pub craft_too_dark: bool,
}

/// Layout numbers shared by the renderer and the click
/// hit-test. Cell-quantised from the synthetic frames' pixel
/// geometry: full-frame panels inset ~1 cell (synthetic: 8px),
/// list rows start under the title, gameplay sidebar = the
/// cells right of the terrain rect.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub cols: usize,
    pub rows: usize,
    pub cell_w: u32,
    pub cell_h: u32,
    pub terrain: TerrainRect,
    /// First sidebar column (gameplay): the first cell column
    /// fully right of the terrain rect.
    pub sidebar_col: usize,
    /// Full-frame list geometry: first list row (grid row) and
    /// the panel's inner left column.
    pub list_top_row: usize,
    pub list_left_col: usize,
}

impl Layout {
    pub fn new(width: u32, height: u32, cell_w: u32, cell_h: u32) -> Layout {
        let cols = (width / cell_w.max(1)) as usize;
        let rows = (height / cell_h.max(1)) as usize;
        let terrain = synthetic_terrain_rect(width, height);
        let sidebar_col = ((terrain.w as u32).div_ceil(cell_w.max(1))) as usize;
        Layout {
            cols,
            rows,
            cell_w,
            cell_h,
            terrain,
            sidebar_col: sidebar_col.min(cols),
            list_top_row: 3,
            list_left_col: 2,
        }
    }
}

pub struct Ui {
    state: UiState,
    store: UiShmStore,
    kind: StoreKind,
    width: u32,
    height: u32,
    font: FontSet,
    grid: CellGrid,
    prev_grid: Option<CellGrid>,
    /// List cursor (Inventory / Crafting / MainMenu).
    cursor: usize,
    /// Look-around cursor tile (absolute world pos).
    look_cursor: [i32; 3],
    /// Selector marks (Lane M1: Pickup / Drop / DropAdjacent),
    /// parallel to the state's list rows. CDDA's PICKUP
    /// context marks/unmarks rows (Right/Left) and confirms
    /// the marked set; the sim also toggles with Space.
    marked: Vec<bool>,
    /// MessageLog scroll: lines scrolled UP from the newest
    /// page (0 = the latest messages fill the view). The
    /// reusable scrollable-text state (Lane M1).
    scroll_up: usize,
    /// The tile the Examine panel describes (absolute world
    /// pos), chosen by the direction prompt in rules.rs.
    examine_pos: [i32; 3],
    pixels: Vec<u8>,
    // -- Parity P4 crafting state -------------------------------
    /// The static crafting index (installed by the world at
    /// first publish; `None` until then — the crafting screen
    /// renders its empty state without it).
    craft_index: Option<std::sync::Arc<CraftingIndex>>,
    /// Selected category tab / subcategory tab indices.
    craft_tab: usize,
    craft_sub: usize,
    /// The committed text filter ("" = none). While a filter
    /// is active the list is CDDA's FILTERED list: every
    /// recipe whose result name or id contains it, across
    /// all categories.
    craft_filter: String,
    /// The filter edit buffer while filter entry is active
    /// (`f` or `/`); the list filters live on this buffer.
    craft_edit: Option<String>,
    /// Session favourites (recipe ids), toggled with `*`.
    /// UI-side only — no persistence beyond the session
    /// (CDDA persists them in its save; the sim has no save).
    craft_favorites: std::collections::HashSet<String>,
    /// Detail-pane scroll offset (lines).
    craft_detail_scroll: usize,
    /// List window top (first visible recipe row index).
    craft_list_top: usize,
    /// The current list, availability-sorted, with the key it
    /// was built for: (tab, sub, effective filter, favourites
    /// fingerprint, inventory fingerprint). Rebuilt only
    /// when the key changes, so rendering never rescans the
    /// corpus (see `craft_ensure_list`).
    craft_cache: Option<((usize, usize, String, u64, u64), Vec<usize>)>,
}

impl std::fmt::Debug for Ui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui")
            .field("state", &self.state)
            .field("size", &(self.width, self.height))
            .field("cursor", &self.cursor)
            .field("look_cursor", &self.look_cursor)
            .finish_non_exhaustive()
    }
}

impl Ui {
    pub fn new_memory(width: u32, height: u32) -> Result<Ui, StoreError> {
        let store = UiShmStore::create_memory(width, height)?;
        Ok(Self::with_store(store, StoreKind::Memory, width, height))
    }

    pub fn new_file(path: PathBuf, width: u32, height: u32) -> Result<Ui, StoreError> {
        let store = UiShmStore::create_file(&path, width, height)?;
        Ok(Self::with_store(store, StoreKind::File(path), width, height))
    }

    fn with_store(store: UiShmStore, kind: StoreKind, width: u32, height: u32) -> Ui {
        let font = FontSet::bundled();
        let layout = Layout::new(width, height, font.cell_w, font.cell_h);
        Ui {
            state: UiState::Gameplay,
            store,
            kind,
            width,
            height,
            grid: CellGrid::new(layout.cols, layout.rows),
            prev_grid: None,
            font,
            cursor: 0,
            look_cursor: [0, 0, 0],
            marked: Vec::new(),
            scroll_up: 0,
            examine_pos: [0, 0, 0],
            pixels: Vec::new(),
            craft_index: None,
            craft_tab: 0,
            craft_sub: 0,
            craft_filter: String::new(),
            craft_edit: None,
            craft_favorites: std::collections::HashSet::new(),
            craft_detail_scroll: 0,
            craft_list_top: 0,
            craft_cache: None,
        }
    }

    pub fn state(&self) -> UiState {
        self.state
    }

    pub fn mode(&self) -> UiMode {
        self.state.mode()
    }

    pub fn store(&self) -> &UiShmStore {
        &self.store
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn layout(&self) -> Layout {
        Layout::new(self.width, self.height, self.font.cell_w, self.font.cell_h)
    }

    pub fn grid(&self) -> &CellGrid {
        &self.grid
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn look_cursor(&self) -> [i32; 3] {
        self.look_cursor
    }

    pub fn set_look_cursor(&mut self, pos: [i32; 3]) {
        self.look_cursor = pos;
    }

    /// Enter a UI state (from Gameplay, on its binding key).
    /// The look cursor starts on the player.
    pub fn open(&mut self, state: UiState, player_pos: Option<[i32; 3]>) {
        self.state = state;
        self.cursor = 0;
        self.marked.clear();
        self.scroll_up = 0;
        // A half-typed crafting filter never survives a
        // screen change (the committed filter does — CDDA
        // keeps it for the session).
        self.craft_edit = None;
        if state == UiState::LookAround {
            self.look_cursor = player_pos.unwrap_or([0, 0, 0]);
        }
    }

    /// Enter the Examine state describing `pos` (Lane M1: the
    /// direction prompt in rules.rs resolved the tile).
    pub fn open_examine(&mut self, pos: [i32; 3]) {
        self.open(UiState::Examine, None);
        self.examine_pos = pos;
    }

    /// The tile the Examine panel describes.
    pub fn examine_pos(&self) -> [i32; 3] {
        self.examine_pos
    }

    /// The selector's chosen row indices (Lane M1): the
    /// marked rows when any row is marked, else the cursor
    /// row alone; empty when the list is empty. The world
    /// executes exactly these on Enter.
    pub fn selection(&self, len: usize) -> Vec<usize> {
        if len == 0 {
            return Vec::new();
        }
        let marked: Vec<usize> = self
            .marked
            .iter()
            .enumerate()
            .filter(|(_, m)| **m)
            .map(|(i, _)| i)
            .filter(|i| *i < len)
            .collect();
        if !marked.is_empty() {
            return marked;
        }
        if self.cursor < len {
            vec![self.cursor]
        } else {
            Vec::new()
        }
    }

    /// Whether row `i` is marked (selector rendering).
    pub fn is_marked(&self, i: usize) -> bool {
        self.marked.get(i).copied().unwrap_or(false)
    }

    /// Keep the mark list parallel to a list of `len` rows.
    fn sync_marks(&mut self, len: usize) {
        if self.marked.len() != len {
            self.marked.resize(len, false);
        }
    }

    /// Mark/unmark/toggle a selector row. Returns true when
    /// the mark actually changed (a frame must publish).
    fn set_mark(&mut self, idx: usize, len: usize, value: Option<bool>) -> bool {
        if idx >= len {
            return false;
        }
        self.sync_marks(len);
        let next = value.unwrap_or(!self.marked[idx]);
        if next == self.marked[idx] {
            return false;
        }
        self.marked[idx] = next;
        true
    }

    /// Force the state (entry-state selection: scene `ui_start`
    /// / `--ui-start`).
    pub fn set_state(&mut self, state: UiState, player_pos: Option<[i32; 3]>) {
        self.open(state, player_pos);
    }

    /// Install the P4 crafting index (the world builds it
    /// from the registry once, at first publish).
    pub fn set_crafting_index(&mut self, index: std::sync::Arc<CraftingIndex>) {
        self.craft_index = Some(index);
        self.craft_cache = None;
    }

    /// Whether the crafting index is installed yet.
    pub fn has_crafting_index(&self) -> bool {
        self.craft_index.is_some()
    }

    fn list_len(&self, view: &UiView) -> usize {
        match self.state {
            UiState::Inventory => view.carried.len(),
            UiState::Crafting => self.craft_list_len(),
            UiState::MainMenu => MENU_ENTRIES.len(),
            UiState::Pickup => view.ground_items.len(),
            UiState::Drop | UiState::DropAdjacent => view.carried.len(),
            _ => 0,
        }
    }

    /// Visible content rows of a full-frame text panel (the
    /// scrollable-text page size): rows below the title, above
    /// the footer line.
    fn text_page_rows(&self) -> usize {
        let layout = self.layout();
        layout.rows.saturating_sub(5).max(1)
    }

    /// Scroll the MessageLog by `delta` lines (positive =
    /// toward OLDER lines, the scroll-up direction). Clamps
    /// at both ends; returns true when the offset moved.
    fn scroll_log(&mut self, view: &UiView, delta: i32) -> bool {
        let page = self.text_page_rows();
        let max_up = view.messages.len().saturating_sub(page);
        let next = (self.scroll_up as i32 + delta).clamp(0, max_up as i32) as usize;
        if next == self.scroll_up {
            return false;
        }
        self.scroll_up = next;
        true
    }

    /// Handle one Key press while in a UiInput state. Returns
    /// true when anything visible changed (state, cursor, look
    /// cursor) and a new frame must be published. `look_bounds`
    /// clamps the look cursor (the world's scene extent).
    pub fn apply_ui_key(
        &mut self,
        key_code: i32,
        view: &UiView,
        look_bounds: ([i32; 3], [i32; 3]),
    ) -> bool {
        // The message log has its own key set (scrolling, not
        // a list cursor) — Lane M1's scrollable-text path.
        if self.state == UiState::MessageLog {
            return self.apply_log_key(key_code, view);
        }
        // Crafting has its own key set too (Parity P4: tabs,
        // subtabs, filter entry, favourites — CDDA's CRAFTING
        // keybindings context), handled wholesale below.
        if self.state == UiState::Crafting {
            return self.apply_craft_key(key_code, view);
        }
        let len = self.list_len(view);
        match key_code {
            k if k == KEY_ESCAPE => {
                // Esc leaves every UiInput state for Gameplay —
                // except MainMenu, the entry state: there is no
                // game behind it yet, so Esc is a no-op there.
                if self.state == UiState::MainMenu {
                    return false;
                }
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_UP => {
                return if self.state == UiState::LookAround {
                    self.move_look(0, -1, look_bounds)
                } else {
                    self.move_cursor(-1, len)
                };
            }
            k if k == KEY_DOWN => {
                return if self.state == UiState::LookAround {
                    self.move_look(0, 1, look_bounds)
                } else {
                    self.move_cursor(1, len)
                };
            }
            k if k == KEY_LEFT => {
                // Selector states (Lane M1): CDDA's PICKUP
                // context binds Left = unmark the selected
                // item, Right = mark it — the arrows mark,
                // they do not move the cursor there.
                return if self.state == UiState::LookAround {
                    self.move_look(-1, 0, look_bounds)
                } else if self.state.is_selector() {
                    let cur = self.cursor;
                    self.set_mark(cur, len, Some(false))
                } else {
                    self.move_cursor(-1, len)
                };
            }
            k if k == KEY_RIGHT => {
                return if self.state == UiState::LookAround {
                    self.move_look(1, 0, look_bounds)
                } else if self.state.is_selector() {
                    let cur = self.cursor;
                    self.set_mark(cur, len, Some(true))
                } else {
                    self.move_cursor(1, len)
                };
            }
            // Enter confirms a selector — but confirmation
            // EXECUTES world rules, so it is intercepted by
            // the world (rules.rs `confirm_selector`) before
            // this state machine ever sees it. A bare Ui
            // treats Enter as a no-op.
            k if k == KEY_ENTER => return false,
            k if k == KEY_PAGE_UP => return self.move_cursor(-10, len),
            k if k == KEY_PAGE_DOWN => return self.move_cursor(10, len),
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        match ch {
            // `q` backs out like Esc (§3.3) — except in
            // MainMenu, where CDDA binds it to Quit; the sim's
            // menu entries are display-only, so it is a no-op.
            'q' if self.state != UiState::MainMenu => {
                self.state = UiState::Gameplay;
                true
            }
            // Space toggles the mark on the cursor row in a
            // selector state (Lane M1; CDDA's PICKUP context
            // marks with Right, toggles are the same idea).
            ' ' if self.state.is_selector() => {
                let cur = self.cursor;
                self.set_mark(cur, len, None)
            }
            // Cursor keys follow the world keymap settlement
            // (S6): `s`/`d` are smash/drop in MapInput, so the
            // UI drops those movement aliases too — vi-keys
            // (plus `w`/`a`) everywhere.
            'j' | 'l' if self.state != UiState::LookAround => self.move_cursor(1, len),
            'k' | 'w' | 'h' if self.state != UiState::LookAround => self.move_cursor(-1, len),
            _ if self.state == UiState::LookAround => {
                let (dx, dy) = match ch {
                    'h' | 'a' => (-1, 0),
                    'l' => (1, 0),
                    'k' | 'w' => (0, -1),
                    'j' => (0, 1),
                    'y' => (-1, -1),
                    'u' => (1, -1),
                    'b' => (-1, 1),
                    'n' => (1, 1),
                    _ => return false,
                };
                self.move_look(dx, dy, look_bounds)
            }
            _ => false,
        }
    }

    /// MessageLog keys (Lane M1): the scrollable-text key set
    /// — arrows / vi-keys scroll by a line, PgUp/PgDn by a
    /// page, Home/End jump to the oldest/newest end, Esc/`q`
    /// back out (messages.cpp's dialog registers UP / DOWN /
    /// PAGE_UP / PAGE_DOWN / QUIT in its MESSAGE_LOG context).
    /// Returns true when anything visible changed.
    fn apply_log_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let page = self.text_page_rows() as i32;
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_UP => return self.scroll_log(view, 1),
            k if k == KEY_DOWN => return self.scroll_log(view, -1),
            k if k == KEY_PAGE_UP => return self.scroll_log(view, page),
            k if k == KEY_PAGE_DOWN => return self.scroll_log(view, -page),
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        match ch {
            'q' => {
                self.state = UiState::Gameplay;
                true
            }
            'k' | 'w' => self.scroll_log(view, 1),
            'j' => self.scroll_log(view, -1),
            'g' => {
                // Jump to the oldest end (vi convention).
                let max_up = view.messages.len().saturating_sub(self.text_page_rows());
                if self.scroll_up == max_up {
                    false
                } else {
                    self.scroll_up = max_up;
                    true
                }
            }
            'G' => {
                if self.scroll_up == 0 {
                    false
                } else {
                    self.scroll_up = 0;
                    true
                }
            }
            _ => false,
        }
    }

    fn move_cursor(&mut self, delta: i32, len: usize) -> bool {
        if len == 0 {
            return false;
        }
        let next = (self.cursor as i32 + delta).clamp(0, len as i32 - 1) as usize;
        if next == self.cursor {
            return false;
        }
        self.cursor = next;
        true
    }

    fn move_look(&mut self, dx: i32, dy: i32, bounds: ([i32; 3], [i32; 3])) -> bool {
        let next = [
            (self.look_cursor[0] + dx).clamp(bounds.0[0], bounds.1[0]),
            (self.look_cursor[1] + dy).clamp(bounds.0[1], bounds.1[1]),
            self.look_cursor[2],
        ];
        if next == self.look_cursor {
            return false;
        }
        self.look_cursor = next;
        true
    }

    /// Mouse click (UI pixels) while in UiInput: hit-test the
    /// list / menu rows. Returns true when the cursor moved.
    ///
    /// The hit-test geometry is PER STATE and must match what
    /// that state's renderer draws (menu-mouse fix, 2026-11-30
    /// — the pre-fix version used `list_top_row` for every
    /// state and had no right bound at all):
    /// - Inventory (`render_inventory`): rows start at
    ///   `list_top_row`; the selection highlight spans the
    ///   panel interior, up to the full-frame border column.
    /// - Crafting (`render_crafting`, Parity P4): dispatched
    ///   to `apply_craft_click` — category tab boxes (label
    ///   row 1), the subtab row (row 3), and list rows from
    ///   `CRAFT_LIST_TOP` in the columns left of the detail
    ///   pane; a click on the detail pane selects nothing.
    /// - MainMenu (`render_menu`): entries start at
    ///   `menu_box` + (2, 4) and end at the box's right border.
    /// - Pickup / Drop / DropAdjacent (`render_selector`,
    ///   Lane M1): rows start at `list_top_row` over the
    ///   carried / ground list, like Inventory.
    /// - MessageLog / Examine: no clickable rows (their
    ///   `list_len` is 0) — a click changes nothing; the log's
    ///   mouse parity is the wheel (`apply_wheel`), and the
    ///   examine panel is read-only text.
    /// Clicking only ever SELECTS (moves the list cursor);
    /// the menus have no activation semantics, so a click
    /// never confirms anything.
    pub fn apply_click(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        // Crafting (Parity P4) has tab/subtab/list geometry
        // of its own, and its tabs must answer even when the
        // current list is empty (e.g. the FAVORITE tab) — so
        // it is dispatched before the empty-list early-out.
        if self.state == UiState::Crafting {
            return self.apply_craft_click(x, y, view);
        }
        let len = self.list_len(view);
        if len == 0 {
            return false;
        }
        let layout = self.layout();
        // (first row, first column, first column NOT in the list)
        let (top_row, left_col, right_col) = match self.state {
            UiState::MainMenu => {
                let (bx, by, bw, _) = menu_box(&layout);
                (by + 4, bx + 2, bx + bw - 1)
            }
            _ => (
                layout.list_top_row,
                layout.list_left_col,
                layout.cols.saturating_sub(1).max(layout.list_left_col + 1),
            ),
        };
        if x < (left_col * layout.cell_w as usize) as i32
            || x >= (right_col * layout.cell_w as usize) as i32
            || y < (top_row * layout.cell_h as usize) as i32
        {
            return false;
        }
        let idx = ((y as usize) / layout.cell_h as usize).saturating_sub(top_row);
        if idx >= len || idx == self.cursor {
            return false;
        }
        self.cursor = idx;
        true
    }

    /// Wheel scroll while in UiInput: move the list cursor by
    /// the wheel delta (lines). `x`/`y` are the pointer's UI
    /// pixels (Parity P4: the crafting screen routes the
    /// wheel by pane — over the detail pane it scrolls the
    /// detail text, elsewhere the list cursor).
    pub fn apply_wheel(&mut self, x: i32, y: i32, delta: i32, view: &UiView) -> bool {
        if delta == 0 {
            return false;
        }
        // MessageLog (Lane M1): the wheel scrolls the text —
        // the established convention (+1 = selection DOWN,
        // toward newer content) moves the view toward the
        // newest lines, i.e. scroll_up decreases.
        if self.state == UiState::MessageLog {
            return self.scroll_log(view, -delta);
        }
        // Crafting (Parity P4): wheel over the detail pane
        // scrolls the detail text; over the list it moves
        // the cursor, like the other list states.
        if self.state == UiState::Crafting {
            let layout = self.layout();
            let over_detail =
                x >= (CRAFT_DETAIL_COL * layout.cell_w as usize) as i32 && y >= 0;
            if over_detail {
                return self.craft_scroll_detail(delta, view);
            }
            let len = self.craft_ensure_list(view).len();
            if len == 0 {
                return false;
            }
            let moved = self.move_cursor(delta, len);
            if moved {
                self.craft_detail_scroll = 0;
            }
            return moved;
        }
        // Examine is a read-only panel with no list and no
        // scroll model (its lines fit the sidebar panel);
        // LookAround's wheel belongs to the world cursor.
        if matches!(self.state, UiState::LookAround | UiState::Examine) {
            return false;
        }
        let len = self.list_len(view);
        if len == 0 {
            return false;
        }
        self.move_cursor(delta, len)
    }

    /// Rebuild the store at a new size (Resize): the store's
    /// geometry is fixed at creation, so a resize is a new
    /// store generation at the same location (same path / same
    /// in-process role); the next publish is a full frame. The
    /// state machine (state, cursor, look cursor) survives.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), StoreError> {
        if (width, height) == (self.width, self.height) || width == 0 || height == 0 {
            return Ok(());
        }
        self.store = match &self.kind {
            StoreKind::Memory => UiShmStore::create_memory(width, height)?,
            StoreKind::File(path) => UiShmStore::create_file(path, width, height)?,
        };
        self.width = width;
        self.height = height;
        let layout = self.layout();
        self.grid = CellGrid::new(layout.cols, layout.rows);
        self.prev_grid = None;
        Ok(())
    }

    /// Swap the backing store for a file store at `path` (the
    /// server does this once, after the HelloAck reports the
    /// screen size): same state machine, new store generation
    /// at the given size; the next publish is a full frame.
    pub fn attach_file(&mut self, path: PathBuf, width: u32, height: u32) -> Result<(), StoreError> {
        self.store = UiShmStore::create_file(&path, width, height)?;
        self.kind = StoreKind::File(path);
        self.width = width;
        self.height = height;
        let layout = self.layout();
        self.grid = CellGrid::new(layout.cols, layout.rows);
        self.prev_grid = None;
        Ok(())
    }

    /// Render the current state from `view`, publish into the
    /// store, and return the UiFrame notification for the
    /// socket. The dirty rect is the pixel bbox of the cells
    /// that changed since the last publish (full frame on the
    /// first publish and after a resize).
    pub fn publish(&mut self, view: &UiView) -> Result<UiFrameT, StoreError> {
        self.render(view);
        let dirty = match &self.prev_grid {
            None => DirtyRect::full(self.width, self.height),
            Some(prev) => self.changed_rect(prev),
        };
        self.font
            .rasterise_grid(&self.grid, self.width, self.height, &mut self.pixels);
        let pixels = std::mem::take(&mut self.pixels);
        let seq = self.store.write_frame_tight(&pixels, self.width, self.height, dirty)?;
        self.pixels = pixels;
        debug_assert!(seq > 0);
        let snap = self.store.read_latest()?;
        // Terrain-rect rule, audited per state against CDDA
        // 0.I-1 (2026-11-25):
        // - Gameplay: sidebar over the map — terrain rect.
        // - LookAround: terrain rect. game::look_around
        //   (game.cpp) opens w_info as a sidebar-sized window
        //   over the still-drawn map (ui_adaptor overlay +
        //   draw_look_around_cursor on the terrain), so the
        //   engine must mask the terrain rect exactly as in
        //   Gameplay, or the panel covers the whole world.
        // - Inventory: none. inventory_selector's window snaps
        //   to TERMX x TERMY (inventory_ui.cpp prepare_layout /
        //   resize_window) — a full-screen takeover.
        // - Crafting: none. crafting_gui builds its windows
        //   across FULL_SCREEN_WIDTH..TERMX x TERMY
        //   (crafting_gui.cpp) — a full-screen takeover.
        // - MainMenu: none. main_menu is the entry screen;
        //   there is no game/map behind it (main_menu.cpp).
        // - MessageLog (Lane M1): none. Messages::dialog
        //   (messages.cpp dialog::init) is TERMY tall and
        //   spans the width BETWEEN the side panels — a
        //   near-full-screen takeover of the map area, not a
        //   sidebar overlay. The sim has only the one right
        //   sidebar, so it renders as a full-frame panel.
        // - Examine (Lane M1): terrain rect, like LookAround.
        //   game::examine (game.cpp) prompts over the drawn
        //   map (choose_adjacent_highlight) and its generic
        //   result is feedback about one tile; the sim's
        //   panel is a sidebar info panel over the
        //   still-visible terrain (see render_examine for the
        //   named divergence from upstream's popups).
        // - Pickup / Drop / DropAdjacent (Lane M1): none.
        //   game_inventory's selectors (game_inventory.cpp,
        //   inventory_selector) snap to the full screen like
        //   the inventory selector proper.
        let terrain = match self.state {
            UiState::Gameplay | UiState::LookAround | UiState::Examine => {
                Some(self.layout().terrain)
            }
            _ => None,
        };
        // Look cursor (2026-11-30): CDDA draws the look
        // cursor ON the terrain (game::draw_look_around_cursor),
        // so while in LookAround the notification carries the
        // cursor tile for the engine's highlight; every other
        // state carries none.
        let look_cursor = match self.state {
            UiState::LookAround => Some(self.look_cursor),
            _ => None,
        };
        self.prev_grid = Some(self.grid.clone());
        Ok(frame_notification(&snap, self.state.mode(), terrain, look_cursor))
    }

    fn changed_rect(&self, prev: &CellGrid) -> DirtyRect {
        let layout = self.layout();
        if prev.cols != self.grid.cols || prev.rows != self.grid.rows {
            return DirtyRect::full(self.width, self.height);
        }
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        for y in 0..self.grid.rows {
            for x in 0..self.grid.cols {
                if prev.cells[y * prev.cols + x] != self.grid.cells[y * self.grid.cols + x] {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x0 == usize::MAX {
            return DirtyRect { x: 0, y: 0, w: 0, h: 0 };
        }
        DirtyRect {
            x: (x0 as u32 * layout.cell_w) as i32,
            y: (y0 as u32 * layout.cell_h) as i32,
            w: ((x1 - x0 + 1) as u32 * layout.cell_w) as i32,
            h: ((y1 - y0 + 1) as u32 * layout.cell_h) as i32,
        }
    }

    // -----------------------------------------------------------------
    // Rendering: state -> cell grid. Geometry mirrors the five
    // synthetic frames (same panels, same terrain rect rule);
    // the bar glyphs become real text.
    // -----------------------------------------------------------------

    fn render(&mut self, view: &UiView) {
        let layout = self.layout();
        if self.grid.cols != layout.cols || self.grid.rows != layout.rows {
            self.grid = CellGrid::new(layout.cols, layout.rows);
        }
        match self.state {
            UiState::Gameplay => self.render_gameplay(view, &layout),
            UiState::Inventory => self.render_inventory(view, &layout),
            UiState::Crafting => self.render_crafting(view, &layout),
            UiState::LookAround => self.render_look(view, &layout),
            UiState::MainMenu => self.render_menu(view, &layout),
            UiState::MessageLog => self.render_messages(view, &layout),
            UiState::Examine => self.render_examine(view, &layout),
            UiState::Pickup => {
                let rows = view.ground_items.clone();
                self.render_selector(&layout, "Pick up", &rows, "(nothing here to pick up)")
            }
            UiState::Drop => {
                let rows = view.carried.clone();
                self.render_selector(&layout, "Drop", &rows, "(nothing carried)")
            }
            UiState::DropAdjacent => {
                let rows = view.carried.clone();
                self.render_selector(
                    &layout,
                    "Drop to adjacent tile",
                    &rows,
                    "(nothing carried)",
                )
            }
        }
    }

    /// The gameplay sidebar (Lane P2, parity map §2.1):
    /// CDDA's panel stack from `panels.cpp`, borderless, in
    /// CDDA's field order — body-part HP grid, stat block,
    /// the not-simulated cluster (fields whose CDDA inputs
    /// the sim does not model, decision D1=A: shown, honestly
    /// labelled, never faked), place/weather header with the
    /// minimap beside it, carried-weight line, and the recent
    /// messages area. No title line and no key hints (map
    /// S9/S-title: CDDA's sidebar has neither).
    fn render_gameplay(&mut self, view: &UiView, layout: &Layout) {
        let g = &mut self.grid;
        g.clear(COL_CLEAR);
        let sb = layout.sidebar_col;
        if sb >= layout.cols {
            return;
        }
        // Sidebar background (the terrain rect stays unpainted,
        // alpha 0 — Route B's shape, as in draw_gameplay_sidebar).
        g.fill_bg(sb, 0, layout.cols - sb, layout.rows, COL_BG);
        let x = sb;
        // Sub-columns, CDDA's three-abreast stat layout.
        let (ca, cb, cc) = (x, x + 16, x + 32);
        let cb2 = x + 24;
        const NS: &str = "not simulated";

        // -- Body-part HP grid (S1) --------------------------
        // CDDA's arrangement: arms/head row, legs/torso row.
        if let Some(parts) = view.body_parts {
            let grid: [[usize; 3]; 2] = [
                [crate::world::BP_L_ARM, crate::world::BP_HEAD, crate::world::BP_R_ARM],
                [crate::world::BP_L_LEG, crate::world::BP_TORSO, crate::world::BP_R_LEG],
            ];
            for (r, row) in grid.iter().enumerate() {
                for (c, &part) in row.iter().enumerate() {
                    let cx = [ca, cb, cc][c];
                    let hp = parts[part];
                    g.text(
                        cx,
                        r,
                        &format!("{:<6}", crate::world::BODY_PART_NAMES[part]),
                        COL_FG,
                        COL_BG,
                    );
                    // The bar: 5 pipes; the lit count and the
                    // colour both encode the part's fraction
                    // (CDDA's hp-bar convention).
                    let lit = ((hp.max(0) * 5 + 99) / 100).min(5) as usize;
                    let col = if hp > 50 {
                        COL_GREEN
                    } else if hp > 25 {
                        COL_YELLOW
                    } else {
                        COL_RED
                    };
                    for i in 0..5 {
                        let c = if i < lit { col } else { COL_DIM };
                        g.put(cx + 6 + i, r, '|', c, COL_BG);
                    }
                }
            }
        }

        // -- Stat block (S2) ---------------------------------
        let s = view.stats;
        g.text(ca, 2, "Stam: n/s", COL_FG, COL_BG);
        g.text(cb, 2, &format!("Speed: {}", view.speed), COL_FG, COL_BG);
        let move_line = if view.in_vehicle {
            format!("Move: {}", view.move_balance)
        } else {
            format!("Move: {}(W)", view.move_balance)
        };
        g.text(cc, 2, &move_line, COL_FG, COL_BG);
        g.text(ca, 3, &format!("Str: {}", s.strength), COL_FG, COL_BG);
        g.text(cb, 3, &format!("Dex: {}", s.dexterity), COL_FG, COL_BG);
        g.text(cc, 3, "Power: --", COL_FG, COL_BG);
        g.text(ca, 4, &format!("Int: {}", s.intelligence), COL_FG, COL_BG);
        g.text(cb, 4, &format!("Per: {}", s.perception), COL_FG, COL_BG);
        g.text(cc, 4, "Safe: n/s", COL_FG, COL_BG);

        // -- Not-simulated cluster (S3, D1=A) ----------------
        // CDDA's inputs for these — morale, weariness, pain,
        // hunger/thirst, rest, focus — are systems the sim
        // does not have. The fields render, labelled; no
        // values are invented. (Activity is the exception:
        // the sim has no activity system at all, so "None"
        // is true by construction.)
        g.text(ca, 5, &format!("Focus: {NS}"), COL_DIM, COL_BG);
        g.text(cb2, 5, &format!("Mood: {NS}"), COL_DIM, COL_BG);
        g.text(ca, 6, &format!("Weariness: {NS}"), COL_DIM, COL_BG);
        g.text(x + 26, 6, "Activity: None", COL_FG, COL_BG);
        g.text(ca, 7, &format!("Pain: {NS}"), COL_DIM, COL_BG);
        g.text(cb2, 7, &format!("Thirst: {NS}"), COL_DIM, COL_BG);
        g.text(ca, 8, &format!("Rest: {NS}"), COL_DIM, COL_BG);
        g.text(cb2, 8, &format!("Hunger: {NS}"), COL_DIM, COL_BG);
        g.text(ca, 9, &format!("Weary Malus: {NS}"), COL_DIM, COL_BG);

        // -- Header (S4) + minimap (S5) ----------------------
        g.text(ca, 11, &format!("Place: {}", view.place_name), COL_FG, COL_BG);
        g.text(ca, 12, &format!("Lighting: {}", view.lighting), COL_FG, COL_BG);
        let weather = {
            let mut ch = view.weather.chars();
            match ch.next() {
                Some(f) => f.to_uppercase().collect::<String>() + ch.as_str(),
                None => String::new(),
            }
        };
        g.text(ca, 13, &format!("Weather: {weather}"), COL_FG, COL_BG);
        // The sim's calendar is a plain seconds counter with
        // no lunar epoch, so a moon phase would be invented:
        // labelled, per D1=A.
        g.text(ca, 14, &format!("Moon: {NS}"), COL_DIM, COL_BG);
        // view.clock is "Day {n}  {hh}:{mm}" (world-formatted).
        let (day, tod) = view
            .clock
            .split_once("  ")
            .map_or((view.clock.as_str(), ""), |(d, t)| (d, t));
        g.text(ca, 15, &format!("Date: {day}"), COL_FG, COL_BG);
        g.text(ca, 16, &format!("Time: {tod}"), COL_FG, COL_BG);
        // Minimap beside the header lines (CDDA's placement):
        // glyph cells at the sidebar's right block.
        for (r, row) in view.minimap.iter().enumerate() {
            for (c, &(ch, fg)) in row.iter().enumerate() {
                if ch != ' ' {
                    g.put(cc + c, 11 + r, ch, fg, COL_BG);
                }
            }
        }

        // -- Carried weight (S2's weight line) ---------------
        let lbs = |grams: u64| grams as f64 / 453.592;
        g.text(
            ca,
            18,
            &format!(
                "Weight :  {:.1}/{:.1} lbs",
                lbs(view.carried_weight_g),
                lbs(view.weight_capacity_g)
            ),
            COL_FG,
            COL_BG,
        );

        // -- Recent messages (S7) ----------------------------
        // Borderless area under the panels, newest last;
        // lines are one colour — message types are not stored
        // per message (map L3, lane P6), so CDDA's per-type
        // colour coding is not reproduced here.
        let ly = 20;
        if ly < layout.rows {
            let avail = layout.rows - ly;
            let start = view.messages.len().saturating_sub(avail);
            for (i, line) in view.messages[start..].iter().enumerate() {
                g.text(x, ly + i, line, COL_DIM, COL_BG);
            }
        }
    }

    fn panel_frame(&mut self, layout: &Layout, title: &str) {
        let g = &mut self.grid;
        g.clear(COL_BG);
        if layout.cols >= 2 && layout.rows >= 2 {
            g.border(0, 0, layout.cols, layout.rows, COL_FG, COL_BG);
        }
        g.text_bold(2, 1, title, COL_ACCENT, COL_BG);
    }

    fn render_inventory(&mut self, view: &UiView, layout: &Layout) {
        self.panel_frame(layout, "Inventory");
        let g = &mut self.grid;
        let top = layout.list_top_row;
        if view.carried.is_empty() {
            g.text(layout.list_left_col, top, "(nothing carried)", COL_DIM, COL_BG);
        }
        for (i, (name, count)) in view.carried.iter().enumerate() {
            let y = top + i;
            if y + 1 >= layout.rows {
                break;
            }
            let selected = i == self.cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, layout.cols - 2, 1, COL_HILITE_BG);
            }
            let marker = if selected { ">" } else { " " };
            let letter = (b'a' + (i % 26) as u8) as char;
            let mut line = format!("{marker} {letter}) {name}");
            if *count > 1 {
                line.push_str(&format!(" × {count}"));
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(layout.list_left_col, y, &line, fg, bg);
        }
        if layout.rows >= 2 {
            g.text(2, layout.rows - 2, "j/k: move   Esc/q: back", COL_DIM, COL_BG);
        }
    }

    /// Crafting (Parity P4): the real recipe corpus behind
    /// CDDA's tab organisation, with its detail pane. Layout
    /// mirrors crafting_gui.cpp (see the `CRAFT_*` consts):
    /// category tab boxes over a full-frame window, subtab
    /// row, head-info row (filter echo left, the selected
    /// recipe's availability verdict right — the spot of
    /// CDDA's can-craft indicator), then list (left, name
    /// field 27 wide) + detail (from column 32). There is no
    /// "Crafting" panel title — CDDA's screen has none (the
    /// tab boxes are its header). DISPLAY ONLY per D2=A:
    /// selecting a recipe never crafts (plan §3.2 non-goal);
    /// the footer says so, and the fields the sim cannot
    /// support (skill levels, failure chances) are absent
    /// rather than faked.
    fn render_crafting(&mut self, view: &UiView, layout: &Layout) {
        // Resolve everything the drawing needs into owned
        // values first (the grid borrow below is exclusive).
        let list = self.craft_ensure_list(view).to_vec();
        let len = list.len();
        let page = craft_content_rows(layout);
        if self.cursor < self.craft_list_top {
            self.craft_list_top = self.cursor;
        }
        if self.cursor >= self.craft_list_top + page {
            self.craft_list_top = self.cursor + 1 - page;
        }
        let max_top = len.saturating_sub(page);
        if self.craft_list_top > max_top {
            self.craft_list_top = max_top;
        }
        let top = self.craft_list_top;
        let selected = list.get(self.cursor).copied();
        let tab_spans = self.craft_tab_spans(layout);
        let sub_spans = self.craft_sub_spans(layout);
        let detail_w = layout.cols.saturating_sub(CRAFT_DETAIL_COL + 1).max(8);
        let (rows_data, detail_lines, verdict) = match (&self.craft_index, selected) {
            (Some(index), Some(_)) => {
                let rows_data: Vec<(String, bool)> = list[top..]
                    .iter()
                    .take(page)
                    .map(|&ri| {
                        let r = &index.recipes[ri];
                        (craft_trim_name(&r.result_name), craft_can_craft(r, view))
                    })
                    .collect();
                let detail = selected.map(|ri| self.craft_detail_lines(ri, view, detail_w));
                let verdict = selected.map(|ri| craft_verdict(&index.recipes[ri], view));
                (rows_data, detail, verdict)
            }
            _ => (Vec::new(), None, None),
        };
        let detail_len = detail_lines.as_ref().map_or(0, |d| d.len());
        let max_scroll = detail_len.saturating_sub(page);
        if self.craft_detail_scroll > max_scroll {
            self.craft_detail_scroll = max_scroll;
        }
        let dscroll = self.craft_detail_scroll;
        let editing = self.craft_edit.clone();
        let filter = self.craft_filter.clone();
        let is_fav_tab = self.craft_is_favorite_tab();
        let has_index = self.craft_index.is_some();

        let g = &mut self.grid;
        g.clear(COL_BG);
        if layout.cols >= 4 && layout.rows >= 8 {
            g.border(0, 2, layout.cols, layout.rows - 2, COL_FG, COL_BG);
        }
        // Category tab boxes (rows 0..2), drawn over the
        // window's top border like CDDA's tab boxes.
        if let Some(index) = &self.craft_index {
            for (ti, x0, x1) in &tab_spans {
                let w = x1 - x0;
                if w >= 2 {
                    g.border(*x0, 0, w, 3, COL_FG, COL_BG);
                }
                let label = &index.tabs[*ti].label;
                if *ti == self.craft_tab {
                    g.fill_bg(x0 + 1, 1, w.saturating_sub(2), 1, COL_HILITE_BG);
                    g.text_bold(x0 + 1, 1, label, COL_ACCENT, COL_HILITE_BG);
                } else {
                    g.text(x0 + 1, 1, label, COL_FG, COL_BG);
                }
            }
            // Subtab row (row 3): the selected subtab is
            // bracketed < LABEL > (CDDA draws prev/next
            // brackets at the row's ends; the bracket pair
            // here marks the selection).
            for (si, x0, _) in &sub_spans {
                let label = &index.tabs[self.craft_tab.min(index.tabs.len() - 1)].subs[*si].1;
                if *si == self.craft_sub {
                    let w = label.chars().count() + 4;
                    g.fill_bg(*x0, 3, w, 1, COL_HILITE_BG);
                    g.text_bold(*x0, 3, &format!("< {label} >"), COL_ACCENT, COL_HILITE_BG);
                } else {
                    g.text(x0 + 1, 3, label, COL_FG, COL_BG);
                }
            }
        }
        // Head-info row (row 4): filter echo left, verdict
        // right.
        if let Some(buf) = &editing {
            g.text(2, 4, &format!("Filter: {buf}_"), COL_ACCENT, COL_BG);
        } else if !filter.is_empty() {
            g.text(
                2,
                4,
                &format!("Filter: \"{filter}\" — {len} recipes"),
                COL_DIM,
                COL_BG,
            );
        }
        if let Some((text, col)) = verdict {
            let x = layout.cols.saturating_sub(2 + text.chars().count());
            g.text(x, 4, text, col, COL_BG);
        }
        // Recipe list.
        if len == 0 {
            let msg = if !has_index {
                "(recipe data not loaded)"
            } else if editing.is_some() || !filter.is_empty() {
                "no recipes match the filter"
            } else if is_fav_tab {
                "no favourite recipes — * marks the selected recipe"
            } else {
                "(no recipes)"
            };
            g.text(2, CRAFT_LIST_TOP, msg, COL_DIM, COL_BG);
        }
        for (vi, (name, can)) in rows_data.iter().enumerate() {
            let y = CRAFT_LIST_TOP + vi;
            let i = top + vi;
            let is_sel = i == self.cursor;
            if is_sel {
                g.fill_bg(1, y, CRAFT_DETAIL_COL - 2, 1, COL_HILITE_BG);
            }
            let fg = if is_sel {
                COL_ACCENT
            } else if *can {
                COL_FG
            } else {
                COL_DIM
            };
            let bg = if is_sel { COL_HILITE_BG } else { COL_BG };
            g.text(2, y, name, fg, bg);
        }
        // Detail pane (scrollable; the wheel routes here).
        if let Some(lines) = &detail_lines {
            for (vi, (text, fg, bold)) in
                lines.iter().skip(dscroll).take(page).enumerate()
            {
                let y = CRAFT_LIST_TOP + vi;
                if *bold {
                    g.text_bold(CRAFT_DETAIL_COL, y, text, *fg, COL_BG);
                } else {
                    g.text(CRAFT_DETAIL_COL, y, text, *fg, COL_BG);
                }
            }
            if dscroll > 0 {
                g.put(layout.cols - 2, CRAFT_LIST_TOP, '↑', COL_DIM, COL_BG);
            }
            if dscroll + page < detail_len {
                g.put(
                    layout.cols - 2,
                    CRAFT_LIST_TOP + page - 1,
                    '↓',
                    COL_DIM,
                    COL_BG,
                );
            }
        }
        // Footer: the working keys, then the honesty line.
        if layout.rows >= 6 {
            let keys = if editing.is_some() {
                "Enter: apply filter    Esc: cancel"
            } else {
                "f: filter  r: reset filter  *: favourite  Tab: category  Left/Right: subcategory  j/k: select"
            };
            g.text(2, layout.rows - 3, keys, COL_DIM, COL_BG);
            g.text(
                2,
                layout.rows - 2,
                "Display only: selecting a recipe does not craft it (plan §3.2). Skills and failure chances are not simulated.",
                COL_DIM,
                COL_BG,
            );
        }
    }

    // -----------------------------------------------------------------
    // Crafting machinery (Parity P4)
    // -----------------------------------------------------------------

    /// The filter string the list currently obeys: the edit
    /// buffer while filter entry is active (CDDA filters
    /// live while typing), else the committed filter.
    fn craft_effective_filter(&self) -> String {
        self.craft_edit.clone().unwrap_or_else(|| self.craft_filter.clone())
    }

    /// Whether the current tab/subtab is the wildcard
    /// category's FAVORITE subtab (its list is composed from
    /// the session favourites, not the static index).
    fn craft_is_favorite_tab(&self) -> bool {
        let Some(index) = &self.craft_index else { return false };
        let Some(tab) = index.tabs.get(self.craft_tab) else { return false };
        tab.id == "CC_*"
            && tab
                .subs
                .get(self.craft_sub)
                .map(|(id, _)| id == "CSC_*_FAVORITE")
                .unwrap_or(false)
    }

    /// The current list BEFORE the availability tier: the
    /// static (tab, subtab) list, the favourites list, or —
    /// while a filter is active — every recipe whose result
    /// name or id contains the filter (CDDA's FILTERED list
    /// spans all categories).
    fn craft_base_list(&self) -> Vec<usize> {
        let Some(index) = &self.craft_index else { return Vec::new() };
        let filter = self.craft_effective_filter();
        if !filter.is_empty() {
            let needle = filter.to_lowercase();
            return index
                .all
                .iter()
                .copied()
                .filter(|&ri| {
                    let r = &index.recipes[ri];
                    r.result_name.to_lowercase().contains(&needle)
                        || r.id.to_lowercase().contains(&needle)
                })
                .collect();
        }
        if self.craft_is_favorite_tab() {
            return index
                .all
                .iter()
                .copied()
                .filter(|&ri| self.craft_favorites.contains(&index.recipes[ri].id))
                .collect();
        }
        index
            .lists
            .get(self.craft_tab)
            .and_then(|subs| subs.get(self.craft_sub))
            .cloned()
            .unwrap_or_default()
    }

    /// Current crafting list length (see `craft_base_list`;
    /// the availability tier never changes the length).
    fn craft_list_len(&self) -> usize {
        self.craft_base_list().len()
    }

    /// FNV-1a fingerprint of the session favourites.
    fn craft_fav_fp(&self) -> u64 {
        let mut ids: Vec<&String> = self.craft_favorites.iter().collect();
        ids.sort();
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for id in ids {
            for b in id.bytes() {
                h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
            }
            h = (h ^ 0xff).wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    /// The current list with CDDA's live tier applied
    /// (craftable recipes first, stable within tiers),
    /// cached under (tab, sub, effective filter, favourites
    /// fingerprint, inventory fingerprint): rebuilt only
    /// when one of those changes, so a render pass costs the
    /// visible window, not a corpus scan. Also clamps the
    /// shared cursor into the list.
    fn craft_ensure_list(&mut self, view: &UiView) -> &[usize] {
        let key = (
            self.craft_tab,
            self.craft_sub,
            self.craft_effective_filter(),
            self.craft_fav_fp(),
            craft_view_fp(view),
        );
        let stale = self.craft_cache.as_ref().map(|(k, _)| *k != key).unwrap_or(true);
        if stale {
            let mut list = self.craft_base_list();
            if let Some(index) = self.craft_index.clone() {
                list.sort_by_key(|&ri| !craft_can_craft(&index.recipes[ri], view));
            }
            let len = list.len();
            if len == 0 {
                self.cursor = 0;
            } else if self.cursor >= len {
                self.cursor = len - 1;
            }
            self.craft_cache = Some((key, list));
        }
        &self.craft_cache.as_ref().unwrap().1
    }

    /// Move the crafting cursor; a real move resets the
    /// detail scroll (the pane now describes another recipe).
    fn craft_move(&mut self, delta: i32, len: usize) -> bool {
        let moved = self.move_cursor(delta, len);
        if moved {
            self.craft_detail_scroll = 0;
        }
        moved
    }

    /// Step the subtab selection by `dir`, skipping subtabs
    /// whose static list is empty — CDDA's rule (LEFT/RIGHT
    /// in crafting_gui.cpp), with CSC_ALL never skipped and
    /// the FAVORITE subtab counting the session favourites.
    /// A no-op while a filter is active (CDDA locks the
    /// subtabs in FILTERED mode).
    fn craft_step_sub(&mut self, dir: i32) -> bool {
        if !self.craft_effective_filter().is_empty() {
            return false;
        }
        let Some(index) = self.craft_index.clone() else { return false };
        let Some(tab) = index.tabs.get(self.craft_tab) else { return false };
        let n = tab.subs.len();
        if n <= 1 {
            return false;
        }
        let mut next = self.craft_sub as i32;
        for _ in 0..n {
            next = (next + dir).rem_euclid(n as i32);
            if next as usize == self.craft_sub {
                return false;
            }
            let (sub_id, _) = &tab.subs[next as usize];
            let non_empty = if sub_id == "CSC_ALL" {
                true
            } else if tab.id == "CC_*" && sub_id == "CSC_*_FAVORITE" {
                !self.craft_favorites.is_empty()
            } else {
                index
                    .lists
                    .get(self.craft_tab)
                    .and_then(|subs| subs.get(next as usize))
                    .map(|l| !l.is_empty())
                    .unwrap_or(false)
            };
            if non_empty {
                self.craft_sub = next as usize;
                self.cursor = 0;
                self.craft_detail_scroll = 0;
                self.craft_list_top = 0;
                self.craft_cache = None;
                return true;
            }
        }
        false
    }

    /// Toggle the selected recipe's session favourite (`*`,
    /// CDDA's TOGGLE_FAVORITE).
    fn craft_toggle_favorite(&mut self, view: &UiView) -> bool {
        let cursor = self.cursor;
        let selected = self.craft_ensure_list(view).get(cursor).copied();
        let Some(ri) = selected else { return false };
        let Some(index) = &self.craft_index else { return false };
        let id = index.recipes[ri].id.clone();
        if !self.craft_favorites.insert(id.clone()) {
            self.craft_favorites.remove(&id);
        }
        self.craft_cache = None;
        true
    }

    /// Scroll the detail pane by `delta` lines (wheel over
    /// the pane). Returns true when the offset moved.
    fn craft_scroll_detail(&mut self, delta: i32, view: &UiView) -> bool {
        let layout = self.layout();
        let page = craft_content_rows(&layout);
        let cursor = self.cursor;
        let selected = self.craft_ensure_list(view).get(cursor).copied();
        let Some(ri) = selected else { return false };
        let width = layout.cols.saturating_sub(CRAFT_DETAIL_COL + 1).max(8);
        let lines = self.craft_detail_lines(ri, view, width);
        let max = lines.len().saturating_sub(page);
        let next = (self.craft_detail_scroll as i32 + delta).clamp(0, max as i32) as usize;
        if next == self.craft_detail_scroll {
            return false;
        }
        self.craft_detail_scroll = next;
        true
    }

    /// The crafting key set (CDDA's CRAFTING context,
    /// keybindings.json): Tab cycles the category (Shift-Tab
    /// / PREV_TAB is not representable — the sim's input
    /// carries no modifiers and ui-share has no Backtab key),
    /// Left/Right (and h/l) step the subtab, Up/Down (j/k)
    /// move, PgUp/PgDn scroll at CDDA's rate, Home/End jump,
    /// `f` or `/` opens filter entry, `r` resets the filter,
    /// `*` toggles a favourite, Enter does nothing (D2=A:
    /// no crafting execution). While filter entry is active
    /// every printable key edits the buffer instead.
    fn apply_craft_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let len = self.craft_ensure_list(view).len();
        if self.craft_edit.is_some() {
            match key_code {
                k if k == KEY_ENTER => {
                    self.craft_filter = self.craft_edit.take().unwrap_or_default();
                    self.craft_cache = None;
                    return true;
                }
                k if k == KEY_ESCAPE => {
                    self.craft_edit = None;
                    self.craft_cache = None;
                    return true;
                }
                k if k == KEY_BACKSPACE => {
                    let popped = self
                        .craft_edit
                        .as_mut()
                        .map(|b| b.pop().is_some())
                        .unwrap_or(false);
                    if popped {
                        self.craft_cache = None;
                    }
                    return popped;
                }
                k if (0x20..0x7f).contains(&k) => {
                    if let (Some(buf), Some(ch)) =
                        (self.craft_edit.as_mut(), char::from_u32(k as u32))
                    {
                        buf.push(ch);
                        self.craft_cache = None;
                        return true;
                    }
                    return false;
                }
                _ => return false,
            }
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_TAB => {
                let n = self.craft_index.as_ref().map_or(0, |i| i.tabs.len());
                if n == 0 {
                    return false;
                }
                self.craft_tab = (self.craft_tab + 1) % n;
                self.craft_sub = 0;
                self.cursor = 0;
                self.craft_detail_scroll = 0;
                self.craft_list_top = 0;
                self.craft_cache = None;
                return true;
            }
            k if k == KEY_LEFT => return self.craft_step_sub(-1),
            k if k == KEY_RIGHT => return self.craft_step_sub(1),
            k if k == KEY_UP => return self.craft_move(-1, len),
            k if k == KEY_DOWN => return self.craft_move(1, len),
            k if k == KEY_PAGE_UP => {
                let step = if len > 20 { 10 } else { 3 };
                return self.craft_move(-step, len);
            }
            k if k == KEY_PAGE_DOWN => {
                let step = if len > 20 { 10 } else { 3 };
                return self.craft_move(step, len);
            }
            k if k == KEY_HOME => {
                if len == 0 || self.cursor == 0 {
                    return false;
                }
                self.cursor = 0;
                self.craft_detail_scroll = 0;
                return true;
            }
            k if k == KEY_END => {
                if len == 0 || self.cursor + 1 == len {
                    return false;
                }
                self.cursor = len - 1;
                self.craft_detail_scroll = 0;
                return true;
            }
            // Enter selects a recipe in CDDA — here it is a
            // deliberate no-op (D2=A: display parity only,
            // crafting execution is the §3.2 non-goal).
            k if k == KEY_ENTER => return false,
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        match ch {
            'q' => {
                self.state = UiState::Gameplay;
                true
            }
            'h' => self.craft_step_sub(-1),
            'l' => self.craft_step_sub(1),
            'k' => self.craft_move(-1, len),
            'j' => self.craft_move(1, len),
            'f' | '/' => {
                self.craft_edit = Some(self.craft_filter.clone());
                true
            }
            'r' => {
                if self.craft_filter.is_empty() {
                    false
                } else {
                    self.craft_filter.clear();
                    self.craft_cache = None;
                    true
                }
            }
            '*' => self.craft_toggle_favorite(view),
            _ => false,
        }
    }

    /// Crafting click hit-test (Parity P4), sharing its
    /// geometry helpers with `render_crafting`: the category
    /// tab boxes answer on their label row (row 1), the
    /// subtab row is row 3, list rows run from
    /// `CRAFT_LIST_TOP` in the columns left of the detail
    /// pane. Clicking only ever SELECTS (a tab or a row);
    /// the detail pane selects nothing.
    fn apply_craft_click(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        if x < 0 || y < 0 {
            return false;
        }
        let layout = self.layout();
        let cx = x as usize / layout.cell_w.max(1) as usize;
        let cy = y as usize / layout.cell_h.max(1) as usize;
        if cy == 1 {
            for (ti, x0, x1) in self.craft_tab_spans(&layout) {
                if cx >= x0 && cx < x1 {
                    if ti == self.craft_tab {
                        return false;
                    }
                    self.craft_tab = ti;
                    self.craft_sub = 0;
                    self.cursor = 0;
                    self.craft_detail_scroll = 0;
                    self.craft_list_top = 0;
                    self.craft_cache = None;
                    return true;
                }
            }
            return false;
        }
        if cy == 3 {
            for (si, x0, x1) in self.craft_sub_spans(&layout) {
                if cx >= x0 && cx < x1 {
                    if si == self.craft_sub {
                        return false;
                    }
                    self.craft_sub = si;
                    self.cursor = 0;
                    self.craft_detail_scroll = 0;
                    self.craft_list_top = 0;
                    self.craft_cache = None;
                    return true;
                }
            }
            return false;
        }
        if cy >= CRAFT_LIST_TOP && cy < layout.rows.saturating_sub(3) && cx < CRAFT_DETAIL_COL {
            let len = self.craft_ensure_list(view).len();
            let idx = self.craft_list_top + (cy - CRAFT_LIST_TOP);
            if idx < len && idx != self.cursor {
                self.cursor = idx;
                self.craft_detail_scroll = 0;
                return true;
            }
        }
        false
    }

    /// Category tab spans: (tab index, first col, end col)
    /// for the tabs actually drawn. Boxes sit side by side
    /// from column 2; when the selected tab would fall off
    /// the right edge the row scrolls so it stays visible
    /// (CDDA scrolls its tab row the same way).
    fn craft_tab_spans(&self, layout: &Layout) -> Vec<(usize, usize, usize)> {
        let Some(index) = &self.craft_index else { return Vec::new() };
        let widths: Vec<usize> = index
            .tabs
            .iter()
            .map(|t| t.label.chars().count() + 2)
            .collect();
        let mut start = 0;
        loop {
            let mut x = 2usize;
            let mut sel_end = usize::MAX;
            for (i, w) in widths.iter().enumerate().skip(start) {
                if i == self.craft_tab {
                    sel_end = x + w;
                }
                x += w + 1;
            }
            if sel_end <= layout.cols.saturating_sub(1) || start >= self.craft_tab {
                break;
            }
            start += 1;
        }
        let mut out = Vec::new();
        let mut x = 2usize;
        for (i, w) in widths.iter().enumerate().skip(start) {
            if x >= layout.cols {
                break;
            }
            out.push((i, x, x + w));
            x += w + 1;
        }
        out
    }

    /// Subtab spans: (subtab index, first col, end col). The
    /// selected subtab's span includes its `< ... >`
    /// brackets; the others carry one padding space a side.
    fn craft_sub_spans(&self, layout: &Layout) -> Vec<(usize, usize, usize)> {
        let Some(index) = &self.craft_index else { return Vec::new() };
        let Some(tab) = index.tabs.get(self.craft_tab) else { return Vec::new() };
        let widths: Vec<usize> = tab
            .subs
            .iter()
            .enumerate()
            .map(|(i, (_, label))| {
                label.chars().count() + if i == self.craft_sub { 4 } else { 2 }
            })
            .collect();
        let mut start = 0;
        loop {
            let mut x = 2usize;
            let mut sel_end = usize::MAX;
            for (i, w) in widths.iter().enumerate().skip(start) {
                if i == self.craft_sub {
                    sel_end = x + w;
                }
                x += w + 1;
            }
            if sel_end <= layout.cols.saturating_sub(1) || start >= self.craft_sub {
                break;
            }
            start += 1;
        }
        let mut out = Vec::new();
        let mut x = 2usize;
        for (i, w) in widths.iter().enumerate().skip(start) {
            if x >= layout.cols {
                break;
            }
            out.push((i, x, x + w));
            x += w + 1;
        }
        out
    }

    /// The selected recipe's detail-pane lines (Parity P4),
    /// word-wrapped to `width`: CDDA's `recipe::info` head
    /// (crafter, primary skill, difficulty, time, dark
    /// crafting, nearby count), the tools/components
    /// sections with required vs on-hand counts, then the
    /// result item-info block headed "Recipe Result".
    /// Fields the sim does not model are omitted, never
    /// invented: no skill levels or failure chances (no
    /// skill model), no activity level or batch savings
    /// (not in the P1 recipe record). Tool satisfaction is
    /// presence-based — the sim has no charge model, so a
    /// "(N charges)" requirement reads as the tool itself.
    fn craft_detail_lines(
        &self,
        recipe_idx: usize,
        view: &UiView,
        width: usize,
    ) -> Vec<(String, [u8; 4], bool)> {
        let mut out: Vec<(String, [u8; 4], bool)> = Vec::new();
        let Some(index) = &self.craft_index else { return out };
        let Some(r) = index.recipes.get(recipe_idx) else { return out };
        let have = |id: &str| view.craft_have.get(id).copied().unwrap_or(0);
        let line = |out: &mut Vec<(String, [u8; 4], bool)>, s: String, fg: [u8; 4]| {
            craft_wrap(out, &s, width, fg, false);
        };
        line(&mut out, "Crafter: You".to_string(), COL_FG);
        line(
            &mut out,
            match &r.skill_used {
                Some(s) => format!("Primary skill: {s}"),
                None => "Primary skill: none".to_string(),
            },
            COL_FG,
        );
        if let Some(d) = r.difficulty {
            line(&mut out, format!("Difficulty: {d}"), COL_FG);
        }
        if !r.nested {
            if let Some(t) = r.time_seconds {
                line(
                    &mut out,
                    format!("Time to complete: {}", fmt_craft_duration(t)),
                    COL_FG,
                );
            }
        }
        let dark = if r.flags.iter().any(|f| f == "BLIND_EASY") {
            "Easy"
        } else if r.flags.iter().any(|f| f == "BLIND_HARD") {
            "Hard"
        } else {
            "Impossible"
        };
        line(&mut out, format!("Craftable in the dark?  {dark}"), COL_FG);
        line(&mut out, format!("Nearby: {}", have(&r.result)), COL_FG);
        if !r.qualities.is_empty() || !r.tools.is_empty() {
            out.push(("Tools required:".to_string(), COL_FG, true));
            for (qid, qname, lvl) in &r.qualities {
                let avail = view.craft_qualities.get(qid).copied().unwrap_or(0);
                let fg = if avail >= *lvl { COL_FG } else { COL_DIM };
                line(
                    &mut out,
                    format!("> tool with {qname} of {lvl} or more (have {avail})"),
                    fg,
                );
            }
            for group in &r.tools {
                let alts: Vec<String> = group
                    .iter()
                    .map(|(_, name, n)| {
                        if *n > 0 {
                            format!("{name} ({n} charges)")
                        } else {
                            name.clone()
                        }
                    })
                    .collect();
                let have_max = group.iter().map(|(id, _, _)| have(id)).max().unwrap_or(0);
                let ok = group.iter().any(|(id, _, _)| have(id) >= 1);
                line(
                    &mut out,
                    format!("> {} (have {have_max})", alts.join(" OR ")),
                    if ok { COL_FG } else { COL_DIM },
                );
            }
        }
        if !r.components.is_empty() {
            out.push(("Components required:".to_string(), COL_FG, true));
            for group in &r.components {
                let alts: Vec<String> = group
                    .iter()
                    .map(|(id, name, n)| format!("{n} {name} (have {})", have(id)))
                    .collect();
                let ok = group
                    .iter()
                    .any(|(id, _, n)| (have(id) as i64) >= (*n).max(1));
                line(
                    &mut out,
                    format!("> {}", alts.join(" OR ")),
                    if ok { COL_FG } else { COL_DIM },
                );
            }
        }
        out.push((String::new(), COL_FG, false));
        out.push(("Recipe Result".to_string(), COL_ACCENT, true));
        line(&mut out, format!("Result: {}", r.result_name), COL_FG);
        line(&mut out, "Origin: 'Dark Days Ahead'".to_string(), COL_DIM);
        if !r.description.is_empty() {
            for para in r.description.split('\n') {
                if !para.trim().is_empty() {
                    craft_wrap(&mut out, para, width, COL_FG, false);
                }
            }
        }
        if !r.materials.is_empty() {
            line(&mut out, format!("Material: {}", r.materials.join(", ")), COL_FG);
        }
        if let Some(v) = r.volume_ml {
            line(&mut out, format!("Volume: {}", fmt_craft_volume(v)), COL_FG);
        }
        if let Some(w) = r.weight_g {
            line(&mut out, format!("Weight: {}", fmt_craft_weight(w)), COL_FG);
        }
        if let Some(l) = r.length_mm {
            line(&mut out, format!("Length: {}", fmt_craft_length(l)), COL_FG);
        }
        if let Some(c) = &r.item_category {
            line(&mut out, format!("Category: {c}"), COL_FG);
        }
        if let Some(p) = r.price_cents {
            let sign = if p < 0 { "-" } else { "" };
            line(
                &mut out,
                format!("Price: {sign}${}.{:02}", p.abs() / 100, p.abs() % 100),
                COL_FG,
            );
        }
        out
    }

    /// MessageLog (Lane M1): the reusable scrollable-text
    /// renderer. Full-frame panel (verdict at `publish`:
    /// messages.cpp's dialog is TERMY tall, spanning the
    /// width between the side panels); the world's messages
    /// print oldest-first, top-down, with the view anchored
    /// on the NEWEST page when `scroll_up` is 0 — CDDA's
    /// dialog likewise opens on the latest messages. Lines
    /// longer than the panel clip at the border (wrapping
    /// folded strings the way upstream's foldstring does is
    /// future work, named here).
    fn render_messages(&mut self, view: &UiView, layout: &Layout) {
        let page = self.text_page_rows();
        self.panel_frame(layout, "Message log");
        let g = &mut self.grid;
        let top = layout.list_top_row;
        let total = view.messages.len();
        if total == 0 {
            g.text(layout.list_left_col, top, "(no messages yet)", COL_DIM, COL_BG);
        }
        let max_up = total.saturating_sub(page);
        let up = self.scroll_up.min(max_up);
        let end = total - up;
        let start = end.saturating_sub(page);
        for (i, line) in view.messages[start..end].iter().enumerate() {
            let y = top + i;
            if y + 1 >= layout.rows {
                break;
            }
            g.text(layout.list_left_col, y, line, COL_FG, COL_BG);
        }
        if layout.rows >= 2 {
            let pos = if total == 0 {
                String::new()
            } else {
                format!("  [{end}/{total}]")
            };
            g.text(
                2,
                layout.rows - 2,
                &format!("k/j: scroll   PgUp/PgDn: page   Esc/q: back{pos}"),
                COL_DIM,
                COL_BG,
            );
        }
    }

    /// The Lane M1 selector renderer (Pickup / Drop /
    /// DropAdjacent): a full-frame list in the inventory's
    /// geometry, each row carrying its mark box — `[x]` when
    /// marked for the confirmed set, `[ ]` otherwise (CDDA's
    /// PICKUP context marks rows before confirming). The
    /// cursor row highlights as in every other list.
    fn render_selector(
        &mut self,
        layout: &Layout,
        title: &str,
        rows: &[(String, u16)],
        empty_text: &str,
    ) {
        self.sync_marks(rows.len());
        let marks: Vec<bool> = (0..rows.len()).map(|i| self.is_marked(i)).collect();
        self.panel_frame(layout, title);
        let g = &mut self.grid;
        let top = layout.list_top_row;
        if rows.is_empty() {
            g.text(layout.list_left_col, top, empty_text, COL_DIM, COL_BG);
        }
        for (i, (name, count)) in rows.iter().enumerate() {
            let y = top + i;
            if y + 1 >= layout.rows {
                break;
            }
            let selected = i == self.cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, layout.cols - 2, 1, COL_HILITE_BG);
            }
            let marker = if selected { ">" } else { " " };
            let letter = (b'a' + (i % 26) as u8) as char;
            let mark = if marks[i] { "[x]" } else { "[ ]" };
            let mut line = format!("{marker} {letter}) {mark} {name}");
            if *count > 1 {
                line.push_str(&format!(" × {count}"));
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(layout.list_left_col, y, &line, fg, bg);
        }
        if layout.rows >= 2 {
            g.text(
                2,
                layout.rows - 2,
                "j/k: move   Space/Right: mark   Enter: confirm   Esc/q: cancel",
                COL_DIM,
                COL_BG,
            );
        }
    }

    /// LookAround, mirroring CDDA 0.I-1's `game::look_around`
    /// (game.cpp): NOT a full-screen panel. CDDA opens `w_info`
    /// as a sidebar-sized window — `panel_width` wide at
    /// `TERMX - panel_width`, full height — over the map, which
    /// stays drawn underneath, with the look cursor drawn on
    /// the terrain itself. Here: clear transparent (COL_CLEAR,
    /// like render_gameplay), paint ONLY the sidebar panel at /
    /// right of `layout.sidebar_col`, border it, center
    /// "< Look around >" on its top border row (CDDA:
    /// center_print on row 0, green inner text), and print the
    /// tile-info lines (pre_print_all_tile_info, first_line=1
    /// in CDDA) inside the panel, wrapped to the panel's inner
    /// width so nothing spills into the terrain area. CDDA has
    /// no "Cursor: (x, y, z)" heading — the cursor position is
    /// conveyed by the cursor on the map — so none is printed.
    /// (Known divergence: this sim has no channel to draw the
    /// cursor on the engine's 3D terrain yet; the UiFrame
    /// protocol carries no look-cursor position.)
    fn render_look(&mut self, view: &UiView, layout: &Layout) {
        self.render_sidebar_panel(&view.look_lines, "< Look around >", layout);
    }

    /// Examine (Lane M1), mirroring LookAround's geometry:
    /// a sidebar info panel over the still-visible terrain.
    /// Named divergence from 0.I-1, recorded per the plan:
    /// upstream `game::examine` (game.cpp) resolves the tile
    /// through iexamine actor functions whose generic output
    /// is message-log lines (`iexamine::none`: "That is a
    /// %s.") and actor-specific popups/menus, and some actors
    /// consume moves. The sim has no iexamine actors; its
    /// panel instead describes the tile (terrain / furniture
    /// / trap / items / fields / creature, the same lines the
    /// world builds for LookAround plus the creature) and
    /// examining never consumes a turn.
    fn render_examine(&mut self, view: &UiView, layout: &Layout) {
        self.render_sidebar_panel(&view.examine_lines, "< Examine >", layout);
    }

    /// The shared sidebar info panel (LookAround + Examine):
    /// transparent terrain area, panel at/right of the sidebar
    /// column, title centered on the panel's top border row,
    /// content lines wrapped inside the panel from row 1,
    /// hints in the panel's bottom rows.
    fn render_sidebar_panel(&mut self, lines: &[String], title: &str, layout: &Layout) {
        let g = &mut self.grid;
        g.clear(COL_CLEAR);
        let sb = layout.sidebar_col;
        if sb >= layout.cols || layout.cols - sb < 4 || layout.rows < 4 {
            return;
        }
        let w = layout.cols - sb;
        // Panel background + border (the terrain area left of
        // sb stays unpainted, alpha 0, so the engine's terrain
        // mask shows the 3D world through it).
        g.fill_bg(sb, 0, w, layout.rows, COL_BG);
        g.border(sb, 0, w, layout.rows, COL_FG, COL_BG);
        // Title centered on the panel's top border row.
        let tx = sb + w.saturating_sub(title.len()) / 2;
        g.text(tx, 0, title, COL_GREEN, COL_BG);
        // Tile-info lines inside the panel, from row 1 (CDDA's
        // first_line), wrapped at the inner width (text starts
        // at sb+2, right border at sb+w-1). Bottom rows are
        // reserved for the hints, as in CDDA (hints at
        // getmaxy-4..-2), so content stops above them.
        let inner_w = w.saturating_sub(3).max(1);
        let last_content_row = layout.rows.saturating_sub(4);
        let mut row = 1usize;
        'lines: for line in lines {
            let mut rest = line.as_str();
            loop {
                if row > last_content_row {
                    break 'lines;
                }
                if rest.chars().count() <= inner_w {
                    g.text(sb + 2, row, rest, COL_FG, COL_BG);
                    row += 1;
                    break;
                }
                // Wrap on the last word boundary inside the
                // inner width; hard-break if there is none.
                let head: String = rest.chars().take(inner_w).collect();
                let mut cut = inner_w;
                if let Some(sp) = head.rfind(' ') {
                    if sp > 0 {
                        cut = head[..sp].chars().count();
                    }
                }
                let head: String = rest.chars().take(cut).collect();
                g.text(sb + 2, row, &head, COL_FG, COL_BG);
                row += 1;
                let byte_idx = rest
                    .char_indices()
                    .nth(cut)
                    .map(|(i, _)| i)
                    .unwrap_or(rest.len());
                rest = rest[byte_idx..].trim_start();
                if rest.is_empty() {
                    break;
                }
            }
        }
        // Footer hint inside the panel's bottom area (CDDA
        // places its look hints at the bottom rows of w_info) —
        // never a full-width line across the screen.
        let hint = "Esc/q: back";
        if hint.len() <= inner_w {
            g.text(sb + 2, layout.rows - 2, hint, COL_DIM, COL_BG);
        }
    }

    fn render_menu(&mut self, view: &UiView, layout: &Layout) {
        let g = &mut self.grid;
        g.clear(COL_BG);
        let (bx, by, bw, bh) = menu_box(layout);
        g.border(bx, by, bw, bh, COL_ACCENT, COL_BG);
        g.text_bold(bx + 2, by + 1, "CATACLYSM: DARK DAYS AHEAD", COL_ACCENT, COL_BG);
        g.text(bx + 2, by + 2, &format!("sim-server — {}", view.scene_name), COL_DIM, COL_BG);
        for (i, entry) in MENU_ENTRIES.iter().enumerate() {
            let y = by + 4 + i;
            let selected = i == self.cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(bx + 1, y, bw - 2, 1, COL_HILITE_BG);
            }
            let marker = if selected { ">" } else { " " };
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(bx + 2, y, &format!("{marker} {entry}"), fg, bg);
        }
        g.text(bx + 2, by + bh - 2, "Entries are display-only in the sim.", COL_DIM, COL_BG);
    }
}

/// The main menu's centered box (synthetic: centered half-size
/// panel). Returns (x, y, w, h) in cells.
fn menu_box(layout: &Layout) -> (usize, usize, usize, usize) {
    let bw = (layout.cols / 2).max(10);
    let bh = (layout.rows / 2).max(10);
    (
        (layout.cols - bw) / 2,
        (layout.rows - bh) / 2,
        bw.min(layout.cols),
        bh.min(layout.rows),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_font_hash_is_pinned() {
        // §3.3: UI goldens pin the bundled font file's hash. If
        // this fails, the font file changed — update FONT_FNV1A
        // and the recorded SHA-256 in the module docs together,
        // and expect golden churn.
        assert_eq!(fnv1a(FONT_BYTES), FONT_FNV1A, "bundled font bytes changed");
    }

    #[test]
    fn font_metrics_are_monospace_cells() {
        let f = FontSet::bundled();
        assert!(f.cell_w >= 4 && f.cell_w <= 32, "cell_w {}", f.cell_w);
        assert!(f.cell_h >= 8 && f.cell_h <= 40, "cell_h {}", f.cell_h);
        // Monospace: every printable ASCII glyph shares the
        // advance the cell width was derived from.
        let scaled = f.font.as_scaled(f.scale);
        for ch in ['i', 'W', '█', '─'] {
            let adv = scaled.h_advance(scaled.glyph_id(ch));
            assert!((adv - f.cell_w as f32).abs() <= 1.0, "{ch} advance {adv}");
        }
    }
}
