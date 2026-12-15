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
//! MessageLog (`P`), Pickup (`g`), Drop (`d`),
//! DropAdjacent (`D`) — geometry verdicts per state are
//! recorded at `publish`'s terrain-rect rule. MessageLog is
//! the first consumer of the reusable scrollable-text path
//! (`scroll_up` + `render_messages`); Pickup/Drop are
//! selector menus whose Enter confirmation is executed by
//! the WORLD (rules.rs `confirm_selector`) — this state
//! machine only tracks cursor + marks.
//!
//! Lane P5 (2026-12-01, parity map §2.5/§2.7, decision
//! D3=A): the M1 `Examine` state is RETIRED — examine is
//! CDDA's model now, a MapInput action in rules.rs (target
//! set from `examine_action`, auto-select, log-line
//! outcomes), not a panel. In its place this machine gains
//! `ExtendedDesc`: CDDA's extended-description screen,
//! opened with `e` from LookAround (the LOOK context's
//! EXTENDED_DESCRIPTION action), tabbed
//! [c] Creature / [f] Furniture / [t] Terrain /
//! [v] Vehicle/Appliance, closed back into LookAround.

use std::collections::HashMap;
use std::path::PathBuf;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use proto::{
    HudLogEntryT, HudLogSegmentT, HudViewT, MenuDetailT, MenuGroupT, MenuLineT, MenuRowKind,
    MenuRowT, MenuViewT, MsgCategory, MsgSegKind, UiFrameT, UiMode, VideoRequestKind, VideoResolutionT,
    VideoSettingsRequestT, VideoStateT, WindowMode,
};
use ui_share::frame::frame_notification;
use ui_share::store::{DirtyRect, StoreError, UiShmStore};
use ui_share::synthetic::synthetic_terrain_rect;
use ui_share::TerrainRect;

pub use ui_share::input::{
    KEY_BACKSPACE, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESCAPE, KEY_F1, KEY_HOME, KEY_KEYPAD_0,
    KEY_KEYPAD_DIVIDE, KEY_KEYPAD_MULTIPLY, KEY_LEFT,
    KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_TAB, KEY_UP,
};

/// Numpad direction for a KEYPAD_* code (the engine
/// forwards numpad keys distinct from main-row digits):
/// the eight directions around KEYPAD_5 (centre = no
/// direction). Shared by LookAround and Targeting; the
/// gameplay map path mirrors it in rules.rs.
fn keypad_dir(key_code: i32) -> Option<(i32, i32)> {
    Some(match key_code - KEY_KEYPAD_0 {
        1 => (-1, 1),
        2 => (0, 1),
        3 => (1, 1),
        4 => (-1, 0),
        6 => (1, 0),
        7 => (-1, -1),
        8 => (0, -1),
        9 => (1, -1),
        _ => return None,
    })
}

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
// Lane P6: the CDDA message-type / menu colours
// (msgtype_to_color in 0.I-1 output.cpp; the main menu's
// c_light_cyan / c_light_blue / c_yellow accents). The sim
// palette is an approximation of the curses palette, as
// with the colours above.
pub const COL_WHITE: [u8; 4] = [235, 235, 235, 255];
pub const COL_LIGHT_GRAY: [u8; 4] = [200, 200, 200, 255];
pub const COL_LIGHT_GREEN: [u8; 4] = [140, 255, 140, 255];
pub const COL_LIGHT_RED: [u8; 4] = [255, 120, 120, 255];
pub const COL_YELLOW: [u8; 4] = [255, 235, 130, 255];
pub const COL_PINK: [u8; 4] = [255, 140, 200, 255];
pub const COL_LIGHT_BLUE: [u8; 4] = [140, 200, 255, 255];
pub const COL_BLUE: [u8; 4] = [90, 120, 255, 255];
pub const COL_LIGHT_CYAN: [u8; 4] = [140, 255, 255, 255];
pub const COL_CYAN: [u8; 4] = [60, 200, 200, 255];
pub const COL_BROWN: [u8; 4] = [170, 120, 60, 255];

/// Message classes (Lane P6): CDDA's `game_message_type`
/// (0.I-1 messages.h), the subset the sim's log call sites
/// can honestly carry. The world stamps each log record
/// with one; the log dialog and (later, P2) the sidebar
/// colour lines by it, exactly `msgtype_to_color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgClass {
    Neutral,
    Good,
    Bad,
    Mixed,
    Warning,
    Info,
    Debug,
    Critical,
    Headshot,
    Grazing,
}

impl MsgClass {
    /// The fresh-message colour (msgtype_to_color's
    /// non-old column): good = light green, bad = light
    /// red, mixed/headshot = pink, warning/critical =
    /// yellow, info/grazing = light blue, neutral/debug =
    /// white.
    pub fn color(&self) -> [u8; 4] {
        match self {
            MsgClass::Good => COL_LIGHT_GREEN,
            MsgClass::Bad => COL_LIGHT_RED,
            MsgClass::Mixed | MsgClass::Headshot => COL_PINK,
            MsgClass::Warning | MsgClass::Critical => COL_YELLOW,
            MsgClass::Info | MsgClass::Grazing => COL_LIGHT_BLUE,
            MsgClass::Neutral | MsgClass::Debug => COL_WHITE,
        }
    }

    /// CDDA's filter type names (msg_type_and_names): the
    /// `type:` prefix of a message-log filter string.
    pub fn from_filter_name(name: &str) -> Option<MsgClass> {
        match name {
            "good" => Some(MsgClass::Good),
            "bad" => Some(MsgClass::Bad),
            "mixed" => Some(MsgClass::Mixed),
            "warning" => Some(MsgClass::Warning),
            "info" => Some(MsgClass::Info),
            "neutral" => Some(MsgClass::Neutral),
            "debug" => Some(MsgClass::Debug),
            "headshot" => Some(MsgClass::Headshot),
            "critical" => Some(MsgClass::Critical),
            "grazing" => Some(MsgClass::Grazing),
            _ => None,
        }
    }
}

/// One coloured span of a message-log entry (HUD
/// redesign, mockup 03 BG3 combat log): the sim marks
/// actor/target/number/item spans when it logs the
/// event, so the Modern HUD's inline highlighting is
/// data-driven — the engine never parses message text
/// to guess what to colour. Segments concatenate to
/// the entry's plain text exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSegment {
    pub text: String,
    pub kind: MsgSegKind,
}

impl LogSegment {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: MsgSegKind::Plain,
        }
    }
    pub fn new(text: impl Into<String>, kind: MsgSegKind) -> Self {
        Self {
            text: text.into(),
            kind,
        }
    }
}

/// One message-log record as the renderer sees it (plain
/// data, world-assembled like the rest of UiView): the
/// game-time-of-day stamp, the class, the bare text, and
/// the repeat count (CDDA's coalescing — the renderer
/// appends " x N" the way `get_with_count` does).
/// `category`/`combat`/`segments` are the HUD redesign's
/// structured form (mockup 03); Classic renders `text`.
#[derive(Debug, Clone)]
pub struct UiMessage {
    pub time: String,
    pub class: MsgClass,
    pub text: String,
    pub count: u32,
    pub category: MsgCategory,
    pub combat: bool,
    pub segments: Vec<LogSegment>,
}

impl UiMessage {
    /// The displayed line: text plus the repeat suffix
    /// when the message repeated (0.I-1 get_with_count:
    /// `"%s x %d"`).
    pub fn with_count(&self) -> String {
        if self.count <= 1 {
            self.text.clone()
        } else {
            format!("{} x {}", self.text, self.count)
        }
    }
}

/// One folded display line of the message-log dialog
/// (Lane P6): the timestamp column text (Some only on a
/// same-time group's LAST line — messages.cpp's
/// new_bottom print loop stamps the time where the group
/// ends), the grouping bracket for the lines above it,
/// and the folded text cells.
struct LogLine {
    time: Option<String>,
    bracket: char,
    cells: Vec<(char, [u8; 4])>,
}

/// CDDA colour names as they appear in `<color_...>` tags
/// (title art, MOTD, credits, filter help), mapped onto
/// the sim palette.
fn tag_color(name: &str) -> Option<[u8; 4]> {
    Some(match name {
        "white" => COL_WHITE,
        "light_gray" | "light_grey" => COL_LIGHT_GRAY,
        "dark_gray" | "dark_grey" => COL_DIM,
        "red" => COL_RED,
        "light_red" => COL_LIGHT_RED,
        "green" => COL_GREEN,
        "light_green" => COL_LIGHT_GREEN,
        "blue" => COL_BLUE,
        "light_blue" => COL_LIGHT_BLUE,
        "cyan" => COL_CYAN,
        "light_cyan" => COL_LIGHT_CYAN,
        "yellow" => COL_YELLOW,
        "brown" => COL_BROWN,
        "magenta" | "pink" | "light_magenta" => COL_PINK,
        _ => return None,
    })
}

/// CDDA colour name -> sim palette (overmap oter colours,
/// slice 4); unknown names fall back to the foreground.
pub fn cdda_color(name: &str) -> [u8; 4] {
    tag_color(name).unwrap_or(COL_FG)
}

/// Parse CDDA `<color_...>` markup into per-char coloured
/// cells: `<color_x>` pushes a colour, `</color>` pops
/// back to the enclosing one (or `base`); other tags are
/// dropped, as the game's colour parser drops markup it
/// doesn't render.
pub fn tagged_cells(text: &str, base: [u8; 4]) -> Vec<(char, [u8; 4])> {
    let mut out: Vec<(char, [u8; 4])> = Vec::new();
    let mut stack: Vec<[u8; 4]> = Vec::new();
    let cur = |stack: &Vec<[u8; 4]>| *stack.last().unwrap_or(&base);
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '<' {
            out.push((ch, cur(&stack)));
            continue;
        }
        let mut tag = String::new();
        let mut closed = false;
        for c in chars.by_ref() {
            if c == '>' {
                closed = true;
                break;
            }
            tag.push(c);
        }
        if !closed {
            // Unterminated '<': literal text, not markup.
            out.push(('<', cur(&stack)));
            for c in tag.chars() {
                out.push((c, cur(&stack)));
            }
            continue;
        }
        if let Some(name) = tag.strip_prefix("color_") {
            stack.push(tag_color(name).unwrap_or_else(|| cur(&stack)));
        } else if tag == "/color" {
            stack.pop();
        }
    }
    out
}

/// Word-fold coloured cells at `width` (the renderer's
/// foldstring): breaks at the last space that fits,
/// hard-breaks a longer word, '\n' forces a break, and
/// runs of spaces survive (the credits' column layout
/// depends on them).
pub fn fold_cells(
    cells: &[(char, [u8; 4])],
    width: usize,
) -> Vec<Vec<(char, [u8; 4])>> {
    let width = width.max(1);
    let mut lines: Vec<Vec<(char, [u8; 4])>> = Vec::new();
    let mut cur: Vec<(char, [u8; 4])> = Vec::new();
    let mut last_space: Option<usize> = None;
    for &(ch, col) in cells {
        if ch == '\n' {
            lines.push(std::mem::take(&mut cur));
            last_space = None;
            continue;
        }
        if cur.len() >= width {
            match last_space {
                Some(sp) if sp > 0 => {
                    let rest = cur.split_off(sp + 1);
                    lines.push(std::mem::take(&mut cur));
                    last_space = rest
                        .iter()
                        .rposition(|&(c, _)| c == ' ')
                        .map(|p| p);
                    cur = rest;
                }
                _ => {
                    lines.push(std::mem::take(&mut cur));
                    last_space = None;
                }
            }
        }
        if ch == ' ' {
            last_space = Some(cur.len());
        }
        cur.push((ch, col));
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The message-log filter help text (messages.cpp's
/// filter_help_text, debug type omitted as upstream omits
/// it outside debug mode): light-gray prose, the type list
/// in each type's own colour, white examples. Returned as
/// tagged cells on the light-gray base.
fn filter_help_cells() -> Vec<(char, [u8; 4])> {
    let types = [
        ("light_green", "good"),
        ("light_red", "bad"),
        ("magenta", "mixed"),
        ("yellow", "warning"),
        ("light_blue", "info"),
        ("white", "neutral"),
        ("magenta", "headshot"),
        ("yellow", "critical"),
        ("light_blue", "grazing"),
    ];
    let mut type_text = String::new();
    for (i, (color, name)) in types.iter().enumerate() {
        if i > 0 {
            type_text.push_str(", ");
        }
        type_text.push_str(&format!("<color_{color}>{name}</color>"));
    }
    type_text.push('.');
    let text = format!(
        "The default is to search the entire message log.  Use message-types as prefixes \
         followed by (:) to filter more specific.\nValid message-type values are: {type_text}\n\n\
         <color_white>Examples:</color>\n  <color_light_green>good</color><color_white>:mutation\n  \
         :you pick up: 1</color>\n  <color_light_red>bad</color><color_white>:</color>\n"
    );
    tagged_cells(&text, COL_LIGHT_GRAY)
}

/// Draw coloured cells into the grid at (x, y).
fn draw_cells(
    g: &mut CellGrid,
    x: usize,
    y: usize,
    cells: &[(char, [u8; 4])],
    bg: [u8; 4],
) {
    for (i, &(ch, fg)) in cells.iter().enumerate() {
        g.put(x + i, y, ch, fg, bg);
    }
}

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
    /// Recipe category / subcategory ids (slice 3: the
    /// Modern list groups by these under collapsible
    /// headings; Classic's tabs already key off them in
    /// the index lists).
    pub category: Option<String>,
    pub subcategory: Option<String>,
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
    /// Slice 2b: the result item's Classic property lines
    /// (undamaged), for compare-from-crafting.
    pub props: Vec<String>,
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
                category: r.category.clone(),
                subcategory: r.subcategory.clone(),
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
                props: result_def
                    .map(|d| reg.item_property_lines(d, 0))
                    .unwrap_or_default(),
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

/// Which family an unmet crafting requirement belongs
/// to (Joey 2026-12-08: the requirements menu groups
/// Skills / Materials / Tools; darkness is its own kind
/// so it is never mislabelled as a tool).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftMissingKind {
    Skill,
    Material,
    Tool,
    Light,
}

impl CraftMissingKind {
    /// The requirements-menu group heading.
    pub fn group_label(&self) -> &'static str {
        match self {
            CraftMissingKind::Skill => "SKILLS",
            CraftMissingKind::Material => "MATERIALS",
            CraftMissingKind::Tool => "TOOLS",
            CraftMissingKind::Light => "LIGHT",
        }
    }

    fn to_proto(&self) -> proto::CraftRequirementKind {
        match self {
            CraftMissingKind::Skill => proto::CraftRequirementKind::Skill,
            CraftMissingKind::Material => proto::CraftRequirementKind::Material,
            CraftMissingKind::Tool => proto::CraftRequirementKind::Tool,
            CraftMissingKind::Light => proto::CraftRequirementKind::Light,
        }
    }
}

/// One unmet requirement, structured for the requirements
/// menu and the wire: kind, label, have/need counts, and
/// the display text (alternatives with have-counts, as
/// the detail pane prints them). For an alternative group
/// the have/need pair is the closest alternative's (the
/// one with the most on hand); the label/text carry every
/// alternative, so nothing is hidden by the pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftMissingEntry {
    pub kind: CraftMissingKind,
    pub label: String,
    pub have: i64,
    pub need: i64,
    pub text: String,
}

/// The sim's requirements verdict for one recipe — the
/// ONE structure the Craft button state, the requirements
/// menu, and the wire payload all render from (Joey
/// 2026-12-08: "just send over the wire requirements met
/// or not"). `to_proto` is the wire form; the engine
/// document builder consumes that same form, so a peer
/// with no sim state renders identically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftVerdictView {
    pub recipe_id: String,
    pub recipe_name: String,
    pub met: bool,
    pub verdict: String,
    pub missing: Vec<CraftMissingEntry>,
    pub requirements_open: bool,
}

impl CraftVerdictView {
    pub fn to_proto(&self) -> proto::CraftRequirementsViewT {
        // Generated types are #[non_exhaustive] outside the
        // proto crate: Default + field assignment.
        let mut out = proto::CraftRequirementsViewT::default();
        out.recipe_id = Some(self.recipe_id.clone());
        out.recipe_name = Some(self.recipe_name.clone());
        out.met = self.met;
        out.verdict = Some(self.verdict.clone());
        out.missing = Some(
            self.missing
                .iter()
                .map(|m| {
                    let mut e = proto::CraftRequirementMissingT::default();
                    e.kind = m.kind.to_proto();
                    e.label = Some(m.label.clone());
                    e.have = m.have.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                    e.need = m.need.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                    e.text = Some(m.text.clone());
                    e
                })
                .collect(),
        );
        out.requirements_open = self.requirements_open;
        out
    }
}

/// One requirement group of a recipe, evaluated against
/// the crafting inventory (slice 3): display text in the
/// Classic detail pane's shape (alternatives with
/// have-counts) and whether the group is satisfied.
#[derive(Debug, Clone)]
pub struct CraftRequirement {
    pub text: String,
    pub ok: bool,
}

/// A recipe's full requirement evaluation (slice 3): the
/// ONE evaluation the Classic verdict, the Modern detail
/// pane / Craft button, and the execution path
/// (`confirm_craft` in rules.rs) all read, so what the
/// menu shows enabled is exactly what execution accepts.
///
/// Components are allocated CUMULATIVELY: each group
/// takes the first alternative the remaining on-hand
/// count covers, and deducts it before the next group
/// is judged — two groups needing the same item cannot
/// both pass on one unit (the pre-slice-3 availability
/// check judged groups independently; the verdict only
/// changes for such overlapping recipes, toward the
/// truth execution would have enforced anyway). The
/// have-counts in the texts are the allocation-time
/// counts for the same reason. Tools are presence-based
/// (the sim has no charge model — charge counts display
/// but are not enforced, the P4 named simplification);
/// qualities need the best available level to meet the
/// requirement. Darkness refuses unless the recipe is
/// BLIND_EASY. Skill IS checked (Joey 2026-12-08, the
/// skill model): the recipe corpus carries only
/// `skill_used` + `difficulty` (no `skills_required` in
/// defs), so the requirement is the player's level in
/// `skill_used` meeting `difficulty` (absent difficulty
/// = 0, met at the baseline level 0). No failure rolls,
/// no XP, no learning — named follow-ups.
#[derive(Debug, Clone)]
pub struct CraftRequirements {
    pub skills: Vec<CraftRequirement>,
    pub components: Vec<CraftRequirement>,
    pub tools: Vec<CraftRequirement>,
    /// Structured unmet entries for the requirements menu
    /// and the wire verdict (grouped Skills / Materials /
    /// Tools / Light by `kind`).
    pub missing_entries: Vec<CraftMissingEntry>,
    /// Human names of everything missing, for the
    /// refusal message and the disabled-button reason.
    pub missing: Vec<String>,
    pub skills_ok: bool,
    pub components_ok: bool,
    pub tools_ok: bool,
    pub too_dark: bool,
    pub can_craft: bool,
    /// CDDA's can-craft indicator, as text.
    pub verdict: String,
}

pub fn craft_requirements(r: &CraftRecipe, view: &UiView) -> CraftRequirements {
    craft_requirements_batch(r, view, 1)
}

/// Batch-scaled requirements (slice 2, CRA-08): component
/// counts multiply by `batch`; tools/qualities/skill/light
/// do not (CDDA availability is evaluated per batch size
/// the same way — crafting_gui.cpp builds one availability
/// per batch line 1..=50). Time scaling is the caller's:
/// LINEAR, declared — CDDA's batch_time discount
/// (recipe.cpp `batch_time`, logistic over
/// `batch_time_factors`) cannot run because the P1 recipe
/// record carries no batch_time_factors (defs.rs Recipe),
/// so no discount is invented.
pub fn craft_requirements_batch(
    r: &CraftRecipe,
    view: &UiView,
    batch: usize,
) -> CraftRequirements {
    let batch = batch.max(1) as i64;
    let mut working = view.craft_have.clone();
    let have = |working: &HashMap<String, u32>, id: &str| {
        working.get(id).copied().unwrap_or(0) as i64
    };
    let mut missing: Vec<String> = Vec::new();
    let mut missing_entries: Vec<CraftMissingEntry> = Vec::new();
    // Skill (the skill model, Joey 2026-12-08): defs carry
    // only `skill_used` + `difficulty`, so the requirement
    // is level >= difficulty (absent difficulty = 0).
    let mut skills: Vec<CraftRequirement> = Vec::new();
    if let Some(skill) = &r.skill_used {
        let need = r.difficulty.unwrap_or(0).max(0) as i64;
        let level = view.craft_skills.get(skill).copied().unwrap_or(0) as i64;
        let ok = level >= need;
        let text = format!("{skill} {level} / {need} required");
        if !ok {
            missing.push(format!("{skill} skill {level} / {need} required"));
            missing_entries.push(CraftMissingEntry {
                kind: CraftMissingKind::Skill,
                label: skill.clone(),
                have: level,
                need,
                text: text.clone(),
            });
        }
        skills.push(CraftRequirement { text, ok });
    }
    let skills_ok = skills.iter().all(|s| s.ok);
    let mut components: Vec<CraftRequirement> = Vec::new();
    for group in &r.components {
        let alts: Vec<String> = group
            .iter()
            .map(|(id, name, n)| {
                format!("{} {name} (have {})", (*n).max(1) * batch, have(&working, id))
            })
            .collect();
        let chosen = group
            .iter()
            .find(|(id, _, n)| have(&working, id) >= (*n).max(1) * batch)
            .cloned();
        let ok = chosen.is_some();
        if let Some((id, _, n)) = chosen {
            let entry = working.entry(id).or_default();
            *entry = entry.saturating_sub((n.max(1) * batch) as u32);
        } else {
            let label = group
                .iter()
                .map(|(_, name, n)| format!("{} {name}", (*n).max(1) * batch))
                .collect::<Vec<_>>()
                .join(" or ");
            missing.push(label.clone());
            // Closest alternative (most on hand) carries the
            // have/need pair; label/text carry every option.
            let (have_best, need_best) = group
                .iter()
                .map(|(id, _, n)| (have(&working, id), (*n).max(1) * batch))
                .max_by_key(|(h, _)| *h)
                .unwrap_or((0, 1));
            missing_entries.push(CraftMissingEntry {
                kind: CraftMissingKind::Material,
                label,
                have: have_best,
                need: need_best,
                text: alts.join(" OR "),
            });
        }
        components.push(CraftRequirement {
            text: alts.join(" OR "),
            ok,
        });
    }
    let components_ok = components.iter().all(|c| c.ok);
    let mut tools: Vec<CraftRequirement> = Vec::new();
    for (qid, qname, lvl) in &r.qualities {
        let avail = view.craft_qualities.get(qid).copied().unwrap_or(0);
        let ok = avail >= *lvl;
        let text = format!("tool with {qname} of {lvl} or more (have {avail})");
        if !ok {
            missing.push(format!("tool with {qname} of {lvl} or more"));
            missing_entries.push(CraftMissingEntry {
                kind: CraftMissingKind::Tool,
                label: format!("tool with {qname} of {lvl} or more"),
                have: avail as i64,
                need: *lvl as i64,
                text: text.clone(),
            });
        }
        tools.push(CraftRequirement { text, ok });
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
        let have_max = group
            .iter()
            .map(|(id, _, _)| view.craft_have.get(id).copied().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let ok = group
            .iter()
            .any(|(id, _, _)| view.craft_have.get(id).copied().unwrap_or(0) >= 1);
        let text = format!("{} (have {have_max})", alts.join(" OR "));
        if !ok {
            let label = group
                .iter()
                .map(|(_, name, _)| name.clone())
                .collect::<Vec<_>>()
                .join(" or ");
            missing.push(label.clone());
            missing_entries.push(CraftMissingEntry {
                kind: CraftMissingKind::Tool,
                label,
                have: have_max as i64,
                need: 1,
                text: text.clone(),
            });
        }
        tools.push(CraftRequirement { text, ok });
    }
    let tools_ok = tools.iter().all(|t| t.ok);
    let too_dark = view.craft_too_dark && !r.flags.iter().any(|f| f == "BLIND_EASY");
    if too_dark {
        missing.push("light to craft by".to_string());
        missing_entries.push(CraftMissingEntry {
            kind: CraftMissingKind::Light,
            label: "light to craft by".to_string(),
            have: 0,
            need: 1,
            text: "light to craft by (have 0)".to_string(),
        });
    }
    // Verdict parts in components/tools/skill order (the
    // pre-skill-model wording is preserved when skill is
    // met: "missing components", "missing components and
    // tools", ...).
    let mut parts: Vec<&str> = Vec::new();
    if !components_ok {
        parts.push("components");
    }
    if !tools_ok {
        parts.push("tools");
    }
    if !skills_ok {
        parts.push("skill");
    }
    let verdict = if too_dark && parts.is_empty() {
        "too dark to craft".to_string()
    } else if parts.is_empty() {
        "craftable".to_string()
    } else {
        let joined = match parts.len() {
            1 => parts[0].to_string(),
            2 => format!("{} and {}", parts[0], parts[1]),
            _ => format!(
                "{} and {}",
                parts[..parts.len() - 1].join(", "),
                parts[parts.len() - 1]
            ),
        };
        format!("missing {joined}")
    };
    CraftRequirements {
        skills,
        components,
        tools,
        missing_entries,
        missing,
        skills_ok,
        components_ok,
        tools_ok,
        too_dark,
        can_craft: skills_ok && components_ok && tools_ok && !too_dark,
        verdict,
    }
}

/// Whether the recipe can be crafted from what's on hand
/// (requirements met and light enough — the execution
/// path's acceptance test).
fn craft_can_craft(r: &CraftRecipe, view: &UiView) -> bool {
    craft_requirements(r, view).can_craft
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
    // Skill levels shape the verdict tier too (the skill
    // model): raising a skill must rebuild the list.
    let mut sids: Vec<&String> = view.craft_skills.keys().collect();
    sids.sort();
    for id in sids {
        for b in id.bytes() {
            mix(&mut h, b as u64);
        }
        mix(&mut h, view.craft_skills[id] as u64);
    }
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

/// One Modern crafting list row (slice 3): everything
/// the row prints, resolved from the recipe + view.
#[derive(Debug, Clone)]
pub struct CraftRowView {
    /// Ordinal in the visible list (the cursor's range).
    pub ordinal: usize,
    pub recipe_id: String,
    pub name: String,
    pub skill_used: Option<String>,
    pub difficulty: Option<i32>,
    /// Formatted craft time; None for nested recipes
    /// (CDDA prints no time for them) and timeless ones.
    pub time_text: Option<String>,
    pub can_craft: bool,
    pub verdict: String,
    pub favorite: bool,
}

/// One line of the Modern crafting display model:
/// a collapsible section heading or a recipe row.
/// Collapsed sections' recipes leave the model (like
/// inventory's `SelRow`), so cursor, Enter and both
/// renderers agree on what is visible.
#[derive(Debug, Clone)]
pub enum CraftDisplayRow {
    Heading {
        /// Collapse key (`sec:{category}:{subcategory}`).
        key: String,
        label: String,
        collapsed: bool,
        /// Recipes in the section before collapse hides
        /// them (the collapsed heading's count).
        count: usize,
    },
    Recipe(CraftRowView),
}

/// The Modern detail pane's data (slice 3): the Classic
/// detail fields, structured, plus the requirement
/// evaluation the Craft button keys off. Every value is
/// real sim/defs data; fields the sim does not model
/// (failure chance, learned state) are absent here and
/// named as gaps by the renderers. Player skill level IS
/// modelled (Joey 2026-12-08) and rides in `skills` /
/// `verdict_view`.
#[derive(Debug, Clone)]
pub struct CraftDetailView {
    pub recipe_id: String,
    pub name: String,
    pub description: String,
    pub skill_used: Option<String>,
    pub difficulty: Option<i32>,
    pub time_text: Option<String>,
    /// Dark-crafting word (Easy / Hard / Impossible).
    pub dark_text: &'static str,
    /// Result units already on hand (carried + nearby).
    pub nearby: u32,
    pub verdict: String,
    pub can_craft: bool,
    pub favorite: bool,
    pub skills: Vec<CraftRequirement>,
    pub components: Vec<CraftRequirement>,
    pub tools: Vec<CraftRequirement>,
    pub missing: Vec<String>,
    /// The structured verdict (met/not + missing entries):
    /// the button state, requirements menu, and wire
    /// payload all render from this one evaluation.
    pub verdict_view: CraftVerdictView,
    pub materials: Vec<String>,
    pub volume_text: Option<String>,
    pub weight_text: Option<String>,
    pub length_text: Option<String>,
    pub category: Option<String>,
    pub price_text: Option<String>,
}

/// The Modern crafting screen's whole display model
/// (slice 3), built by `Ui::craft_display` for the
/// Blitz document and the grid fallback alike.
#[derive(Debug, Clone)]
pub struct CraftDisplay {
    pub tabs: Vec<CraftTab>,
    pub tab: usize,
    pub sub: usize,
    pub filter: String,
    pub editing: bool,
    /// Matches before collapse hides rows (tab/subtab/
    /// filter/can-craft applied): collapsing a section
    /// never changes the search count.
    pub match_count: usize,
    pub can_craft_only: bool,
    pub rows: Vec<CraftDisplayRow>,
    pub cursor: usize,
    pub selected: Option<CraftDetailView>,
    /// The Modern requirements menu is open over the
    /// crafting menu (an attempt with unmet requirements
    /// opened it). Modern only; Classic never sets it.
    pub requirements_open: bool,
    /// Why the list is empty, when it is.
    pub empty_message: Option<String>,
}

/// Main-menu entries (display-only in the sim).
/// The main menu's tabs (Lane P6): CDDA 0.I-1's
/// `main_menu_opts` order with each tab's hotkey char
/// (main_menu.cpp's vMenuItems markup: `<M|m>OTD`,
/// `<N|n>ew Game`, `Lo<a|A>d`, `<W|w>orld`,
/// `T<u|U>torial Game`, `Se<t|T>tings`, `H<e|E|?>lp`,
/// `<C|c>redits`, `<Q|q>uit`). The cursor IS the tab index
/// while in MainMenu.
pub const MENU_TABS: &[(&str, char)] = &[
    ("MOTD", 'm'),
    ("New Game", 'n'),
    ("Load", 'a'),
    ("World", 'w'),
    ("Tutorial Game", 'u'),
    ("Settings", 't'),
    ("Help", 'e'),
    ("Credits", 'c'),
    ("Quit", 'q'),
];

/// Tab indices into MENU_TABS.
pub const TAB_MOTD: usize = 0;
pub const TAB_NEW_GAME: usize = 1;
pub const TAB_LOAD: usize = 2;
pub const TAB_WORLD: usize = 3;
pub const TAB_TUTORIAL: usize = 4;
pub const TAB_SETTINGS: usize = 5;
pub const TAB_HELP: usize = 6;
pub const TAB_CREDITS: usize = 7;
pub const TAB_QUIT: usize = 8;

/// New Game sub-menu items (vNewGameSubItems, hotkey
/// markup stripped to the display text).
pub const NEW_GAME_ITEMS: &[&str] = &[
    "Custom Character",
    "Preset Character",
    "Random Character",
    "Play Now!  (Default Scenario)",
    "Play Now!",
];

/// New Game hints (vNewGameHints): each replaces the
/// bugs line, in yellow, while its sub-item is selected.
pub const NEW_GAME_HINTS: &[&str] = &[
    "Allows you to fully customize points pool, scenario, and character's profession, stats, traits, skills and other parameters.",
    "Select from one of previously created character templates.",
    "Creates random character, but lets you preview the generated character and the scenario and change character and/or scenario if needed.",
    "Puts you right in the game, randomly choosing character's traits, profession, skills and other parameters.  Scenario is fixed to Evacuee.",
    "Puts you right in the game, randomly choosing scenario and character's traits, profession, skills and other parameters.",
];

/// Settings sub-menu items (vSettingsSubItems).
pub const SETTINGS_ITEMS: &[&str] = &[
    "Options",
    "Keybindings",
    "Autopickup",
    "Safemode",
    "Colors",
    "ImGui Styles",
    "ImGui Demo Screen",
];

/// The version line (a literal in main_menu.cpp's
/// print_menu for the 0.I-1 release).
pub const MENU_VERSION: &str = "Version: 0.I-1 (Ito-1) Stable Release";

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

/// Menu redesign (plan
/// ~/workspace/your_files/menu-redesign-plan-2026-12-07.md):
/// which presentation a menu renders in. Classic is CDDA
/// 0.I-1 exactly — the parity oracle, never edited to match
/// Modern. Modern is the voxel frontend's redesigned
/// presentation of the same `UiView` data (search, detail
/// pane, applicable verbs only). Presentation only: the
/// state machine, the rules paths and the turn semantics
/// are identical in both styles, and the setting is sim-side
/// (the wire carries only the rendered grid, so no proto
/// change). Inventory is the first Modern menu; every other
/// state renders Classic until its own slice lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuStyle {
    Classic,
    Modern,
}

impl MenuStyle {
    pub fn name(self) -> &'static str {
        match self {
            MenuStyle::Classic => "Classic",
            MenuStyle::Modern => "Modern",
        }
    }
}

/// A menu that can carry a per-menu style override
/// (plan §3, D3 recommended): the three pilot menus.
/// Other states render Classic until their own slice
/// lands, so they have no override row yet — adding one
/// is a one-line change when a Modern renderer lands.
/// (Slice 4 adds Character's `UiState` and renderer;
/// its override now drives the effective style.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuId {
    Inventory,
    Crafting,
    Character,
}

impl MenuId {
    pub const ALL: [MenuId; 3] = [MenuId::Inventory, MenuId::Crafting, MenuId::Character];

    pub fn name(self) -> &'static str {
        match self {
            MenuId::Inventory => "Inventory",
            MenuId::Crafting => "Crafting",
            MenuId::Character => "Character",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Video options (plan ~/workspace/your_files/
/// video-options-plan-2026-12-14.md §2.1, slice 2): the sim's
/// holder copy of the engine's authoritative video state.
/// Seeded and corrected ONLY by the engine's `VideoState`
/// echo — a pick in Options queues a `VideoSettingsRequest`
/// and the rows keep showing the confirmed values until the
/// echo lands, so a clamped/rejected pick visibly corrects
/// itself instead of the row lying. `None` on the Ui (no
/// VideoState yet: fixture app, fork without the message)
/// renders the rows disabled, "not available in this
/// session", rather than invented values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoHolder {
    pub mode: WindowMode,
    /// Current/chosen resolution, physical pixels (the
    /// effective windowed size in Windowed, the actual
    /// exclusive size in Fullscreen, the stored choice in
    /// Borderless — see the schema's VideoState doc).
    pub resolution: (u32, u32),
    /// Highest refresh at `resolution`, millihertz; 0 =
    /// unknown. Shown in the row in Fullscreen (D3).
    pub refresh_millihertz: u32,
    /// Selectable resolutions in the engine's order
    /// (descending), each with its highest refresh. The
    /// current size is always present.
    pub resolutions: Vec<(u32, u32, u32)>,
    /// The monitor's native resolution (what Borderless
    /// covers; the disabled resolution row shows it).
    pub native_resolution: (u32, u32),
    /// Keep/revert confirm (slice 4, D7=A): an exclusive
    /// change is applied but unconfirmed; the engine
    /// auto-reverts when the countdown ends and has NOT
    /// persisted the pending mode. The Options screen
    /// shows Keep/Revert rows while this holds.
    pub pending_confirm: bool,
    /// Milliseconds before auto-revert at echo time (the
    /// engine re-echoes each whole second). 0 = none.
    pub confirm_remaining_ms: u32,
}

impl VideoHolder {
    /// Sanitise a wire VideoState into the holder: zero sizes
    /// are not sizes and drop out, the current size is forced
    /// into the list (the engine guarantees it; a foreign
    /// sender might not), and a missing native falls back to
    /// the current resolution.
    pub fn from_wire(state: &VideoStateT) -> VideoHolder {
        let size = |r: &Option<Box<VideoResolutionT>>| -> Option<(u32, u32, u32)> {
            let r = r.as_ref()?;
            (r.width > 0 && r.height > 0).then_some((r.width, r.height, r.refresh_millihertz))
        };
        let (resolution, refresh_millihertz) = match size(&state.resolution) {
            Some((w, h, refresh)) => ((w, h), refresh),
            None => ((1280, 720), 0),
        };
        let mut resolutions: Vec<(u32, u32, u32)> = state
            .resolutions
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter(|r| r.width > 0 && r.height > 0)
            .map(|r| (r.width, r.height, r.refresh_millihertz))
            .collect();
        resolutions.dedup_by(|a, b| (a.0, a.1) == (b.0, b.1));
        if !resolutions.iter().any(|&(w, h, _)| (w, h) == resolution) {
            resolutions.push((resolution.0, resolution.1, refresh_millihertz));
        }
        let native_resolution = size(&state.native_resolution)
            .map(|(w, h, _)| (w, h))
            .unwrap_or(resolution);
        VideoHolder {
            // FlatBuffers enums are open: an unknown future
            // mode reads as Windowed, never a panic.
            mode: match state.mode {
                WindowMode::Borderless => WindowMode::Borderless,
                WindowMode::Fullscreen => WindowMode::Fullscreen,
                _ => WindowMode::Windowed,
            },
            resolution,
            refresh_millihertz,
            resolutions,
            native_resolution,
            pending_confirm: state.pending_confirm,
            confirm_remaining_ms: if state.pending_confirm {
                state.confirm_remaining_ms
            } else {
                0
            },
        }
    }

    /// The keep/revert prompt line while a confirm is
    /// pending (slice 4): whole seconds, ceil, so it
    /// reads 15 for the first second and 1 for the last.
    /// Shared by the grid and the MenuView detail so
    /// Classic and Modern can never disagree.
    pub fn confirm_text(&self) -> Option<String> {
        self.pending_confirm.then(|| {
            format!(
                "Keep this display mode? Reverts in {} s",
                self.confirm_remaining_ms.div_ceil(1000)
            )
        })
    }

    /// The mode row's value text.
    pub fn mode_text(&self) -> &'static str {
        match self.mode {
            WindowMode::Borderless => "Borderless",
            WindowMode::Fullscreen => "Fullscreen",
            _ => "Windowed",
        }
    }

    /// The resolution row's value text: the chosen size
    /// (with the refresh in Fullscreen, D3), or the native
    /// size in Borderless, where the row is disabled (D2).
    pub fn resolution_text(&self) -> String {
        match self.mode {
            WindowMode::Borderless => format!(
                "native {}x{}",
                self.native_resolution.0, self.native_resolution.1
            ),
            WindowMode::Fullscreen if self.refresh_millihertz > 0 => format!(
                "{}x{} @ {} Hz",
                self.resolution.0,
                self.resolution.1,
                (self.refresh_millihertz + 500) / 1000
            ),
            _ => format!("{}x{}", self.resolution.0, self.resolution.1),
        }
    }

    /// The mode a cycle step picks (Windowed -> Borderless
    /// -> Fullscreen, wrapping; Left reverses).
    fn cycled_mode(&self, forward: bool) -> WindowMode {
        match (self.mode, forward) {
            (WindowMode::Windowed, true) => WindowMode::Borderless,
            (WindowMode::Borderless, true) => WindowMode::Fullscreen,
            (WindowMode::Fullscreen, true) => WindowMode::Windowed,
            (WindowMode::Windowed, false) => WindowMode::Fullscreen,
            (WindowMode::Fullscreen, false) => WindowMode::Borderless,
            (WindowMode::Borderless, false) => WindowMode::Windowed,
            // Unknown future mode (sanitised on ingest, so
            // unreachable in practice): cycle as Windowed.
            (_, true) => WindowMode::Borderless,
            (_, false) => WindowMode::Fullscreen,
        }
    }

    /// The resolution a cycle step picks: the next entry in
    /// the engine's descending list (Right/Enter steps down
    /// the list, Left steps up), wrapping. A current size
    /// missing from the list (foreign echo) steps to the
    /// first entry.
    fn cycled_resolution(&self, forward: bool) -> (u32, u32) {
        let n = self.resolutions.len();
        let at = self
            .resolutions
            .iter()
            .position(|&(w, h, _)| (w, h) == self.resolution);
        let next = match (at, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, _) => 0,
        };
        let (w, h, _) = self.resolutions[next];
        (w, h)
    }

    /// Build the request a pick sends: both fields always
    /// (a mode cycle carries the current resolution, a
    /// resolution cycle the current mode). The refresh is
    /// the engine's to decide (D3) — 0 in a request.
    fn request(&self, mode: WindowMode, resolution: (u32, u32)) -> VideoSettingsRequestT {
        let mut req = VideoSettingsRequestT::default();
        req.mode = mode;
        let mut res = VideoResolutionT::default();
        res.width = resolution.0;
        res.height = resolution.1;
        res.refresh_millihertz = 0;
        req.resolution = Some(Box::new(res));
        req.kind = VideoRequestKind::Pick;
        req
    }

    /// Build a Keep/Revert request for the pending
    /// confirm (slice 4): mode/resolution carry the
    /// holder's values for shape; the engine's pending
    /// state is authoritative and ignores them.
    fn confirm_request(&self, kind: VideoRequestKind) -> VideoSettingsRequestT {
        let mut req = self.request(self.mode, self.resolution);
        req.kind = kind;
        req
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiState {
    Gameplay,
    Inventory,
    Crafting,
    /// Character (`@`, slice 4): CDDA PLAYER_INFO's seven
    /// tabs. The sim had no Classic Character state before
    /// this slice (capability map CHA-*: SIM-CLASSIC-
    /// MISSING), so slice 4 adds the shared state, a
    /// Classic grid screen, and the Modern Blitz screen.
    Character,
    LookAround,
    MainMenu,
    /// Options screen (menu redesign, slice 1): Main Menu
    /// > Settings > Options > Interface — the "Menu
    /// style" control (mockup 05). Also the in-game
    /// Options entry's target when one lands (plan §3:
    /// the same control, the same stored value). Esc / `q`
    /// / `t` return to the MainMenu Settings tab. No turn.
    Options,
    /// Message log (`P`): full-frame scrollable text over the
    /// world's message list (Lane M1).
    MessageLog,
    /// Extended description (Lane P5): CDDA's
    /// `extended_description_window` — a full-screen tabbed
    /// text page over the look cursor's tile ([c] Creature /
    /// [f] Furniture / [t] Terrain / [v] Vehicle/Appliance),
    /// opened from LookAround with `e` and closed back into
    /// it. (The M1 `Examine` panel state is retired: examine
    /// is a MapInput action now, decision D3=A.)
    ExtendedDesc,
    /// Pickup selector (`g`): the item stack(s) on the
    /// player's tile (Lane M1).
    Pickup,
    /// Drop selector (`d`): the carried list, drops onto the
    /// player's own tile (Lane M1).
    Drop,
    /// Drop-to-adjacent selector (`D`): the carried list,
    /// then a direction prompt (Lane M1).
    DropAdjacent,
    /// Verb selector (Lane M2a): the shared inventory-family
    /// selector filtered to one verb's eligible stacks
    /// (`w`/`W`/`T`/`E`/`a`/`R`/`(`/`t`); which verb is a
    /// Ui field (`Ui::verb`), not part of the state, exactly
    /// as the plan's "one shared selector state parameterised
    /// by (title, filter, effect)" prescribes.
    VerbSelect,
    /// Item-action menu (Lane M2a): CDDA's
    /// `inventory_item_menu` — the verb list for the
    /// inventory cursor's item, opened with Enter from
    /// Inventory, Esc back to it.
    ItemAction,
    /// Targeting (Lane M2a): the shared look cursor over the
    /// map for Throw / Fire — movement keys move the cursor,
    /// Enter confirms the shot/throw (the world intercepts
    /// it), Esc cancels. Which of the two is a Ui field
    /// (`Ui::target_throw`).
    Targeting,
    /// Wait / sleep duration picker (Lane M2): CDDA's `wait`
    /// popup on `|` (sleep on `$` — the same list; sleep is
    /// a flag on the Ui).
    WaitMenu,
    /// Contextual dropdown (slice 9): right-click a tile in
    /// Modern Gameplay — every action valid for that tile
    /// (Joey 2026-12-09). Modern only; Classic right-click
    /// is unchanged (no dropdown state is ever entered).
    /// Entries are the valid-actions query's result
    /// (`World::tile_actions`), stored on the Ui at open.
    ContextMenu,
    /// Help / keybindings (Classic-menus slice 1): CDDA's
    /// HELP_KEYBINDINGS screen (`?`, registered in
    /// DEFAULTMODE — game.cpp `ctxt.register_action(
    /// "HELP_KEYBINDINGS" )`, dispatched by input_context
    /// to `display_menu()`) merged with DEFAULTMODE
    /// `help` (`0` / KEYPAD_0, `display_help()`): one
    /// searchable keybinding list over the audited table.
    /// INTERIM (assistant default, documented for Joey):
    /// no Modern renderer / MenuView publish yet — under
    /// global Modern this renders the Classic grid with
    /// no HudView seating, exactly as in Classic, until
    /// its Modern slice lands. Same for ListItems and
    /// ActionMenu below.
    Help,
    /// List items/monsters (slice 1): CDDA `listitems`
    /// (`V` in DEFAULTMODE, `V` LIST_ITEMS in LOOK) —
    /// visible ground stacks / creatures, Tab switches,
    /// `s` cycles sort, `e` examines, FILTER search.
    ListItems,
    /// Action menu (slice 1): CDDA `action_menu`
    /// (Enter / KEYPAD_ENTER in DEFAULTMODE) — category
    /// popup whose entries execute through their keys'
    /// paths. Also the in-game Options home (see
    /// `ACTION_MENU_TOP` for the deviation note).
    ActionMenu,
    /// Compare selector (slice 2): CDDA's
    /// `inventory_compare_selector` / crafting compare
    /// pick — carried stacks, Enter picks. INTERIM like
    /// Help/ListItems: Classic grid in both styles, no
    /// MenuView/HudView publish.
    CompareSelect,
    /// Compare (slice 2): CDDA `compare_item_menu`
    /// side-by-side item info. Interim Classic, as above.
    Compare,
    /// Related recipes (slice 2): CDDA
    /// `peek_related_recipe` list (COMPONENTS / RESULTS).
    /// Interim Classic, as above.
    RelatedRecipes,
    /// Repair selector (slice 2b): CDDA
    /// `game_menus::inv::repair` ("Repair what?"), opened
    /// by Applying a `repair_item` tool. Interim Classic,
    /// as above — no Modern repair presentation until
    /// Joey approves the mockup.
    RepairSelect,
    /// Advanced inventory (slice 3): CDDA `advinv` (`/`,
    /// ADVANCED_INVENTORY context) two-pane transfer.
    /// Interim Classic, as above — the FO4 transfer screen
    /// remains Modern's Pickup/Drop screen; advanced
    /// inventory has no Modern renderer yet.
    AdvancedInventory,
    /// Overmap (Classic-menus slice 4): CDDA `m` /
    /// OVERMAP context over the synthetic scene-derived
    /// overmap (overmap.rs). Interim Classic, as above —
    /// Classic glyph grid in both styles, no MenuView /
    /// HudView publish; the engine sprite layer over the
    /// published sprite ids is the named remainder
    /// (overmap.rs module docs).
    Overmap,
    /// Missions (Classic-menus slice 5): CDDA `M` /
    /// mission_ui.cpp ACTIVE/COMPLETED/FAILED tabs over
    /// bounded mission state (missions.rs). Interim
    /// Classic, as Overmap.
    Missions,
    /// Factions (slice 5): CDDA `#` /
    /// faction_manager::display five tabs over the real
    /// faction seed (factions.rs). Interim Classic.
    Factions,
    /// Diary (slice 5): CDDA `)` / diary_ui.cpp pages +
    /// change list + text panes over bounded diary state
    /// (diary.rs). Interim Classic.
    Diary,
    /// Scores (slice 5): CDDA diary `v` VIEW_SCORES /
    /// scores_ui.cpp achievements/conducts/scores/kills
    /// tabs; Esc returns to Diary. Interim Classic.
    Scores,
    /// Bionics (Classic-menus slice 6): CDDA `p` /
    /// BIONICS context (bionics_ui.cpp) over installed
    /// bionics + the power pool. Interim Classic.
    Bionics,
    /// Mutations (slice 6): CDDA `[` / MUTATIONS context
    /// (mutation_ui.cpp) over player_traits (CDDA traits
    /// are mutation defs). Interim Classic.
    Mutations,
    /// Medical (slice 6): CDDA `N` / MEDICAL context
    /// (medical_ui.cpp disp_medical) over body-part HP,
    /// effects, vitals/stats. Interim Classic.
    Medical,
    /// Body status (slice 6): CDDA `{` / BODYGRAPH
    /// context (bodygraph.cpp) over the six-part model.
    /// Interim Classic.
    BodyStatus,
    /// Sort armor (slice 6): CDDA `+` / SORT_ARMOR
    /// context (armor_layers.cpp outfit::sort_armor)
    /// over the real worn order. Interim Classic.
    SortArmor,
    /// Construction (Classic-menus slice 7): CDDA `*` /
    /// CONSTRUCTION context (construction.cpp
    /// construction_menu) over the imported construction
    /// corpus. Interim Classic.
    Construction,
    /// Zones (slice 7): CDDA `Y` / ZONES_MANAGER context
    /// (game.cpp zones_manager) over real zone state
    /// (zones.rs). Interim Classic.
    Zones,
    /// Auto-pickup manager (Classic-menus slice 8):
    /// CDDA `open_autopickup` (unbound DEFAULTMODE) /
    /// AUTO_PICKUP context (auto_pickup.cpp) over real
    /// rule state (managers.rs). Interim Classic.
    AutoPickup,
    /// Safemode manager (slice 8): CDDA `open_safemode`
    /// / SAFEMODE context (safemode_ui.cpp). Interim
    /// Classic.
    Safemode,
    /// Auto-notes manager (slice 8): CDDA
    /// `open_autonotes` / AUTO_NOTES context
    /// (auto_note.cpp) over bounded detectable map-extra
    /// categories. Interim Classic.
    AutoNotes,
    /// Distraction manager (slice 8): CDDA
    /// `open_distraction_manager` / DISTRACTION_MANAGER
    /// context (distraction_manager.cpp). Interim
    /// Classic.
    Distraction,
    /// Colors manager (slice 8): CDDA `open_color` /
    /// COLORS context (color.cpp show_gui) over bounded
    /// color state applied to the Classic grid. Interim
    /// Classic.
    Colors,
    /// Command palette (slice 5, mockup 04): F4 in Modern
    /// style, over Gameplay or any UiInput state (F4 has
    /// no CDDA action bound in any context — Joey
    /// 2026-12-09; slice 5's Ctrl+K removed). Indexes the
    /// real action set (plus crafting recipes); executing
    /// an entry runs exactly its key's path. Classic has
    /// no palette — F4 there does nothing, as in CDDA.
    Palette,
}

/// One contextual-dropdown entry (slice 9): an action valid
/// for the right-clicked tile. The set is computed by the
/// sim's valid-actions query (`World::tile_actions`, the
/// single source of truth) and executed by
/// `World::execute_tile_action` through the same rules path
/// and turn cost as the action's key/menu equivalent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileAction {
    Look,
    Examine,
    PickUp,
    Drop,
    Open,
    Close,
    Bash,
    Attack,
    ThrowAt,
    FireAt,
    Descend,
    Ascend,
}

impl TileAction {
    pub fn label(self) -> &'static str {
        match self {
            TileAction::Look => "Look",
            TileAction::Examine => "Examine",
            TileAction::PickUp => "Pick up",
            TileAction::Drop => "Drop",
            TileAction::Open => "Open",
            TileAction::Close => "Close",
            TileAction::Bash => "Bash",
            TileAction::Attack => "Attack",
            TileAction::ThrowAt => "Throw at",
            TileAction::FireAt => "Fire at",
            TileAction::Descend => "Descend",
            TileAction::Ascend => "Ascend",
        }
    }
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
            "character" => Some(UiState::Character),
            "look" | "lookaround" | "look_around" => Some(UiState::LookAround),
            "main-menu" | "main_menu" | "menu" => Some(UiState::MainMenu),
            "options" => Some(UiState::Options),
            "messages" | "message-log" | "message_log" | "log" => Some(UiState::MessageLog),
            "extended_desc" | "extended-desc" | "extended_description" => {
                Some(UiState::ExtendedDesc)
            }
            "help" | "keybindings" => Some(UiState::Help),
            "compare" => Some(UiState::CompareSelect),
            "related-recipes" | "related_recipes" => Some(UiState::RelatedRecipes),
            "repair" | "repair_select" => Some(UiState::RepairSelect),
            "advanced-inventory" | "advanced_inventory" | "advinv" => {
                Some(UiState::AdvancedInventory)
            }
            "overmap" | "map" => Some(UiState::Overmap),
            "missions" => Some(UiState::Missions),
            "factions" => Some(UiState::Factions),
            "diary" => Some(UiState::Diary),
            "scores" => Some(UiState::Scores),
            "bionics" => Some(UiState::Bionics),
            "mutations" => Some(UiState::Mutations),
            "medical" => Some(UiState::Medical),
            "body-status" | "body_status" | "bodystatus" => {
                Some(UiState::BodyStatus)
            }
            "sort-armor" | "sort_armor" | "sortarmor" => {
                Some(UiState::SortArmor)
            }
            "construction" => Some(UiState::Construction),
            "zones" => Some(UiState::Zones),
            "autopickup" | "auto-pickup" | "auto_pickup" => {
                Some(UiState::AutoPickup)
            }
            "safemode" | "safe-mode" | "safe_mode" => Some(UiState::Safemode),
            "autonotes" | "auto-notes" | "auto_notes" => {
                Some(UiState::AutoNotes)
            }
            "distraction" | "distractions" => Some(UiState::Distraction),
            "colors" | "color" => Some(UiState::Colors),
            "list-items" | "list_items" | "listitems" => Some(UiState::ListItems),
            "action-menu" | "action_menu" | "actions" => Some(UiState::ActionMenu),
            "pickup" => Some(UiState::Pickup),
            "drop" => Some(UiState::Drop),
            "drop_adjacent" | "drop-adjacent" | "dropadjacent" => Some(UiState::DropAdjacent),
            // The Lane M2 states are transient (opened from
            // other states with context a scene cannot
            // author), so they have no `ui_start` names.
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            UiState::Gameplay => "gameplay",
            UiState::Inventory => "inventory",
            UiState::Crafting => "crafting",
            UiState::Character => "character",
            UiState::LookAround => "look",
            UiState::MainMenu => "main-menu",
            UiState::Options => "options",
            UiState::MessageLog => "messages",
            UiState::ExtendedDesc => "extended_desc",
            UiState::Pickup => "pickup",
            UiState::Drop => "drop",
            UiState::DropAdjacent => "drop_adjacent",
            UiState::VerbSelect => "verb_select",
            UiState::ItemAction => "item_action",
            UiState::Targeting => "targeting",
            UiState::WaitMenu => "wait_menu",
            UiState::Help => "help",
            UiState::CompareSelect => "compare_select",
            UiState::Compare => "compare",
            UiState::RelatedRecipes => "related_recipes",
            UiState::RepairSelect => "repair_select",
            UiState::AdvancedInventory => "advanced_inventory",
            UiState::Overmap => "overmap",
            UiState::Missions => "missions",
            UiState::Factions => "factions",
            UiState::Diary => "diary",
            UiState::Scores => "scores",
            UiState::Bionics => "bionics",
            UiState::Mutations => "mutations",
            UiState::Medical => "medical",
            UiState::BodyStatus => "body_status",
            UiState::SortArmor => "sort_armor",
            UiState::Construction => "construction",
            UiState::Zones => "zones",
            UiState::AutoPickup => "autopickup",
            UiState::Safemode => "safemode",
            UiState::AutoNotes => "autonotes",
            UiState::Distraction => "distraction",
            UiState::Colors => "colors",
            UiState::ListItems => "list_items",
            UiState::ActionMenu => "action_menu",
            UiState::Palette => "palette",
            UiState::ContextMenu => "context_menu",
        }
    }

    /// True for the Lane M1 selector states (Pickup / Drop /
    /// DropAdjacent): cursor + mark list states whose Enter
    /// confirmation the world executes.
    pub fn is_selector(&self) -> bool {
        matches!(self, UiState::Pickup | UiState::Drop | UiState::DropAdjacent)
    }

    /// Parity P3: the inventory-selector family — the
    /// states sharing CDDA's `inventory_selector` window
    /// shape (inset window, category grouping, `/` filter,
    /// invlets): Inventory plus the three M1 selectors.
    /// Lane M2 adds the verb selector (the same window over
    /// a filtered row set) and the item-action menu (which
    /// keeps the inventory's display model alive beneath
    /// its popup).
    /// Classic-menus slice 1 interim states: Classic grid
    /// in BOTH styles, no MenuView publish and no HudView
    /// seating/suppression under global Modern, until
    /// their Modern renderers land (Joey 2026-12-15:
    /// Classic first, Modern mockups before Modern build).
    pub fn is_classic_interim(&self) -> bool {
        matches!(
            self,
            UiState::Help
                | UiState::ListItems
                | UiState::ActionMenu
                | UiState::CompareSelect
                | UiState::Compare
                | UiState::RelatedRecipes
                | UiState::RepairSelect
                | UiState::AdvancedInventory
                | UiState::Overmap
                | UiState::Missions
                | UiState::Factions
                | UiState::Diary
                | UiState::Scores
                | UiState::Bionics
                | UiState::Mutations
                | UiState::Medical
                | UiState::BodyStatus
                | UiState::SortArmor
                | UiState::Construction
                | UiState::Zones
                | UiState::AutoPickup
                | UiState::Safemode
                | UiState::AutoNotes
                | UiState::Distraction
                | UiState::Colors
        )
    }

    /// Slice 8 manager states.
    pub fn is_manager(&self) -> bool {
        matches!(
            self,
            UiState::AutoPickup
                | UiState::Safemode
                | UiState::AutoNotes
                | UiState::Distraction
                | UiState::Colors
        )
    }

    pub fn is_selector_family(&self) -> bool {
        matches!(
            self,
            UiState::Inventory
                | UiState::Pickup
                | UiState::Drop
                | UiState::DropAdjacent
                | UiState::VerbSelect
                | UiState::ItemAction
        )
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

/// One item stack's display data for the inventory-family
/// windows (Parity P3): the stack's name and unit count, the
/// def's per-unit weight / volume / longest length from the
/// P1 item summary (0 when the def carries none), and its
/// CDDA category id (`Def::item_category_id`).
#[derive(Debug, Clone, Default)]
pub struct UiItemRow {
    pub name: String,
    pub count: u16,
    pub weight_g: u64,
    pub volume_ml: u64,
    pub length_mm: u64,
    pub category: String,
    /// Slice 2: the def's prose `description` (P1 import,
    /// `Def.description`), plumbed for the Modern detail
    /// pane. Empty when the def carries none — never
    /// invented text.
    pub description: String,
    /// Transfer screen (FO4 rework): this carried stack is
    /// worn / wielded (world-filled on carried rows only;
    /// ground rows are always false). The left panel marks
    /// worn rows, FO4-style.
    pub worn: bool,
    pub wielded: bool,
    /// Slice 2: the item's string id (favorite identity —
    /// CDDA favorites are per item instance; the sim's
    /// stacks are per kind, so the bounded identity is the
    /// kind) and its def materials (compare screen).
    /// Empty when the def carries none.
    pub item_id: String,
    pub materials: Vec<String>,
    /// The def's price in cents (P1 item summary), when it
    /// carries one — the transfer detail's Value line.
    /// None = no price in defs, shown as absent, never 0.
    pub price_cents: Option<i64>,
    /// Slice 2b: raw condition damage of this stack
    /// (0..=4000; carried rows only — ground rows are 0
    /// under the per-stack carried model) and the Classic
    /// property lines (condition/material/warmth/layer/
    /// coverage/encumbrance/protection) the world computed
    /// from the def + material table. Classic surfaces
    /// only until a Modern presentation is approved.
    pub damage: i32,
    pub props: Vec<String>,
    /// Slice 3: per-unit CONTAINER pocket capacity (ml;
    /// 0 = not a container), units currently in its
    /// contents pool, and the auto-pickup rule state.
    /// World-filled where the state lives.
    pub container_capacity_ml: u64,
    pub contents_units: u16,
    pub auto_pickup: bool,
}

/// Advanced-inventory pane source (slice 3): CDDA
/// `aim_location` (advanced_inv_area.h) reduced to the
/// sources the sim models. `Tile(dx, dy)` is relative to
/// the player (the 9 ITEMS_* squares); `Container(id)`
/// is the contents pool of container kind `id` (the
/// per-kind bounded model, world.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvSource {
    Inventory,
    Worn,
    Around,
    DraggedVehicle,
    Tile(i32, i32),
    Container(u32),
}

impl AdvSource {
    /// CDDA's pane names (advanced_inv.cpp squares table).
    pub fn label(self) -> String {
        match self {
            AdvSource::Inventory => "Inventory".to_string(),
            AdvSource::Worn => "Worn Items".to_string(),
            AdvSource::Around => "Surrounding area".to_string(),
            AdvSource::DraggedVehicle => "Grabbed Vehicle".to_string(),
            AdvSource::Tile(0, 0) => "Directly below you".to_string(),
            AdvSource::Tile(dx, dy) => {
                let ns = match dy {
                    -1 => "North",
                    1 => "South",
                    _ => "",
                };
                let ew = match dx {
                    -1 => "West",
                    1 => "East",
                    _ => "",
                };
                if ns.is_empty() {
                    ew.to_string()
                } else if ew.is_empty() {
                    ns.to_string()
                } else {
                    format!("{ns} {ew}")
                }
            }
            AdvSource::Container(_) => "Container".to_string(),
        }
    }
}

/// Advanced-inventory sort modes (slice 3): CDDA
/// `advanced_inv_sortby` (advanced_inv_pane.h) reduced to
/// the modes the sim's row data can honestly order by —
/// charges/ammo/spoilage/price-per-* need state defs do
/// not carry per stack, so those modes are a named gap,
/// not faked orderings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdvSort {
    #[default]
    None,
    Name,
    Weight,
    Volume,
    Density,
    Category,
    Damage,
    Price,
    Stacks,
}

impl AdvSort {
    pub fn label(self) -> &'static str {
        match self {
            AdvSort::None => "none",
            AdvSort::Name => "name",
            AdvSort::Weight => "weight",
            AdvSort::Volume => "volume",
            AdvSort::Density => "density",
            AdvSort::Category => "category",
            AdvSort::Damage => "damage",
            AdvSort::Price => "price",
            AdvSort::Stacks => "stacks",
        }
    }
    pub fn next(self) -> AdvSort {
        match self {
            AdvSort::None => AdvSort::Name,
            AdvSort::Name => AdvSort::Weight,
            AdvSort::Weight => AdvSort::Volume,
            AdvSort::Volume => AdvSort::Density,
            AdvSort::Density => AdvSort::Category,
            AdvSort::Category => AdvSort::Damage,
            AdvSort::Damage => AdvSort::Price,
            AdvSort::Price => AdvSort::Stacks,
            AdvSort::Stacks => AdvSort::None,
        }
    }
}

/// One advanced-inventory row: the display row plus the
/// identity execution needs — item wire id and, for
/// ground sources (Tile/Around), the tile the stack sits
/// on. World-built each publish.
#[derive(Debug, Clone)]
pub struct AdvRow {
    pub row: UiItemRow,
    pub item: u32,
    pub tile: Option<[i32; 3]>,
}

/// One advanced-inventory pane's view data: title, rows
/// (source order; the Ui applies sort/filter for display
/// and execution reads the same display order), and the
/// volume accounting line inputs.
#[derive(Debug, Clone, Default)]
pub struct AdvPaneView {
    pub title: String,
    pub rows: Vec<AdvRow>,
    pub used_ml: u64,
    pub capacity_ml: Option<u64>,
}

/// Examine-contents overlay data (slice 3): CDDA
/// `inventory_examiner` over one container's contents.
#[derive(Debug, Clone)]
pub struct ContentsView {
    pub title: String,
    pub rows: Vec<UiItemRow>,
    pub used_ml: u64,
    pub capacity_ml: u64,
}

/// One repair-selector row (slice 2b): CDDA's
/// repair_inventory_preset columns for one damaged stack.
#[derive(Debug, Clone)]
pub struct RepairRow {
    /// Carried source index of the target stack.
    pub source: usize,
    pub name: String,
    pub damage: i32,
    /// Two-character condition indicator ("|\\", ...).
    pub indicator: String,
    /// Material condition adjective ("ripped", ...).
    pub condition: String,
    pub component_name: String,
    pub have: i64,
    pub need: i64,
    pub success_pct: f32,
    pub damage_pct: f32,
    pub difficulty: i32,
}

/// An item verb (Lane M2): the actions the item-action
/// menu and the per-verb selectors execute. The selector
/// titles and empty-inventory refusals are CDDA's own
/// (`game_menus::inv::*` in 0.I-1 game_inventory.cpp); the
/// menu hotkeys and labels are `game::inventory_item_menu`'s
/// (game.cpp — the menu Enter opens in the inventory).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemVerb {
    Wield,
    Wear,
    TakeOff,
    Consume,
    Apply,
    Read,
    Disassemble,
    Throw,
    Drop,
}

impl ItemVerb {
    /// All verbs, for key-discrimination in the selector
    /// display-model cache key.
    pub fn disc(self) -> u8 {
        match self {
            ItemVerb::Wield => 1,
            ItemVerb::Wear => 2,
            ItemVerb::TakeOff => 3,
            ItemVerb::Consume => 4,
            ItemVerb::Apply => 5,
            ItemVerb::Read => 6,
            ItemVerb::Disassemble => 7,
            ItemVerb::Throw => 8,
            ItemVerb::Drop => 9,
        }
    }

    /// The verb selector's window title (CDDA's
    /// `game_menus::inv::*` titles).
    pub fn title(self) -> &'static str {
        match self {
            ItemVerb::Wield => "Wield item",
            ItemVerb::Wear => "Wear item",
            ItemVerb::TakeOff => "Take off item",
            ItemVerb::Consume => "Consume item",
            ItemVerb::Apply => "Use item",
            ItemVerb::Read => "Read",
            ItemVerb::Disassemble => "Disassemble item",
            ItemVerb::Throw => "Throw item",
            ItemVerb::Drop => "Multidrop",
        }
    }

    /// CDDA's refusal when the verb's eligibility set is
    /// empty: the selector never opens, the message logs,
    /// no turn is spent (the `inv_internal` none-messages).
    pub fn empty_message(self) -> &'static str {
        match self {
            ItemVerb::Wield => "You have nothing to wield.",
            ItemVerb::Wear => "You have nothing to wear.",
            ItemVerb::TakeOff => "You're not wearing anything.",
            ItemVerb::Consume => "You have nothing to consume.",
            ItemVerb::Apply => "You don't have any items you can use.",
            ItemVerb::Read => "You have nothing to read.",
            ItemVerb::Disassemble => "You don't have any items you could disassemble.",
            ItemVerb::Throw => "You don't have any items to throw.",
            ItemVerb::Drop => "You have nothing to drop.",
        }
    }

    /// The hotkey in CDDA's inventory item menu
    /// (`inventory_item_menu`'s addentry keys).
    pub fn menu_key(self) -> char {
        match self {
            ItemVerb::Wield => 'w',
            ItemVerb::Wear => 'W',
            ItemVerb::TakeOff => 'T',
            ItemVerb::Consume => 'E',
            ItemVerb::Apply => 'a',
            ItemVerb::Read => 'R',
            ItemVerb::Disassemble => 'D',
            ItemVerb::Throw => 't',
            ItemVerb::Drop => 'd',
        }
    }

    /// The label in CDDA's inventory item menu (its
    /// lowercase action names).
    pub fn menu_label(self) -> &'static str {
        match self {
            ItemVerb::Wield => "wield",
            ItemVerb::Wear => "wear",
            ItemVerb::TakeOff => "take off",
            ItemVerb::Consume => "eat",
            ItemVerb::Apply => "activate",
            ItemVerb::Read => "read",
            ItemVerb::Disassemble => "disassemble",
            ItemVerb::Throw => "throw",
            ItemVerb::Drop => "drop",
        }
    }
}

/// One entry of the item-action menu (Lane M2): a verb the
/// menu's item supports, with its CDDA hotkey. The world
/// computes the list (it owns the defs); the renderer and
/// the world's confirm read the same computation.
#[derive(Debug, Clone, Copy)]
pub struct ActionEntry {
    pub verb: ItemVerb,
    pub key: char,
}

/// One entry of the wait/sleep picker (Lane M2): CDDA's
/// `wait` popup (handle_action.cpp) — a hotkey, the caption
/// the no-watch menu shows, and the duration in seconds
/// (diurnal entries are resolved by the world against its
/// clock and sun model at build time).
#[derive(Debug, Clone)]
pub struct WaitEntry {
    pub key: char,
    pub label: String,
    pub seconds: i64,
}

/// What executing a command-palette entry does (slice 5).
/// `Key` replays exactly that gameplay key through the
/// world's own dispatch — the palette is a finder, never a
/// second rules path, so turn costs and refusals are the
/// key's own. `CraftRecipe` opens Crafting filtered to the
/// recipe (PAL-05: open, never craft blind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteAction {
    Key(char),
    CraftRecipe(usize),
    /// Options (slice 1): CDDA `open_options` has NO
    /// default keybinding, so there is no key to replay;
    /// the palette / action-menu entry opens Options
    /// directly with a Gameplay return origin.
    Options,
    /// Managers (slice 8): the five `open_*` DEFAULTMODE
    /// actions are unbound in CDDA (reached via the Esc
    /// main-menu popup / MainMenu Settings), so like
    /// Options there is no key to replay; the palette /
    /// action-menu entry opens the manager directly with
    /// a Gameplay return origin (declared entry
    /// deviation, slice 1 shape).
    Manager(ManagerKind),
}

/// The five slice-8 managers (CDDA handle_main_menu
/// order: Autopickup, Autonotes, Safemode, Distraction
/// manager, Color — action.cpp).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagerKind {
    AutoPickup,
    AutoNotes,
    Safemode,
    Distraction,
    Colors,
}

impl ManagerKind {
    pub const ALL: [ManagerKind; 5] = [
        ManagerKind::AutoPickup,
        ManagerKind::AutoNotes,
        ManagerKind::Safemode,
        ManagerKind::Distraction,
        ManagerKind::Colors,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ManagerKind::AutoPickup => "Auto pickup manager",
            ManagerKind::AutoNotes => "Auto notes manager",
            ManagerKind::Safemode => "Safe mode manager",
            ManagerKind::Distraction => "Distraction manager",
            ManagerKind::Colors => "Color manager",
        }
    }
    pub fn detail(self) -> &'static str {
        match self {
            ManagerKind::AutoPickup => "auto-pickup rules",
            ManagerKind::AutoNotes => "auto-notes for discovered features",
            ManagerKind::Safemode => "safe mode rules",
            ManagerKind::Distraction => "activity distraction toggles",
            ManagerKind::Colors => "custom UI colors",
        }
    }
    pub fn keywords(self) -> &'static str {
        match self {
            ManagerKind::AutoPickup => "autopickup auto pickup rules loot",
            ManagerKind::AutoNotes => "autonotes auto notes map extras",
            ManagerKind::Safemode => "safemode safe mode hostile interrupt",
            ManagerKind::Distraction => "distraction distractions interrupt activity",
            ManagerKind::Colors => "color colors theme palette custom",
        }
    }
    pub fn state(self) -> UiState {
        match self {
            ManagerKind::AutoPickup => UiState::AutoPickup,
            ManagerKind::AutoNotes => UiState::AutoNotes,
            ManagerKind::Safemode => UiState::Safemode,
            ManagerKind::Distraction => UiState::Distraction,
            ManagerKind::Colors => UiState::Colors,
        }
    }
    pub fn from_state(state: UiState) -> Option<ManagerKind> {
        ManagerKind::ALL.iter().copied().find(|k| k.state() == state)
    }
}

/// One command-palette entry (slice 5, mockup 04): label,
/// plain-words detail, the key hint shown at the right,
/// search keywords, and the action. Static actions come
/// from `PALETTE_ACTIONS`; recipe entries are composed
/// from the crafting index at query time.
#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub label: String,
    pub detail: String,
    pub key_hint: String,
    pub keywords: String,
    pub action: PaletteAction,
}

/// The palette's static action index: every gameplay
/// action key the sim actually handles (rules.rs MapInput
/// dispatch), in mockup-04 order first (Eat / Examine /
/// Wear / Wait), then the menus and remaining verbs.
/// Nothing invented: an entry exists only if its key does.
pub const PALETTE_ACTIONS: &[(&str, &str, char, &str)] = &[
    ("Eat", "eat a carried food item", 'E', "consume food drink"),
    ("Examine", "look at an adjacent tile", 'e', "inspect tile"),
    ("Wear", "wear a carried item", 'W', "put on clothing armor"),
    ("Wait", "wait / sleep picker", '|', "sleep rest time"),
    ("Sleep", "sleep picker", '$', "rest wait"),
    ("Inventory", "open the inventory", 'i', "items carried bag"),
    ("Crafting", "open the crafting menu", '&', "craft recipes make"),
    ("Character", "open the character screen", '@', "stats skills traits"),
    ("Pick up", "pick up items on this tile", 'g', "take grab loot floor"),
    ("Drop", "drop carried items here", 'd', "put down discard"),
    ("Drop adjacent", "drop items on an adjacent tile", 'D', "put down beside"),
    ("Wield", "wield a carried item", 'w', "hold weapon equip"),
    ("Take off", "take off a worn item", 'T', "remove unwear clothing"),
    ("Activate", "use a carried item", 'a', "apply use tool"),
    ("Read", "read a carried book", 'R', "book manual learn"),
    ("Disassemble", "take an item apart", '(', "break down parts"),
    ("Throw", "throw a carried item", 't', "toss hurl"),
    ("Fire", "fire the wielded gun", 'f', "shoot ranged weapon"),
    ("Look around", "look around the area", ';', "examine surroundings cursor"),
    ("Messages", "open the message log", 'P', "log history"),
    ("Open", "open a door or container nearby", 'o', "door"),
    ("Close", "close a door or container nearby", 'c', "door shut"),
    ("Smash", "smash something nearby", 's', "bash break"),
    ("Control vehicle", "take or release vehicle controls", '^', "drive car"),
    ("Help", "searchable keybinding list", '?', "keybindings keys help"),
    ("List items", "items and monsters around you", 'V', "nearby ground list monsters"),
    ("Compare items", "compare two carried items", 'I', "compare side by side stats"),
    ("Overmap", "view the map", 'm', "overmap map notes travel"),
    ("Missions", "view your missions", 'M', "missions quests objectives"),
    ("Factions", "view factions", '#', "factions opinion standing"),
    ("Diary", "open diary / achievements / scores", ')', "diary journal scores kills"),
    ("Bionics", "view/activate bionics", 'p', "bionics cbm power implants"),
    ("Mutations", "view/activate mutations", '[', "mutations traits"),
    ("Medical", "view medical status", 'N', "medical health effects body"),
    ("Body status", "view body status", '{', "body status armor coverage"),
    ("Sort armor", "sort worn armor layers", '+', "sort armor layers worn"),
    ("Construction", "construct terrain/furniture", '*', "construction build terrain furniture"),
    ("Zones manager", "manage loot/activity zones", 'Y', "zones loot manager areas"),
];


/// One audited keybinding row for Help (slice 1):
/// (context, key display, CDDA action name, implemented
/// in the sim). Source: CDDA 0.I-1
/// `data/raw/keybindings.json` (DEFAULTMODE + the menu
/// contexts the sim implements), cross-checked against
/// the sim's own dispatch (rules.rs MapInput, ui.rs menu
/// handlers). Rows the sim does not implement yet are
/// listed honestly with `implemented = false` and render
/// "(not yet in sim)" — Help must not claim a key works
/// when it does not. This is the DEFAULTMODE set plus
/// the implemented contexts' load-bearing keys, not all
/// 620 keybinding entries.
pub const KEYBINDINGS: &[(&str, &str, &str, bool)] = &[
    // Movement (DEFAULTMODE directions; vi-keys + arrows
    // + numpad, the sim's S6 settlement).
    ("DEFAULTMODE", "k / Up / KEYPAD_8", "Move north", true),
    ("DEFAULTMODE", "j / Down / KEYPAD_2", "Move south", true),
    ("DEFAULTMODE", "h / Left / KEYPAD_4", "Move west", true),
    ("DEFAULTMODE", "l / Right / KEYPAD_6", "Move east", true),
    ("DEFAULTMODE", "y / KEYPAD_7", "Move northwest", true),
    ("DEFAULTMODE", "u / KEYPAD_9", "Move northeast", true),
    ("DEFAULTMODE", "b / KEYPAD_1", "Move southwest", true),
    ("DEFAULTMODE", "n / KEYPAD_3", "Move southeast", true),
    ("DEFAULTMODE", ". / 5 / KEYPAD_5", "Pause / wait a turn", true),
    ("DEFAULTMODE", ">", "Move down a level", true),
    ("DEFAULTMODE", "<", "Move up a level", true),
    // Interact.
    ("DEFAULTMODE", "o", "Open door", true),
    ("DEFAULTMODE", "c", "Close door", true),
    ("DEFAULTMODE", "s", "Smash nearby terrain", true),
    ("DEFAULTMODE", "e", "Examine nearby terrain or furniture", true),
    ("DEFAULTMODE", "g", "Pick up items from one nearby tile", true),
    ("DEFAULTMODE", "G", "Grab something nearby", false),
    ("DEFAULTMODE", "\\", "Haul items along the ground", false),
    ("DEFAULTMODE", "O", "Zone activities", false),
    ("DEFAULTMODE", "B", "Butcher", false),
    ("DEFAULTMODE", "C", "Chat with NPC", false),
    // Look / info.
    ("DEFAULTMODE", "; / x", "Look around", true),
    ("DEFAULTMODE", "X", "Peek around corners", false),
    ("DEFAULTMODE", "V", "List all items around the player", true),
    ("DEFAULTMODE", "Y", "Zones manager", true),
    ("DEFAULTMODE", "@", "View player info", true),
    ("DEFAULTMODE", "m", "View map", true),
    ("DEFAULTMODE", "M", "View missions", true),
    ("DEFAULTMODE", "#", "View factions", true),
    ("DEFAULTMODE", "P", "View message log", true),
    ("DEFAULTMODE", ")", "Open diary / achievements / scores", true),
    ("DEFAULTMODE", "p", "View/activate bionics", true),
    ("DEFAULTMODE", "[", "View/activate mutations", true),
    ("DEFAULTMODE", "N", "View medical", true),
    ("DEFAULTMODE", "{", "View body status", true),
    ("DEFAULTMODE", "+", "Sort armor", true),
    // Inventory / item verbs.
    ("DEFAULTMODE", "i", "Open inventory", true),
    ("DEFAULTMODE", "I", "Compare two items", true),
    ("DEFAULTMODE", "=", "Swap inventory letters", false),
    ("DEFAULTMODE", "/", "Advanced Inventory Manager", true),
    ("DEFAULTMODE", "a", "Use item", true),
    ("DEFAULTMODE", "A", "Use wielded item", false),
    ("DEFAULTMODE", "W", "Wear item", true),
    ("DEFAULTMODE", "T", "Take off worn item", true),
    ("DEFAULTMODE", "E", "Consume item (all items)", true),
    ("DEFAULTMODE", "R", "Read", true),
    ("DEFAULTMODE", "w", "Wield", true),
    ("DEFAULTMODE", "v", "Insert item", false),
    ("DEFAULTMODE", "U", "Unload item", false),
    ("DEFAULTMODE", "r", "Reload item", false),
    ("DEFAULTMODE", "d", "Drop item", true),
    ("DEFAULTMODE", "D", "Drop item to adjacent tile", true),
    ("DEFAULTMODE", "%", "Item action menu", false),
    // Combat.
    ("DEFAULTMODE", "t", "Throw item", true),
    ("DEFAULTMODE", "f", "Fire wielded item", true),
    ("DEFAULTMODE", "F", "Toggle attack mode of wielded item", false),
    ("DEFAULTMODE", "!", "Toggle safe mode", true),
    ("DEFAULTMODE", "'", "Ignore enemy", true),
    ("DEFAULTMODE", "~", "Whitelist enemy", true),
    ("DEFAULTMODE", "\"", "Movement mode menu", false),
    ("DEFAULTMODE", "]", "Supernatural abilities", false),
    // Craft / build / time.
    ("DEFAULTMODE", "&", "Craft items", true),
    ("DEFAULTMODE", "-", "Recraft last recipe", false),
    ("DEFAULTMODE", "*", "Construct terrain", true),
    ("DEFAULTMODE", "(", "Disassemble items", true),
    ("DEFAULTMODE", "|", "Wait for several minutes", true),
    ("DEFAULTMODE", "$", "Sleep", true),
    ("DEFAULTMODE", "^", "Control vehicle", true),
    // Menus / system.
    ("DEFAULTMODE", "Enter", "Action menu", true),
    ("DEFAULTMODE", "Esc", "Main menu", false),
    ("DEFAULTMODE", "0 / KEYPAD_0", "View help", true),
    ("DEFAULTMODE", "?", "Display keybindings menu", true),
    ("DEFAULTMODE", "(unbound)", "Options", true),
    ("DEFAULTMODE", "(unbound)", "Auto pickup manager", true),
    ("DEFAULTMODE", "(unbound)", "Auto notes manager", true),
    ("DEFAULTMODE", "(unbound)", "Safe mode manager", true),
    ("DEFAULTMODE", "(unbound)", "Distractions manager", true),
    ("DEFAULTMODE", "(unbound)", "Color manager", true),
    ("DEFAULTMODE", "S", "Save and quit", false),
    // Implemented menu contexts.
    ("HELP_KEYBINDINGS", "/ or f", "Filter keybindings", true),
    ("HELP_KEYBINDINGS", "r", "Reset filter", true),
    ("HELP_KEYBINDINGS", "Esc", "Exit this keybinding screen", true),
    ("LIST_ITEMS", "Tab", "Switch items / monsters", true),
    ("LIST_ITEMS", "s", "Change sort order", true),
    ("LIST_ITEMS", "e", "Examine", true),
    ("LIST_ITEMS", "/ or f", "Filter list", true),
    ("LOOK", "V", "List items and monsters", true),
    ("LOOK", "e", "Extended description", true),
    ("LOOK", "f", "Toggle fast scroll", true),
    ("LOOK", "t", "Blind throw item", true),
    ("INVENTORY", "/", "Filter inventory", true),
    ("INVENTORY", "Enter", "Item action menu", true),
    ("CRAFTING", "/", "Filter recipes", true),
    ("CRAFTING", "*", "Toggle favourite", true),
    ("CRAFTING", "b", "Batch crafting", true),
    ("CRAFTING", "L", "Related recipes", true),
    ("CRAFTING", "I", "Compare recipe to item in inventory", true),
    ("INVENTORY", "*", "Toggle item as favorite", true),
    ("PICKUP", "Space / Right", "Mark item", true),
    ("PICKUP", ",", "Mark all", true),
    ("TARGET", "o", "Switch ammo", true),
    ("TARGET", "s / F", "Switch fire mode", true),
    ("TARGET", "f / Enter", "Fire weapon", true),
    ("TARGET", ". / 5", "Aim", true),
    ("TARGET", ",", "Stop aiming", true),
    ("TARGET", "a", "Aimed shot", true),
    ("TARGET", "c", "Careful shot", true),
    ("TARGET", "p", "Precise shot", true),
    ("TARGET", "Tab / PgDn", "Next target", true),
    ("TARGET", "BackTab / PgUp", "Previous target", true),
    ("TARGET", "*", "Toggle snap-to-target", true),
    ("TARGET", "v", "Toggle shift view / move cursor", true),
    ("TARGET", "t", "Toggle turret lines", false),
    ("TARGET", "-", "Toggle unload RAS weapon", false),
    ("MESSAGE_LOG", "/ or f", "Filter messages", true),
    ("OPTIONS", "Esc / q", "Quit options", true),
    ("INVENTORY", "o", "Examine contents", true),
    ("ADVANCED_INVENTORY", "1-9", "Select items at tile (numpad layout)", true),
    ("ADVANCED_INVENTORY", "i", "Select items in inventory", true),
    ("ADVANCED_INVENTORY", "a", "Select items at all 9 tiles", true),
    ("ADVANCED_INVENTORY", "d", "Select items in dragged vehicle", true),
    ("ADVANCED_INVENTORY", "c", "Select items in container", true),
    ("ADVANCED_INVENTORY", "x", "Exit container to parent", true),
    ("ADVANCED_INVENTORY", "w", "Select items currently worn", true),
    ("ADVANCED_INVENTORY", "h / l / Tab", "Select left / right inventory", true),
    ("ADVANCED_INVENTORY", "Enter", "Move a single item", true),
    ("ADVANCED_INVENTORY", "M", "Move item stack", true),
    ("ADVANCED_INVENTORY", ",", "Move all items", true),
    ("ADVANCED_INVENTORY", "m", "Move some items", true),
    ("ADVANCED_INVENTORY", "s", "Change sorting mode", true),
    ("ADVANCED_INVENTORY", "*", "Toggle item as favorite", true),
    ("ADVANCED_INVENTORY", "e", "Examine", true),
    ("ADVANCED_INVENTORY", "o", "Examine items in container", true),
    ("ADVANCED_INVENTORY", "u", "Unload item from container", true),
    ("ADVANCED_INVENTORY", "p", "Toggle auto pickup for item", true),
    ("ADVANCED_INVENTORY", "t", "Toggle category selection mode", true),
    ("ADVANCED_INVENTORY", "v", "Toggle vehicle", true),
    ("ADVANCED_INVENTORY", "/ or f", "Filter", true),
    ("ADVANCED_INVENTORY", "r", "Reset filter", true),
    ("OVERMAP", "h/j/k/l/y/u/b/n", "Move cursor", true),
    ("OVERMAP", "0", "Center on character", true),
    ("OVERMAP", "N", "Create/edit note", true),
    ("OVERMAP", "D", "Delete note", true),
    ("OVERMAP", "R", "Mark danger", true),
    ("OVERMAP", "L", "List notes", true),
    ("OVERMAP", "/", "Search", true),
    ("OVERMAP", "O", "Toggle overlays", true),
    ("OVERMAP", "C", "Toggle city labels", true),
    ("OVERMAP", "G", "Toggle map notes", true),
    ("OVERMAP", "A", "Toggle land use codes", true),
    ("OVERMAP", "V", "Toggle highlighting map reveals", true),
    ("OVERMAP", "H", "Toggle hordes", true),
    ("OVERMAP", "w", "Toggle visible weather", true),
    ("OVERMAP", "T", "Toggle forest trails", true),
    ("OVERMAP", "B", "Toggle blinking", true),
    ("OVERMAP", "E", "Toggle explored", true),
    ("OVERMAP", "x", "Toggle fast travel", true),
    ("OVERMAP", "f", "Toggle fast scroll", true),
    ("OVERMAP", "z / Z", "Zoom in / out", true),
    ("OVERMAP", "< / >", "Go up / down a level", true),
    ("OVERMAP", "W", "Choose destination", true),
    ("OVERMAP", "g", "Go to destination", true),
    ("OVERMAP", "c", "Center on destination", true),
    ("OVERMAP", "M", "View missions", true),
    ("OVERMAP", ";", "Look around", true),
    ("OVERMAP", "m / Esc / q", "Close map", true),
    ("MISSIONS", "Tab / h / l", "Switch mission tab", true),
    ("MISSIONS", "Enter", "Set selected mission as current objective", true),
    ("FACTION_MANAGER", "Tab / h / l", "Switch faction tab", true),
    ("DIARY", "n", "Add new page", true),
    ("DIARY", "Enter", "Edit page text", true),
    ("DIARY", "d", "Delete page", true),
    ("DIARY", "e", "Export diary to .txt", true),
    ("DIARY", "v", "View achievements, scores, and kills", true),
    ("SCORES_UI", "Tab / h / l", "Switch scores tab", true),
    ("BIONICS", "!", "Toggle examine mode", true),
    ("BIONICS", "Enter", "Activate/deactivate bionic", true),
    ("BIONICS", "s", "Sort bionics", true),
    ("BIONICS", "R", "Refuel bionic", true),
    ("BIONICS", "S", "Toggle fuel saving mode", true),
    ("BIONICS", "A", "Toggle auto-start", true),
    ("BIONICS", "H", "Toggle sprite visibility", true),
    ("BIONICS", "=", "Reassign bionic letter", true),
    ("MUTATIONS", "!", "Toggle examine mode", true),
    ("MUTATIONS", "Enter", "Activate/deactivate mutation", true),
    ("MUTATIONS", ",", "Toggle sprite visibility", true),
    ("MUTATIONS", "=", "Reassign mutation letter", true),
    ("MUTATIONS", "< / >", "Scroll trait info", true),
    ("MEDICAL", "A", "Use item", true),
    ("MEDICAL", "< / >", "Scroll info", true),
    ("BODYGRAPH", "< / >", "Scroll info", true),
    ("SORT_ARMOR", "s / Enter", "Select armor for reordering", true),
    ("SORT_ARMOR", "S", "Sort armor into natural layer order", true),
    ("SORT_ARMOR", "c", "Change side", true),
    ("SORT_ARMOR", "u", "Remove selected armor", true),
    ("SORT_ARMOR", "e", "Equip armor", true),
    ("SORT_ARMOR", "E", "Equip armor here", true),
    ("SORT_ARMOR", "H", "Hide sprite", true),
    ("SORT_ARMOR", "r", "Assign inventory letters for armor", true),
    ("SORT_ARMOR", "F1", "Sort armor help", true),
    ("SORT_ARMOR", "< / >", "Scroll item info", true),
    ("CONSTRUCTION", "Tab / h / l", "Switch construction category", true),
    ("CONSTRUCTION", ";", "Toggle unavailable constructions", true),
    ("CONSTRUCTION", "< / >", "Scroll stage info", true),
    ("CONSTRUCTION", "/ or f", "Filter constructions", true),
    ("CONSTRUCTION", "r", "Reset filter", true),
    ("CONSTRUCTION", "Enter", "Construct (choose adjacent tile)", true),
    ("ZONES_MANAGER", "a", "Add zone", true),
    ("ZONES_MANAGER", "p", "Add personal zone", true),
    ("ZONES_MANAGER", "r", "Remove zone", true),
    ("ZONES_MANAGER", "= / +", "Move zone up", true),
    ("ZONES_MANAGER", "-", "Move zone down", true),
    ("ZONES_MANAGER", "m", "Show zone on map", true),
    ("ZONES_MANAGER", "t", "Toggle zone display", true),
    ("ZONES_MANAGER", "e", "Enable zone", true),
    ("ZONES_MANAGER", "d", "Disable zone", true),
    ("ZONES_MANAGER", "z", "Enable personal zones", true),
    ("ZONES_MANAGER", "x", "Disable personal zones", true),
    ("ZONES_MANAGER", "s", "Show all zones / hide distant zones", true),
    ("ZONES_MANAGER", "Enter", "Edit zone", true),
    // CHANGE_FACTION (F) is registered only in CDDA
    // debug_mode (game.cpp zones_manager); listed
    // honestly as not implemented in normal play.
    ("ZONES_MANAGER", "F", "Change shown faction (debug only)", false),
    // Slice 8 manager contexts (keybindings.json
    // AUTO_PICKUP / SAFEMODE / AUTO_NOTES /
    // DISTRACTION_MANAGER / COLORS).
    ("AUTO_PICKUP", "a", "Add rule", true),
    ("AUTO_PICKUP", "r", "Remove rule", true),
    ("AUTO_PICKUP", "c", "Copy rule", true),
    ("AUTO_PICKUP", "m", "Swap rule global/character", true),
    ("AUTO_PICKUP", "e", "Enable rule", true),
    ("AUTO_PICKUP", "d", "Disable rule", true),
    ("AUTO_PICKUP", "= / +", "Move rule up", true),
    ("AUTO_PICKUP", "-", "Move rule down", true),
    ("AUTO_PICKUP", "t", "Test rule", true),
    ("AUTO_PICKUP", "s", "Switch auto pickup option", true),
    ("AUTO_PICKUP", "Tab", "Switch global/character tab", true),
    ("AUTO_PICKUP", "Enter", "Edit rule / toggle include-exclude", true),
    ("SAFEMODE", "~ / `", "Add default ruleset", true),
    ("SAFEMODE", "a", "Add rule", true),
    ("SAFEMODE", "r", "Remove rule", true),
    ("SAFEMODE", "c", "Copy rule", true),
    ("SAFEMODE", "m", "Swap rule global/character", true),
    ("SAFEMODE", "e", "Enable rule", true),
    ("SAFEMODE", "d", "Disable rule", true),
    ("SAFEMODE", "= / +", "Move rule up", true),
    ("SAFEMODE", "-", "Move rule down", true),
    ("SAFEMODE", "t", "Test rule", true),
    ("SAFEMODE", "s", "Switch safe mode option", true),
    ("SAFEMODE", "Tab", "Switch global/character tab", true),
    ("SAFEMODE", "Enter", "Edit rule column", true),
    ("AUTO_NOTES", "e", "Enable map extra note", true),
    ("AUTO_NOTES", "d", "Disable map extra note", true),
    ("AUTO_NOTES", "s", "Switch auto note option", true),
    ("AUTO_NOTES", "=", "Change map extra character", true),
    ("AUTO_NOTES", "Tab", "Switch character/global tab", true),
    ("AUTO_NOTES", "Enter", "Toggle map extra note", true),
    ("DISTRACTION_MANAGER", "Enter / Left / Right", "Toggle distraction", true),
    ("COLORS", "r", "Remove custom color", true),
    ("COLORS", "t", "Load template", true),
    ("COLORS", "c", "Load base colors", true),
    ("COLORS", "Enter", "Edit custom color", true),
];

/// A text filter with CDDA's FILTER edit shape (shared
/// by Help and ListItems; the selector/log filters
/// predate it and keep their own fields): `/` or `f`
/// opens entry on the committed text, typing filters
/// live, Enter commits, Esc while editing clears and
/// exits entry (CDDA HELP_KEYBINDINGS filter status,
/// input_context.cpp display_menu), `r`/`R` resets a
/// committed filter (RESET_FILTER).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextFilter {
    pub committed: String,
    pub edit: Option<String>,
}

impl TextFilter {
    /// The text the list filters on right now.
    pub fn effective(&self) -> &str {
        self.edit.as_deref().unwrap_or(&self.committed)
    }
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }
    /// One key while editing. Returns true when consumed
    /// (the caller resets its cursor on any change).
    pub fn apply_edit_key(&mut self, key_code: i32) -> bool {
        match key_code {
            k if k == KEY_ENTER => {
                self.committed = self.edit.take().unwrap_or_default();
                true
            }
            k if k == KEY_ESCAPE => {
                // CDDA: QUIT in filter status clears the
                // filter and returns to the list.
                self.edit = None;
                self.committed.clear();
                true
            }
            k if k == KEY_BACKSPACE => {
                if let Some(edit) = &mut self.edit {
                    edit.pop();
                }
                true
            }
            k if (32..127).contains(&k) => {
                if let (Some(edit), Some(ch)) =
                    (&mut self.edit, char::from_u32(k as u32))
                {
                    edit.push(ch);
                }
                true
            }
            _ => false,
        }
    }
    /// Open entry (`/` / `f` / `F`, the FILTER binding).
    pub fn open_edit(&mut self) -> bool {
        self.edit = Some(self.committed.clone());
        true
    }
    /// RESET_FILTER (`r` / `R`).
    pub fn reset(&mut self) -> bool {
        if self.committed.is_empty() {
            false
        } else {
            self.committed.clear();
            true
        }
    }
    /// Case-insensitive substring match (every token).
    pub fn matches(&self, haystack: &str) -> bool {
        let text = self.effective().to_lowercase();
        if text.is_empty() {
            return true;
        }
        let hay = haystack.to_lowercase();
        text.split_whitespace().all(|t| hay.contains(t))
    }
}

/// One ListItems row (slice 1): a visible ground stack
/// or creature, world-built from real state (visible
/// tiles only, MAX_VIEW_DISTANCE — CDDA
/// `list_items_monsters` verifies visibility per entry).
#[derive(Debug, Clone, Default)]
pub struct UiListEntry {
    pub name: String,
    pub count: u16,
    /// Chebyshev distance (CDDA `rl_dist`).
    pub distance: i32,
    /// Short direction from the player ("NE", "W", ...;
    /// "" on the player's tile).
    pub direction: String,
    pub pos: [i32; 3],
    /// Item category id (items; "" for monsters).
    pub category: String,
    /// Examine detail: def description when the defs
    /// carry one, else "" (never invented prose).
    pub description: String,
}

/// ListItems sort modes (CDDA `list_item_sort_mode`
/// cycle on `s`: DISTANCE -> NAME -> CATEGORY_DISTANCE
/// -> CATEGORY_NAME -> DISTANCE, game.cpp list_items).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListSort {
    #[default]
    Distance,
    Name,
    CategoryDistance,
    CategoryName,
}

impl ListSort {
    pub fn next(self) -> ListSort {
        match self {
            ListSort::Distance => ListSort::Name,
            ListSort::Name => ListSort::CategoryDistance,
            ListSort::CategoryDistance => ListSort::CategoryName,
            ListSort::CategoryName => ListSort::Distance,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ListSort::Distance => "distance",
            ListSort::Name => "name",
            ListSort::CategoryDistance => "category, distance",
            ListSort::CategoryName => "category, name",
        }
    }
}

/// Which ListItems tab is up (CDDA `vmenu_show_items`;
/// Tab / NEXT_TAB switches).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListTab {
    #[default]
    Items,
    Monsters,
}

/// Where Options returns on Esc/`q` (slice 1): the
/// MainMenu Settings tab when opened from there (the
/// pre-slice-1 behaviour), Gameplay when opened in-game
/// (action menu / palette) — never stranded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OptionsOrigin {
    #[default]
    MainMenu,
    Gameplay,
}

/// One side of the compare screen (slice 2): the real
/// def fields the sim carries for an item — from a carried
/// row (`UiItemRow`) or a recipe result (`CraftRecipe`).
/// Fields CDDA's item info shows that defs do not carry
/// (melee damage/to-hit, armor protection values) are
/// absent here and named on the screen, never invented.
#[derive(Debug, Clone, Default)]
pub struct CompareItem {
    pub name: String,
    pub count: u16,
    pub category: String,
    pub weight_g: u64,
    pub volume_ml: u64,
    pub length_mm: u64,
    pub price_cents: Option<i64>,
    pub materials: Vec<String>,
    pub description: String,
    pub worn: bool,
    pub wielded: bool,
    /// Slice 2b: condition damage + Classic property
    /// lines (recipe results are undamaged).
    pub damage: i32,
    pub props: Vec<String>,
}

impl CompareItem {
    fn from_row(row: &UiItemRow, category_name: String) -> CompareItem {
        CompareItem {
            name: row.name.clone(),
            count: row.count,
            category: category_name,
            weight_g: row.weight_g,
            volume_ml: row.volume_ml,
            length_mm: row.length_mm,
            price_cents: row.price_cents,
            materials: row.materials.clone(),
            description: row.description.clone(),
            worn: row.worn,
            wielded: row.wielded,
            damage: row.damage,
            props: row.props.clone(),
        }
    }
    fn from_recipe(r: &CraftRecipe) -> CompareItem {
        CompareItem {
            name: r.result_name.clone(),
            count: 1,
            category: r.item_category.clone().unwrap_or_default(),
            weight_g: r.weight_g.unwrap_or(0),
            volume_ml: r.volume_ml.unwrap_or(0),
            length_mm: r.length_mm.unwrap_or(0),
            price_cents: r.price_cents,
            materials: r.materials.clone(),
            description: r.description.clone(),
            worn: false,
            wielded: false,
            damage: 0,
            props: r.props.clone(),
        }
    }
}

/// Where compare returns on Esc (slice 2): the menu that
/// opened it, with that menu's cursor restored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompareOrigin {
    #[default]
    Gameplay,
    Inventory,
    Crafting,
}

impl CompareOrigin {
    fn state(self) -> UiState {
        match self {
            CompareOrigin::Gameplay => UiState::Gameplay,
            CompareOrigin::Inventory => UiState::Inventory,
            CompareOrigin::Crafting => UiState::Crafting,
        }
    }
}

/// One related-recipes row (slice 2): a section heading
/// (`recipe_idx` None) or a recipe in that section.
#[derive(Debug, Clone)]
pub struct RelatedRow {
    pub section: &'static str,
    pub label: String,
    pub recipe_idx: Option<usize>,
}

/// One action-menu row (slice 1).
#[derive(Debug, Clone)]
pub struct ActionMenuEntry {
    pub label: String,
    /// Key hint shown at the right ("" for categories).
    pub key_hint: String,
    pub kind: ActionMenuKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionMenuKind {
    Category(usize),
    Action(PaletteAction),
    Back,
}

/// Action-menu categories and their entries, in CDDA
/// `handle_action_menu` order (action.cpp: Look /
/// Interact / Inventory / Combat / Craft / Info /
/// Misc), restricted to actions the sim actually
/// implements — an entry exists only if its key does
/// (unimplemented CDDA actions are a declared gap, not
/// listed-and-faked). Each entry executes by replaying
/// its key through the world's dispatch, exactly as
/// the palette does.
pub const ACTION_CATEGORIES: &[(&str, &[(&str, char)])] = &[
    (
        "Look",
        &[
            ("Look around", ';'),
            ("List all items around the player", 'V'),
            ("View map", 'm'),
        ],
    ),
    (
        "Interact",
        &[
            ("Examine nearby terrain or furniture", 'e'),
            ("Open door", 'o'),
            ("Close door", 'c'),
            ("Smash nearby terrain", 's'),
            ("Pick up items from one nearby tile", 'g'),
        ],
    ),
    (
        "Inventory",
        &[
            ("Open inventory", 'i'),
            ("Advanced Inventory Manager", '/'),
            ("Compare items", 'I'),
            ("Drop item", 'd'),
            ("Drop item to adjacent tile", 'D'),
            ("Wield", 'w'),
            ("Wear item", 'W'),
            ("Take off worn item", 'T'),
            ("Consume item (all items)", 'E'),
            ("Use item", 'a'),
            ("Read", 'R'),
            ("Disassemble items", '('),
            ("Sort armor", '+'),
        ],
    ),
    (
        "Combat",
        &[("Fire wielded item", 'f'), ("Throw item", 't')],
    ),
    (
        "Craft",
        &[("Craft items", '&'), ("Construct terrain", '*')],
    ),
    (
        "Info",
        &[
            ("View player info", '@'),
            ("View message log", 'P'),
            ("View missions", 'M'),
            ("View factions", '#'),
            ("Open diary / achievements / scores", ')'),
            ("View/activate bionics", 'p'),
            ("View/activate mutations", '['),
            ("View medical", 'N'),
            ("View body status", '{'),
        ],
    ),
    (
        "Misc",
        &[
            ("Wait for several minutes", '|'),
            ("Sleep", '$'),
            ("Control vehicle", '^'),
            ("Zones manager", 'Y'),
        ],
    ),
];

/// One line of the look-around tile panel (Lane P5), with
/// its CDDA colour role: `print_all_tile_info` (0.I-1
/// game.cpp) prints the area name in yellow, terrain /
/// furniture names in white, prose and computed fields in
/// light gray, and `Impassable` in light red. The world
/// builds the lines (it owns the defs and the tile); the
/// renderer wraps and colours them.
#[derive(Debug, Clone, Default)]
pub struct LookLine {
    pub text: String,
    pub kind: LookLineKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LookLineKind {
    /// The place/area name (c_yellow).
    Area,
    /// A terrain/furniture name (c_white).
    Name,
    /// Prose and computed fields (c_light_gray).
    #[default]
    Body,
    /// `Impassable` (c_light_red).
    Warn,
}

/// The extended description's four tab texts (Lane P5):
/// the world builds each tab's line list for the look
/// cursor's tile, in `extended_description_window`'s shape
/// (0.I-1 ui_extended_description.cpp + mapdata.cpp) — an
/// `Origin:` line, `--` separators (rendered as rules), the
/// prose and yield blocks. An EMPTY list means "nothing of
/// that kind is seen here": the renderer substitutes
/// CDDA's own fallback sentence for the tab, and the
/// default-tab choice (creature, else furniture, else
/// vehicle, else terrain) reads the same emptiness.
#[derive(Debug, Clone, Default)]
pub struct UiDescTabs {
    pub creature: Vec<String>,
    pub furniture: Vec<String>,
    pub terrain: Vec<String>,
    pub vehicle: Vec<String>,
}

/// The extended description's tabs, in CDDA's
/// `description_target` order (the NEXT_TAB cycle order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescTab {
    Creature,
    Furniture,
    Terrain,
    Vehicle,
}

impl DescTab {
    pub const ALL: [DescTab; 4] = [
        DescTab::Creature,
        DescTab::Furniture,
        DescTab::Terrain,
        DescTab::Vehicle,
    ];

    /// The tab-bar title, with CDDA's key letter (the
    /// EXTENDED_DESCRIPTION context binds c/f/t/v).
    pub fn title(&self) -> &'static str {
        match self {
            DescTab::Creature => "[c] Creature",
            DescTab::Furniture => "[f] Furniture",
            DescTab::Terrain => "[t] Terrain",
            DescTab::Vehicle => "[v] Vehicle/Appliance",
        }
    }

    /// Plain tab name (Modern: no key letters, Joey
    /// 2026-12-08 — mouse-navigated, keys still work).
    pub fn name(&self) -> &'static str {
        match self {
            DescTab::Creature => "Creature",
            DescTab::Furniture => "Furniture",
            DescTab::Terrain => "Terrain",
            DescTab::Vehicle => "Vehicle/Appliance",
        }
    }

    pub fn key(&self) -> char {
        match self {
            DescTab::Creature => 'c',
            DescTab::Furniture => 'f',
            DescTab::Terrain => 't',
            DescTab::Vehicle => 'v',
        }
    }

    pub fn next(&self) -> DescTab {
        match self {
            DescTab::Creature => DescTab::Furniture,
            DescTab::Furniture => DescTab::Terrain,
            DescTab::Terrain => DescTab::Vehicle,
            DescTab::Vehicle => DescTab::Creature,
        }
    }

    /// The tab's lines from the view's tab texts.
    pub fn lines<'a>(&self, tabs: &'a UiDescTabs) -> &'a [String] {
        match self {
            DescTab::Creature => &tabs.creature,
            DescTab::Furniture => &tabs.furniture,
            DescTab::Terrain => &tabs.terrain,
            DescTab::Vehicle => &tabs.vehicle,
        }
    }

    /// CDDA's sentence for a tab with nothing to describe.
    pub fn empty_text(&self) -> &'static str {
        match self {
            DescTab::Creature => "You do not see any creature here.",
            DescTab::Furniture => "You do not see any furniture here.",
            DescTab::Terrain => "You can't see the terrain here.",
            DescTab::Vehicle => "You can't see vehicles or appliances here.",
        }
    }
}

/// The extended description's tab-bar spans: (tab, first
/// column, one past the last column) — titles laid out
/// from column 0 with two-space gaps, as CDDA's tab bar
/// renders them. Shared by the renderer and the click
/// hit-test so the two cannot drift.
fn desc_tab_spans() -> Vec<(DescTab, usize, usize)> {
    let mut spans = Vec::new();
    let mut col = 0usize;
    for tab in DescTab::ALL {
        let end = col + tab.title().chars().count();
        spans.push((tab, col, end));
        col = end + 2;
    }
    spans
}

/// Modern tab spans (slice 6): plain names from col 2.
fn desc_tab_spans_modern() -> Vec<(DescTab, usize, usize)> {
    let mut spans = Vec::new();
    let mut col = 2usize;
    for tab in DescTab::ALL {
        let end = col + tab.name().chars().count();
        spans.push((tab, col, end));
        col = end + 3;
    }
    spans
}

/// Character tabs (slice 4): CDDA PLAYER_INFO's seven, in
/// order, with CDDA's tab keys (capability map CHA-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterTab {
    Stats,
    Encumbrance,
    Skills,
    Traits,
    Bionics,
    Effects,
    Proficiencies,
}
impl CharacterTab {
    pub const ALL: [CharacterTab; 7] = [
        CharacterTab::Stats,
        CharacterTab::Encumbrance,
        CharacterTab::Skills,
        CharacterTab::Traits,
        CharacterTab::Bionics,
        CharacterTab::Effects,
        CharacterTab::Proficiencies,
    ];
    pub fn name(self) -> &'static str {
        match self {
            CharacterTab::Stats => "Stats",
            CharacterTab::Encumbrance => "Encumbrance",
            CharacterTab::Skills => "Skills",
            CharacterTab::Traits => "Traits",
            CharacterTab::Bionics => "Bionics",
            CharacterTab::Effects => "Effects",
            CharacterTab::Proficiencies => "Proficiencies",
        }
    }
    pub fn slug(self) -> &'static str {
        match self {
            CharacterTab::Stats => "stats",
            CharacterTab::Encumbrance => "encumbrance",
            CharacterTab::Skills => "skills",
            CharacterTab::Traits => "traits",
            CharacterTab::Bionics => "bionics",
            CharacterTab::Effects => "effects",
            CharacterTab::Proficiencies => "proficiencies",
        }
    }
    pub fn key(self) -> char {
        match self {
            CharacterTab::Stats => 'w',
            CharacterTab::Encumbrance => 'e',
            CharacterTab::Skills => 'r',
            CharacterTab::Traits => 't',
            CharacterTab::Bionics => 'x',
            CharacterTab::Effects => 'c',
            CharacterTab::Proficiencies => 'v',
        }
    }
    pub fn index(self) -> usize { self as usize }
    pub fn from_index(i: usize) -> CharacterTab { CharacterTab::ALL[i % 7] }
}

/// One worn item's armor portions (slice 4 Encumbrance):
/// real def data (`ArmorPortion`), world-built.
#[derive(Debug, Clone, Default)]
pub struct UiArmorPortion {
    pub covers: Vec<String>,
    pub coverage: Option<i32>,
    pub encumbrance_min: Option<i32>,
    pub encumbrance_max: Option<i32>,
    pub material_thickness: Option<f32>,
}
#[derive(Debug, Clone, Default)]
pub struct UiWornArmor {
    pub name: String,
    pub portions: Vec<UiArmorPortion>,
}

/// Character-screen data (slice 4): every value is real
/// sim state. Skills/worn-armor are filled only while
/// Character is open; vitals/power/lists are cheap clones
/// filled always so the sidebar reads the same state.
#[derive(Debug, Clone, Default)]
pub struct UiCharacterView {
    pub skills: Vec<(String, i32)>,
    pub worn_armor: Vec<UiWornArmor>,
    pub traits: Vec<crate::world::CharacterEntry>,
    pub bionics: Vec<crate::world::BionicEntry>,
    pub effects: Vec<crate::world::EffectEntry>,
    pub proficiencies: Vec<crate::world::ProficiencyEntry>,
    pub vitals: crate::world::PlayerVitals,
    pub power: (i64, i64),
    pub moon_phase: String,
}

/// One line of a Character section. `part` marks a
/// body-part row (clickable / j-k selectable); `hp` is
/// the part's exact HP for bars.
#[derive(Debug, Clone)]
pub struct CharacterLine {
    pub text: String,
    pub part: Option<usize>,
    pub hp: Option<i32>,
}
impl CharacterLine {
    fn plain(text: String) -> Self { CharacterLine { text, part: None, hp: None } }
}
#[derive(Debug, Clone)]
pub struct CharacterSection {
    pub key: String,
    pub title: String,
    pub lines: Vec<CharacterLine>,
}

/// Per-part encumbrance computed from worn armor defs:
/// the summed def range (min..max) over portions
/// covering the part, plus how many covering portions
/// carry no encumbrance values in defs (data gap count).
#[derive(Debug, Clone, Copy, Default)]
pub struct PartEncumbrance {
    pub min: i32,
    pub max: i32,
    pub unknown_portions: usize,
    pub portions: usize,
}

/// Map a def `covers` id to the sim's six-part index.
/// Hands/feet/eyes/mouth are not in the six-part model.
pub fn body_part_index(cover: &str) -> Option<usize> {
    match cover {
        "head" => Some(crate::world::BP_HEAD),
        "torso" => Some(crate::world::BP_TORSO),
        "arm_l" => Some(crate::world::BP_L_ARM),
        "arm_r" => Some(crate::world::BP_R_ARM),
        "leg_l" => Some(crate::world::BP_L_LEG),
        "leg_r" => Some(crate::world::BP_R_LEG),
        _ => None,
    }
}

pub fn character_encumbrance(view: &UiView) -> [PartEncumbrance; 6] {
    let mut out = [PartEncumbrance::default(); 6];
    for item in &view.character.worn_armor {
        for portion in &item.portions {
            for cover in &portion.covers {
                if let Some(part) = body_part_index(cover) {
                    out[part].portions += 1;
                    match (portion.encumbrance_min, portion.encumbrance_max) {
                        (Some(lo), Some(hi)) => { out[part].min += lo; out[part].max += hi; }
                        (Some(v), None) | (None, Some(v)) => { out[part].min += v; out[part].max += v; }
                        (None, None) => out[part].unknown_portions += 1,
                    }
                }
            }
        }
    }
    out
}

/// Everything the renderer needs from the world, as plain data
/// (the world assembles it; ui.rs never touches world state).
/// Targeting panel data (slice 6): the real facts the
/// sim knows about the current throw/shot — weapon or
/// thrown item, compatible carried ammo stacks with the
/// selected one marked, firing mode, cursor distance and
/// whether it is inside the shared range cap. Slice 9
/// adds the aim session facts (Classic panel only; the
/// Modern targeting document/grid does not read them).
#[derive(Debug, Clone, Default)]
pub struct UiTargetView {
    pub throw_item: Option<String>,
    pub gun_name: Option<String>,
    /// (display name, count, selected) per compatible
    /// carried ammo stack, carried order.
    pub ammo: Vec<(String, u16, bool)>,
    /// "Single" or "Burst (3)".
    pub mode: String,
    pub burst: bool,
    /// Cursor distance in tenths of a tile.
    pub distance_tenths: i32,
    pub max_range: i32,
    pub in_range: bool,
    /// Visible creatures in range (CDDA panel_cursor_info
    /// "Targets: N").
    pub targets: usize,
    pub snap_to_target: bool,
    pub shifting_view: bool,
    /// Aim facts (Fire targeting only; None for throw,
    /// which has no aim actions upstream).
    pub aim: Option<UiAimView>,
}

/// Aim session facts for the Classic targeting panel
/// (slice 9; model in aim.rs): CDDA's Recoil band and
/// Steadiness percentage, the declared dispersion and
/// exact hit chance, and turns-to-fire per aim type
/// (CDDA print_ranged_chance's Regular/Careful/Precise
/// rows, in sim turns).
#[derive(Debug, Clone, Default)]
pub struct UiAimView {
    pub recoil_word: String,
    pub steadiness_pct: i32,
    pub dispersion: i32,
    pub hit_pct: i32,
    pub confidence: String,
    /// (label, key, turns to fire incl. the fire turn).
    pub aim_rows: Vec<(String, char, u32)>,
}

/// One mission row for the Missions screen (slice 5;
/// world-built from missions.rs state).
#[derive(Debug, Clone)]
pub struct UiMission {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub origin: String,
    pub faction_name: String,
    pub target: String,
    pub reward: String,
    pub status: crate::missions::MissionStatus,
    pub deadline_label: Option<String>,
    pub finished_label: Option<String>,
}

/// One diary page for the Diary screen (slice 5).
#[derive(Debug, Clone)]
pub struct UiDiaryPage {
    /// CDDA head text: "Entry: i/n, <date>".
    pub head: String,
    pub date_label: String,
    pub text: String,
    pub changes: Vec<String>,
}

/// Diary + scores data (slice 5; only built while the
/// Diary or Scores state is up).
#[derive(Debug, Clone)]
pub struct UiDiary {
    pub owner: String,
    pub pages: Vec<UiDiaryPage>,
    /// (date label, text), oldest first.
    pub events: Vec<(String, String)>,
    pub kills: Vec<(String, u32)>,
    pub total_kills: u32,
    pub crafts: u32,
    pub missions_completed: u32,
    pub missions_failed: u32,
    pub missions_active: usize,
    pub days_survived: i64,
}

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
    /// Message-log records, oldest first (Lane P6: records
    /// with game-time stamps and classes — the dialog
    /// renders them; the sidebar tail prints the bare text
    /// with the repeat suffix).
    pub messages: Vec<UiMessage>,
    /// Main menu (MainMenu state only, Lane P6): the MOTD
    /// text from the registry meta, or None when the defs
    /// predate the import.
    pub motd: Option<String>,
    /// Main menu: the credits text from the registry meta.
    pub credits: Option<String>,
    /// Main menu: the ASCII title art lines (colour tags
    /// kept), empty when the defs predate the import.
    pub title_art: Vec<String>,
    /// Main menu: today's tip of the day (the world picks
    /// one from the registry corpus by game day).
    pub tip: Option<String>,
    /// Look-around tile panel lines (world-built; only read
    /// in the LookAround state). Lane P5: CDDA's
    /// `print_all_tile_info` content — area/terrain/furniture
    /// names, prose descriptions, concealment, features,
    /// move cost, lighting, occupants, vehicle, items.
    pub look_lines: Vec<LookLine>,
    /// Extended-description tab texts for the look cursor's
    /// tile (world-built; read in the LookAround and
    /// ExtendedDesc states — the default tab is chosen when
    /// the screen opens).
    pub look_desc: UiDescTabs,
    /// Item stacks on the player's own tile as (display name,
    /// count) — the Pickup selector's plain rows (Lane M1).
    /// Since Parity P3 (decision D4=A) the ground model is a
    /// per-tile list of stacks, so this holds EVERY stack on
    /// the tile, in pile order (last = top); the pre-P3
    /// one-stack honesty note is retired with the lossy model
    /// it described.
    pub ground_items: Vec<(String, u16)>,
    /// Parity P3: rich rows parallel to `ground_items` (same
    /// order) — per-unit weight/volume/length + category id,
    /// for the Pickup window's columns and grouping.
    pub ground_rows: Vec<UiItemRow>,
    /// Parity P3: rich rows parallel to `carried` (same
    /// order) — the Inventory / Drop windows' data.
    pub carried_rows: Vec<UiItemRow>,
    /// Lane M2: the wielded stack's display name (the
    /// sidebar's wield line, map S6), or None for empty
    /// hands.
    pub wielded_name: Option<String>,
    /// Lane M2: the worn set's display names, in worn
    /// order — the inventory/drop windows' worn pane (map
    /// I2/Dp3) and the extended description's Wearing line.
    pub worn_names: Vec<String>,
    /// Lane M2: the verb selector's rows — the eligible
    /// carried stacks for the Ui's current verb, built by
    /// the world from its eligibility computation (the same
    /// computation the confirm path re-runs). The Wield
    /// selector's first row is the empty-hands entry
    /// ("Nothing", empty category: it renders ungrouped,
    /// above the category groups).
    pub verb_rows: Vec<UiItemRow>,
    /// Lane M2: the item-action menu's entries for the
    /// menu's item (world-computed; only read in the
    /// ItemAction state).
    pub action_entries: Vec<ActionEntry>,
    /// Lane M2: the wait/sleep picker's entries (only read
    /// in the WaitMenu state).
    pub wait_entries: Vec<WaitEntry>,
    /// Slice 6: targeting panel data (only in Targeting).
    pub target: Option<UiTargetView>,
    /// Parity P3: the item-category table as (id, display
    /// name, sort_rank) — CDDA's grouping order for the
    /// inventory-family windows (ascending sort_rank).
    pub item_categories: Vec<(String, String, i32)>,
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
    /// `PICKUP_RANGE` = 6, square, same level — since Parity
    /// P3 every stack on each tile counts; see
    /// `World::ui_view`).
    pub craft_have: HashMap<String, u32>,
    /// Parity P4: best available level per tool quality id,
    /// over the same carried+nearby set as `craft_have`.
    pub craft_qualities: HashMap<String, i32>,
    /// Parity P4: the player stands on a BLANK-lit tile —
    /// CDDA's "too dark to craft" input (its crafting light
    /// check reads the player's own tile).
    pub craft_too_dark: bool,
    /// The skill model (Joey 2026-12-08): the player's
    /// skill levels by skill id, filled by the world only
    /// while the Crafting state is up. Absent id = level 0
    /// (the baseline every skill starts at).
    pub craft_skills: HashMap<String, i32>,
    /// Slice 4 Character data (see `UiCharacterView`).
    pub character: UiCharacterView,
    /// ListItems rows (slice 1; only built while the
    /// ListItems state is up): visible ground stacks and
    /// visible creatures, world-built.
    pub nearby_items: Vec<UiListEntry>,
    pub nearby_monsters: Vec<UiListEntry>,
    /// Repair selector data (slice 2b; only built while
    /// RepairSelect is up): candidate rows, the tool's
    /// name, and CDDA's "Skill used: X (n)" hint part.
    pub repair_rows: Vec<RepairRow>,
    pub repair_tool_name: String,
    pub repair_skill_line: String,
    /// Volume capacity accounting (slice 3): used /
    /// capacity ml under the declared model (world.rs).
    /// Classic inventory header + advinv panes read these.
    pub volume_used_ml: u64,
    pub volume_capacity_ml: u64,
    /// Advanced-inventory pane data (slice 3; only built
    /// while AdvancedInventory is up).
    pub adv_panes: [AdvPaneView; 2],
    /// Examine-contents overlay (slice 3; built while the
    /// Ui's contents overlay is open).
    pub contents: Option<ContentsView>,
    /// Overmap publish (slice 4; only built while the
    /// Overmap state is up): derived cells with sprite
    /// ids + overlays (overmap.rs).
    pub overmap: Option<crate::overmap::OvermapView>,
    /// Missions rows (slice 5; only built while the
    /// Missions state is up), all statuses in add order;
    /// the screen filters by tab.
    pub missions: Vec<UiMission>,
    /// Current objective mission id, if set.
    pub mission_objective: Option<u32>,
    /// OTHER FACTIONS rows (slice 5; only built while
    /// the Factions state is up): known factions other
    /// than your_followers, name-sorted.
    pub factions: Vec<crate::factions::Faction>,
    /// Diary/scores data (slice 5).
    pub diary: Option<UiDiary>,
    /// Bionics rows (slice 6; only built while Bionics
    /// is up), install order; the screen tabs/sorts.
    pub bionics: Vec<UiBionicRow>,
    /// Carried fuel for installed fueled bionics
    /// (slice 6): (item name, fuel material, units).
    pub bionic_fuel: Vec<(String, String, u16)>,
    /// Mutation rows (slice 6; only built while
    /// Mutations is up), add order; player_display=false
    /// defs are filtered world-side (CDDA hides them).
    pub mutations: Vec<UiMutationRow>,
    /// Worn rows in worn order (slice 6; built while
    /// SortArmor/Medical/BodyStatus is up).
    pub worn_rows: Vec<UiWornRow>,
    /// Per-part summary (slice 6; Medical/BodyStatus/
    /// SortArmor): HP, worn covering, coverage,
    /// encumbrance, protection averages.
    pub part_rows: Vec<UiPartRow>,
    /// Construction data (slice 7; only built while
    /// Construction is up): category tabs + group/stage
    /// rows with availability (construction.rs).
    pub construction: crate::construction::UiConstruction,
    /// Zone rows (slice 7; only built while Zones is
    /// up), manager order, ALL zones (the screen applies
    /// the shown/distant filter so SHOW_ALL_ZONES is a
    /// view toggle).
    pub zones: Vec<UiZoneRow>,
    /// Zone-type picker rows (slice 7): visible types
    /// name-sorted (clzones.cpp query_type), personal
    /// flag carried for the personal picker.
    pub zone_types: Vec<UiZoneTypeRow>,
    /// Manager data (slice 8; only built while a manager
    /// state is up): clones of the world-owned manager
    /// states (managers.rs). Colors state is Ui-owned
    /// (global config, like menu style) and not here.
    pub managers: UiManagerView,
}

/// Slice-8 manager view data: the world-owned states,
/// cloned per publish while a manager is up (small).
#[derive(Debug, Clone, Default)]
pub struct UiManagerView {
    pub autopickup: crate::managers::AutoPickupState,
    pub safemode: crate::managers::SafemodeState,
    pub autonotes: crate::managers::AutoNotesState,
    pub distractions: crate::managers::DistractionState,
}

/// One Zones-manager row (slice 7): a real zone joined
/// with its type def, world-built.
#[derive(Debug, Clone, Default)]
pub struct UiZoneRow {
    pub id: u32,
    pub type_id: String,
    pub type_name: String,
    pub name: String,
    pub enabled: bool,
    pub personal: bool,
    pub displayed: bool,
    pub is_vehicle: bool,
    /// Absolute rect (personal resolved vs the player).
    pub start: [i32; 3],
    pub end: [i32; 3],
    pub center: [i32; 3],
    /// trig_dist to center + short direction (CDDA's
    /// manager columns).
    pub distance: i32,
    pub direction: String,
    /// Options pane rows (get_descriptions shape).
    pub options: Vec<(String, String)>,
    pub has_options: bool,
}

/// One zone-type picker row (slice 7).
#[derive(Debug, Clone, Default)]
pub struct UiZoneTypeRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub can_be_personal: bool,
}

/// One Bionics-screen row (slice 6): installed entry
/// joined with its def (bionics.cpp bionic_data).
/// Costs/capacity are joules.
#[derive(Debug, Clone, Default)]
pub struct UiBionicRow {
    /// Index into `player_bionics` (execution identity).
    pub index: usize,
    pub id: String,
    pub name: String,
    pub description: String,
    pub invlet: char,
    pub powered: bool,
    pub activatable: bool,
    pub toggled: bool,
    pub fueled: bool,
    pub act_j: i64,
    pub deact_j: i64,
    pub react_j: i64,
    pub trigger_j: i64,
    pub charge_time_s: i64,
    pub capacity_j: i64,
    pub fuel_options: Vec<String>,
    pub fuel_efficiency: f32,
    pub show_sprite: bool,
    pub safe_fuel: bool,
    pub auto_start: bool,
    /// No def in the imported table (scene-seeded id the
    /// corpus does not know): shown honestly, activation
    /// refuses by name.
    pub def_missing: bool,
}

/// One Mutations-screen row (slice 6): trait entry
/// joined with its mutation def.
#[derive(Debug, Clone, Default)]
pub struct UiMutationRow {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub description: String,
    pub invlet: char,
    pub powered: bool,
    pub active: bool,
    pub cost: i32,
    pub kcal: bool,
    pub thirst: bool,
    pub sleepiness: bool,
    pub mana: bool,
    pub cooldown_s: i64,
    pub points: Option<i32>,
    pub starting_trait: bool,
    pub purifiable: bool,
    pub show_sprite: bool,
    pub def_missing: bool,
}

/// One worn piece for Sort Armor / body screens
/// (slice 6), in worn order.
#[derive(Debug, Clone, Default)]
pub struct UiWornRow {
    pub id: u32,
    pub string_id: String,
    pub name: String,
    /// Derived layer names (slice-2b data).
    pub layers: Vec<String>,
    /// Natural-order rank (defs::layer_rank of the
    /// outermost declared layer; NORMAL when none).
    pub layer_rank: i32,
    /// Effective covered parts (CHANGE_SIDE flip
    /// applied to arm/leg sides).
    pub covers: Vec<String>,
    pub hidden: bool,
    pub side_flipped: bool,
    /// Covers exactly one side of an arm/leg pair.
    pub sided: bool,
    pub invlet: Option<char>,
    /// INTEGRATED flag: cannot move/remove (CDDA).
    pub integrated: bool,
    pub warmth: Option<i32>,
    /// Slice-2b property lines for the info pane.
    pub props: Vec<String>,
}

/// One body part's summary (slice 6).
#[derive(Debug, Clone, Default)]
pub struct UiPartRow {
    pub name: String,
    pub hp: i32,
    /// Worn pieces covering this part, worn order.
    pub worn: Vec<String>,
    /// Mean coverage % of covering portions.
    pub coverage_avg: Option<i32>,
    /// Summed def encumbrance range.
    pub encumbrance: (i32, i32),
    /// Mean portion protection (bash/cut).
    pub protection_bash: Option<f32>,
    pub protection_cut: Option<f32>,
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
    /// Legacy full-frame list geometry: first list row (grid
    /// row) and the panel's inner left column. Since Parity
    /// P3 every list state has its own geometry (the family
    /// windows, crafting, the main menu); these remain as
    /// the generic click fallback's numbers.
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

/// One display line of an inventory-family window (Parity
/// P3): a category heading, or an item row carrying its
/// SOURCE index (position in the carried / ground list).
/// Headings are display furniture — the cursor walks item
/// rows only. Public since slice 2: the engine's Blitz
/// inventory document renders the same display model.
///
/// Collapsible sections (Joey, 2026-12-08): a heading
/// carries its category id, whether the section is
/// EFFECTIVELY collapsed in this display model (Modern
/// inventory only, and never while a `/` filter is active
/// — search overrides collapse), and the section's stack
/// count (shown in the collapsed heading). A collapsed
/// section's item rows are absent from the model, exactly
/// as a tab-filtered row is, so cursor, Enter, verbs and
/// both renderers agree on what is visible. Classic never
/// collapses: its headings always carry `collapsed: false`
/// and every row follows.
#[derive(Debug, Clone, PartialEq)]
pub enum SelRow {
    Heading {
        name: String,
        category: String,
        collapsed: bool,
        count: usize,
    },
    Item(usize),
}

/// Slice 2 (mockup 01): the Modern inventory's category
/// tabs, in tab order. Index 0 is All (no tab filter).
pub const INVENTORY_TABS: [&str; 7] = [
    "All", "Weapons", "Ammo", "Tools", "Food", "Clothing", "Books",
];

/// Which Modern inventory tab a CDDA category id belongs
/// to (mockup 01's tab set). Categories outside the tab
/// set (spare parts, containers, other, ...) show under
/// All only — the tabs are a filter, never a hiding place
/// for a capability: All always carries everything.
/// Transfer screen sides (FO4 rework, Joey 2026-12-08:
/// "Copy the interaction from fallout 4"). Modern Pickup /
/// Drop / DropAdjacent are one two-panel transfer screen:
/// left = MY INVENTORY, right = GROUND (the tile; for
/// DropAdjacent the chosen adjacent tile). Clicking /
/// Enter on a row moves it to the other side immediately
/// — no marks, no confirm step. Classic keeps CDDA's
/// mark-and-confirm selector untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferSide {
    Inventory,
    Ground,
}
impl TransferSide {
    pub fn index(self) -> usize {
        match self {
            TransferSide::Inventory => 0,
            TransferSide::Ground => 1,
        }
    }
    pub fn other(self) -> TransferSide {
        match self {
            TransferSide::Inventory => TransferSide::Ground,
            TransferSide::Ground => TransferSide::Inventory,
        }
    }
}

/// Transfer list sort (FO4 SORT footer button): alphabetical by
/// default (FO4's flat list), then heaviest stack, then
/// bulkiest stack. Category cycling (the ◀ ▶ at the panel
/// title) filters; sort orders within the filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferSort {
    Alpha,
    Weight,
    Volume,
}
impl TransferSort {
    pub fn name(self) -> &'static str {
        match self {
            TransferSort::Alpha => "Name",
            TransferSort::Weight => "Weight",
            TransferSort::Volume => "Volume",
        }
    }
    pub fn next(self) -> TransferSort {
        match self {
            TransferSort::Alpha => TransferSort::Weight,
            TransferSort::Weight => TransferSort::Volume,
            TransferSort::Volume => TransferSort::Alpha,
        }
    }
}

/// The amount popup (Joey 2026-12-09: "There should be an
/// option to take a specific amount. That should open up a
/// pop up window where you can choose the amount to
/// take"): the explicit "Take amount…"/"Drop amount…"
/// option (detail-pane button, footer A) AMOUNT, or the
/// `a` key) opens it for a stack of more than one — whole
/// stack default, [-]/[+] steppers, 1/Half/All quick
/// choices, digits type an amount, Enter/click confirms,
/// Esc cancels. Plain click/Enter transfer is the fast
/// path and moves the whole stack immediately. `source`
/// is the stack's index in its side's source list, captured
/// at open; nothing mutates while the popup is up, so it
/// cannot go stale. `typed` is the digit-entry buffer.
#[derive(Debug, Clone)]
pub struct TransferPrompt {
    pub side: TransferSide,
    pub source: usize,
    pub qty: usize,
    pub count: usize,
    pub name: String,
    pub typed: Option<usize>,
}
impl TransferPrompt {
    /// "Take" from the ground side, "Drop" from inventory.
    pub fn verb(&self) -> &'static str {
        match self.side {
            TransferSide::Ground => "Take",
            TransferSide::Inventory => "Drop",
        }
    }
}

/// What a grid-mirror click asked the world to execute
/// (clicks are Ui-side; execution is rules). Consumed by
/// the world's mouse path right after `apply_click`.
/// Slice 6: a Modern grid-click execution request for
/// the remaining menus — the transfer_click shape. The
/// world drains it after the click and runs the same
/// rules path as the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemainingClick {
    /// Action-menu entry click (slice 1): execute entry
    /// index through the same path as Enter on it.
    ActionMenuEntry(usize),
    BlindThrow,
    ConfirmTarget,
    SwitchAmmo,
    SwitchMode,
    WaitEntry(usize),
    /// Repair selector: clicking the selected row
    /// confirms the repair (slice 2b).
    RepairConfirm,
    /// Advanced inventory: clicking the selected row
    /// moves a single item (slice 3).
    AdvMoveSingle,
    /// Missions: clicking the selected ACTIVE row sets
    /// it as current objective (CDDA double-click /
    /// CONFIRM; slice-2 mouse parity shape).
    MissionObjective(u32),
    /// Bionics/Mutations: clicking the selected row
    /// activates it (CONFIRM shape, slice 6).
    BionicToggle(usize),
    MutationToggle(usize),
    /// Construction: clicking the selected group confirms
    /// it (Enter shape, slice 7) — world arms the target
    /// prompt or refuses by name.
    ConstructionConfirm,
    /// Zones: clicking the selected zone opens its edit
    /// menu (Enter shape, slice 7).
    ZoneEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferClick {
    /// Transfer the focused row (or confirm the prompt) —
    /// the Enter path.
    Enter,
    /// TAKE ALL — the `r` path.
    TakeAll,
}

pub fn inventory_tab_for_category(category: &str) -> usize {
    match category {
        "guns" | "weapons" | "WEAPON_HELD" | "magazines" => 1,
        "ammo" => 2,
        "tools" => 3,
        "food" | "drugs" => 4,
        "clothing" | "armor" | "ITEMS_WORN" | "exosuit" => 5,
        "books" | "manuals" | "ma_manuals" => 6,
        _ => 0,
    }
}

/// The invlet letter for item-row ordinal `n` (Parity P3):
/// a..z then A..Z — CDDA's invlet assignment order. Rows
/// past 52 get no letter.
pub fn invlet_char(n: usize) -> Option<char> {
    match n {
        0..=25 => char::from_u32('a' as u32 + n as u32),
        26..=51 => char::from_u32('A' as u32 + (n - 26) as u32),
        _ => None,
    }
}

/// Grams → pounds, the unit CDDA's inventory-family headers
/// and row columns display (`units::mass_in_lbs`-style).
fn lbs(grams: u64) -> f64 {
    grams as f64 / 453.59237
}

/// Millilitres → litres, the header/column volume unit.
fn litres(ml: u64) -> f64 {
    ml as f64 / 1000.0
}

/// Grams → kilograms (slice 8 payload columns/stats,
/// the engine document's `kg`).
fn kg(grams: u64) -> f64 {
    grams as f64 / 1000.0
}

/// Slug for a document element id (slice 8): lowercase,
/// non-alphanumerics to `-`, the wildcard category
/// `CC_*` slugging to `cc-star` via the explicit `*`
/// handling. Replicates the engine document builder's
/// `craft_slug` so payload ids match the in-process
/// document's ids exactly; click dispatch
/// (rules.rs) resolves slugs back through this.
pub fn craft_slug(id: &str) -> String {
    let mut out = String::new();
    for c in id.chars() {
        match c {
            '*' => out.push_str("star"),
            c if c.is_ascii_alphanumeric() => {
                out.push(c.to_ascii_lowercase())
            }
            _ => out.push('-'),
        }
    }
    out.trim_matches('-').to_string()
}

/// One payload label/value line (slice 8).
fn menu_line(label: &str, value: &str) -> MenuLineT {
    let mut line = MenuLineT::default();
    line.label = Some(label.to_string());
    line.value = Some(value.to_string());
    line
}

/// One payload requirement line: the text in `value`,
/// met/missing in `ok` (slice 8).
fn menu_ok_line(text: &str, ok: bool) -> MenuLineT {
    let mut line = menu_line("", text);
    line.ok = ok;
    line.has_ok = true;
    line
}

/// One payload titled line group (slice 8).
fn menu_group(title: &str, lines: Vec<MenuLineT>) -> MenuGroupT {
    let mut group = MenuGroupT::default();
    group.title = Some(title.to_string());
    group.lines = Some(lines);
    group
}

/// One payload button row (slice 8b): id, label, and the
/// key inputs a click sends (empty = mouse-only
/// `menu-action:<id>` dispatch).
fn menu_button(id: &str, label: &str, action_keys: &[i32]) -> MenuRowT {
    let mut row = MenuRowT::default();
    row.id = Some(id.to_string());
    row.label = Some(label.to_string());
    row.kind = MenuRowKind::Button;
    if !action_keys.is_empty() {
        row.action_keys = Some(action_keys.to_vec());
    }
    row
}

/// Strip `<...>` markup tags (the main menu's MOTD /
/// credits text carries CDDA colour tags; the Modern
/// document shows the plain text).
fn strip_markup_tags(text: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Overmap execution request (slice 4): keys that mutate
/// world state (notes/danger/destination/explored) or
/// need a world refusal (travel/missions) are the world's,
/// dispatched centrally in rules.rs
/// `execute_overmap_action` — the AdvAction shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OvermapAction {
    SetNote { pos: [i32; 3], text: String },
    DeleteNote { pos: [i32; 3] },
    MarkDanger { pos: [i32; 3], radius: Option<i32> },
    ToggleExplored { pos: [i32; 3] },
    ChooseDestination { pos: [i32; 3] },
    GoToDestination,
    Missions,
    Look { pos: [i32; 3] },
}

/// Overmap sub-mode (slice 4): CDDA's modal prompts over
/// the map — string input (create/edit note, search),
/// query_int (danger radius), query_yn (delete / remove
/// danger), the notes list (OVERMAP_NOTES context), and
/// search-result cycling. Esc cancels back to the map
/// (or the list) exactly as CDDA's popups do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OvermapMode {
    Map,
    NoteEntry { pos: [i32; 3], buf: String, then_danger: bool, from_list: bool },
    DangerRadius { pos: [i32; 3], buf: String, from_list: bool },
    Confirm { prompt: String, action: OvermapAction, from_list: bool },
    NotesList { cursor: usize },
    SearchEntry { buf: String },
    SearchResults { term: String, results: Vec<[i32; 3]>, idx: usize, prev_cursor: [i32; 3] },
}

/// Missions execution request (slice 5): CONFIRM sets
/// the current objective — world state, dispatched
/// centrally in rules.rs `execute_mission_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissionAction {
    SetObjective { id: u32 },
}

/// Diary execution request (slice 5): page mutations +
/// export are the world's, dispatched centrally in
/// rules.rs `execute_diary_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiaryAction {
    NewPage,
    SetPageText { idx: usize, text: String },
    DeletePage { idx: usize },
    Export,
}

/// Bionics execution request (slice 6): activation,
/// refuel and the toggles mutate world state, dispatched
/// centrally in rules.rs `execute_bionic_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BionicAction {
    Toggle { index: usize },
    Refuel { index: usize },
    ToggleSafeFuel { index: usize },
    ToggleAutoStart { index: usize },
    ToggleSprite { index: usize },
    Reassign { index: usize, invlet: char },
}

/// Bionics sort modes (CDDA pick_sort_mode uilist:
/// p Power usage / n Name / i Manual (shortcut) /
/// o None). Manual = invlet order (declared bounded
/// reading of CDDA's shortcut sort).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BionicSort {
    #[default]
    None,
    Power,
    Name,
    Manual,
}

impl BionicSort {
    pub fn label(self) -> &'static str {
        match self {
            BionicSort::None => "None",
            BionicSort::Power => "Power usage",
            BionicSort::Name => "Name",
            BionicSort::Manual => "Manual (shortcut)",
        }
    }
}

/// Bionics modal sub-mode (slice 6): sort picker and
/// the two-step reassign (pick row, then letter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BionicMode {
    #[default]
    Normal,
    SortPick,
    ReassignPick,
    ReassignLetter { index: usize },
}

/// Mutations execution request (slice 6), dispatched
/// centrally in rules.rs `execute_mutation_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MutationAction {
    Toggle { index: usize },
    ToggleSprite { index: usize },
    Reassign { index: usize, invlet: char },
}

/// Mutations modal sub-mode (slice 6): hiding mode
/// (`,` then invlet, mutation_ui.cpp) and reassign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MutationMode {
    #[default]
    Normal,
    Hiding,
    ReassignPick,
    ReassignLetter { index: usize },
}

/// Sort-armor execution request (slice 6), dispatched
/// centrally in rules.rs `execute_sort_armor_action`
/// (remove shares the TakeOff verb; equip shares the
/// Wear verb selector).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SortArmorAction {
    Move { from: usize, to: usize },
    SortLayers,
    Remove { id: u32 },
    ToggleHidden { id: u32 },
    ChangeSide { id: u32 },
    AssignInvlets,
}

/// Sort-armor modal sub-mode (slice 6): CDDA query_yn
/// prompts and the F1 usage-help overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortMode {
    #[default]
    Normal,
    ConfirmRemove { id: u32 },
    ConfirmSide { id: u32 },
    ConfirmAssign,
    UsageHelp,
}

/// Construction execution request (slice 7): confirm
/// arms the target prompt or refuses by name; build
/// executes at the chosen adjacent tile. Dispatched
/// centrally in rules.rs `execute_construction_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructionAction {
    Confirm { group_id: String },
    Build { group_id: String, dir: (i32, i32) },
}

/// Construction modal sub-mode (slice 7): the
/// "Construct where?" direction prompt
/// (place_construction's choose_adjacent, kept over the
/// menu grid — declared presentation deviation).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ConstructionMode {
    #[default]
    Normal,
    Target { group_id: String },
}

/// Zones execution request (slice 7): every world
/// mutation of the zones manager, dispatched centrally
/// in rules.rs `execute_zone_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneAction {
    Add {
        name: String,
        type_id: String,
        personal: bool,
        start: [i32; 3],
        end: [i32; 3],
        options: crate::zones::ZoneOptions,
    },
    Remove { id: u32 },
    Swap { id: u32, dir: i32 },
    SetEnabled { id: u32, enabled: bool },
    ToggleDisplay { id: u32 },
    SetPersonalEnabled { ids: Vec<u32>, enabled: bool },
    EditName { id: u32, name: String },
    EditType {
        id: u32,
        type_id: String,
        options: crate::zones::ZoneOptions,
    },
    EditOptions {
        id: u32,
        options: crate::zones::ZoneOptions,
    },
    SetPosition { id: u32, start: [i32; 3], end: [i32; 3] },
    ShowOnMap { id: u32 },
    /// Save-changes prompt answers (query_ynq): yes keeps
    /// the session's edits, no reverts to the snapshot
    /// taken when the manager opened (CDDA's zmgr-temp).
    QuitSave,
    QuitRevert,
}

/// A zones create/edit flow in progress (slice 7):
/// type -> options -> name -> position, CDDA's order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ZoneFlow {
    pub personal: bool,
    /// Some(id) when editing an existing zone.
    pub edit_id: Option<u32>,
    pub type_id: String,
    pub options: crate::zones::ZoneOptions,
    pub name: String,
}

/// Zones modal sub-mode (slice 7): CDDA's popups over
/// the manager — type picker (uilist), options/name
/// string entry, first/second point selection
/// (look_around select_zone), the edit uilist, move
/// position, and the save-changes query_ynq.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ZoneMode {
    #[default]
    Normal,
    TypePick {
        flow: ZoneFlow,
        filter: TextFilter,
        cursor: usize,
    },
    OptionsEntry {
        flow: ZoneFlow,
        buf: String,
    },
    NameEntry {
        flow: ZoneFlow,
        buf: String,
    },
    Position {
        flow: ZoneFlow,
        first: Option<[i32; 3]>,
        cursor_pos: [i32; 3],
    },
    EditMenu {
        id: u32,
        cursor: usize,
    },
    MovePosition {
        id: u32,
        cursor_pos: [i32; 3],
        size: [i32; 3],
    },
    SaveConfirm,
}

/// Manager execution request (slice 8): every world
/// mutation of the five managers, dispatched centrally
/// in rules.rs `execute_manager_action` (Joey's
/// centralized-dispatcher rule; keys and clicks land
/// here, no duplicated handler logic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagerAction {
    /// QUIT with no modal up: the world decides between
    /// the save-changes prompt and closing (snapshot
    /// compare, CDDA stuff_changed).
    QuitRequest,
    QuitSave,
    QuitRevert,
    /// Auto-notes close prompt (auto_note.cpp: AUTO_NOTES
    /// master off but map-extras on).
    MasterPrompt { enable: bool },
    /// SWITCH_*_OPTION (`s`): immediate, outside the
    /// save-changes revert (CDDA saves the option at once).
    ToggleOption,
    AddRule { pattern: String },
    EditRule { scope: crate::managers::RuleScope, idx: usize, pattern: String },
    RemoveRule { scope: crate::managers::RuleScope, idx: usize },
    CopyRule { scope: crate::managers::RuleScope, idx: usize },
    SwapRule { scope: crate::managers::RuleScope, idx: usize },
    SetRuleActive { scope: crate::managers::RuleScope, idx: usize, active: bool },
    /// MOVE_RULE_UP/DOWN: delta is the CDDA code's swap
    /// direction (+1 for MOVE_RULE_UP `=`, -1 for
    /// MOVE_RULE_DOWN `-` — upstream naming kept).
    MoveRule { scope: crate::managers::RuleScope, idx: usize, delta: i32 },
    ToggleExclude { scope: crate::managers::RuleScope, idx: usize },
    TestRule { scope: crate::managers::RuleScope, idx: usize },
    AddDefaultRuleset { scope: crate::managers::RuleScope },
    CycleAttitude { scope: crate::managers::RuleScope, idx: usize },
    SetProximity { scope: crate::managers::RuleScope, idx: usize, value: i32 },
    ToggleWhitelist { scope: crate::managers::RuleScope, idx: usize },
    ToggleCategory { scope: crate::managers::RuleScope, idx: usize },
    CycleMovement { scope: crate::managers::RuleScope, idx: usize },
    AutoNoteSetEnabled { scope: crate::managers::RuleScope, cat: &'static str, on: bool },
    AutoNoteSetCustom {
        scope: crate::managers::RuleScope,
        cat: &'static str,
        custom: Option<(String, String)>,
    },
    /// Distraction row toggle; idx 15 is Toggle all.
    DistractionToggle { idx: usize },
    ColorSetCustom { row: String, invert: bool, target: String },
    ColorRemoveCustom { row: String, invert: bool },
    ColorLoadTemplate { file: &'static str },
    ColorLoadBase { file: &'static str },
}

/// What a manager string entry is editing (slice 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MgrEditPurpose {
    AutoPickupAdd,
    AutoPickupEdit { idx: usize },
    SafemodeAdd,
    SafemodeEdit { idx: usize },
    SafemodeProximity { idx: usize },
    AutoNoteSymbol { cat: &'static str },
}

/// What a manager list picker is choosing (slice 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MgrPickPurpose {
    ColorCustom { row: String, invert: bool },
    Template,
    BaseTheme,
    AutoNoteColor { cat: &'static str, symbol: String },
}

/// Manager modal sub-mode (slice 8): CDDA's popups over
/// the managers — string entry, test-rule list, color /
/// template / theme pickers, save-changes query, and the
/// auto-notes master-option query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MgrMode {
    #[default]
    Normal,
    Edit { title: String, buf: String, purpose: MgrEditPurpose },
    Test { title: String, lines: Vec<String>, scroll: usize },
    Pick { title: String, items: Vec<String>, cursor: usize, purpose: MgrPickPurpose },
    SaveConfirm,
    MasterConfirm,
}

/// Verb-selector return context (slice 6): EQUIP_ARMOR
/// / EQUIP_ARMOR_HERE open the shared Wear selector and
/// return to Sort Armor (CDDA's wear activity returns
/// to the sort screen). `insert_index` is the worn-order
/// splice position for EQUIP_ARMOR_HERE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerbReturn {
    pub sort_tab: usize,
    pub sort_cursor: usize,
    pub insert_index: Option<usize>,
}

/// Diary modal sub-mode (slice 5): CDDA's string editor
/// (CONFIRM) and query_yn popups (delete/export).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiaryMode {
    Normal,
    Edit { idx: usize, buf: String },
    ConfirmDelete { idx: usize },
    ConfirmExport,
}

pub struct Ui {
    state: UiState,
    /// Menu presentation style (menu redesign, slice 1):
    /// Classic by default — the parity oracle is the
    /// default until a Settings control exists to change
    /// it (plan §3). Applies immediately when set; the
    /// next render uses it, no reload.
    menu_style: MenuStyle,
    /// Per-menu style overrides (plan §3, D3
    /// recommended): one slot per `MenuId`, `None` =
    /// follow the global default. Session-only, like the
    /// global (D5 in-memory now — no save format exists
    /// for Options yet).
    menu_overrides: [Option<MenuStyle>; 3],
    /// Video options holder (slice 2): the engine's last
    /// `VideoState` echo, or `None` before any arrives
    /// (rows disabled). Only the echo writes this — a pick
    /// queues `pending_video_request` and the rows keep
    /// showing the confirmed values until the echo lands.
    video: Option<VideoHolder>,
    /// A video pick waiting to ride the next UI publish
    /// (`World::ui_messages` takes it and sends it before
    /// the UiFrame, whose grid still shows the confirmed
    /// values).
    pending_video_request: Option<VideoSettingsRequestT>,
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
    /// Selector marks (Lane M1: Pickup / Drop / DropAdjacent).
    /// CDDA's PICKUP context marks/unmarks rows (Right/Left)
    /// and confirms the marked set; the sim also toggles
    /// with Space. Parity P3: marks are keyed by SOURCE row
    /// index (the row's position in the carried / ground
    /// list), not by display position — the P3 windows group
    /// rows by category and filter them, and a mark must
    /// stay attached to its stack across both.
    marked: std::collections::HashSet<usize>,
    /// Parity P3: the inventory-family display model — the
    /// current window's display lines (category headings +
    /// item rows in display order), rebuilt by `sel_ensure`
    /// whenever its key changes. The cursor indexes ITEM
    /// rows only (headings are not cursor rows).
    sel_rows: Vec<SelRow>,
    /// The `sel_rows` build key: (state, verb discriminant
    /// (Lane M2: the verb selector's rows depend on the
    /// verb, which is not part of the state), effective
    /// filter, source-rows fingerprint, Modern tab,
    /// collapsed-sections fingerprint).
    sel_cache_key: Option<(UiState, u8, String, u64, usize, u64, u64)>,
    /// Match count of the current display model BEFORE
    /// collapse hides rows (filter + tab matches): the
    /// Modern search box counts matches, not visible rows,
    /// so collapsing a section never changes it. Rebuilt
    /// by `sel_ensure` alongside `sel_rows`.
    sel_match_count: usize,
    /// Lane M2: the verb selector's verb (meaningful only
    /// in the VerbSelect state).
    verb: ItemVerb,
    /// Lane M2: the item-action menu's item — a SOURCE
    /// index into the carried list, captured when Enter
    /// opened the menu from Inventory.
    action_source: Option<usize>,
    /// Lane M2: the item-action menu's own cursor (the
    /// inventory cursor underneath is preserved for the
    /// return trip).
    action_cursor: usize,
    /// Lane M2: the targeting state's payload — Some
    /// (carried SOURCE index) for a throw, None for fire
    /// (the wielded gun is the payload).
    target_throw: Option<usize>,
    /// Slice 6 (LOK-08 blind throw): the look cursor's
    /// tile remembered when `t` in LookAround opens the
    /// throw selector; confirming executes the throw at
    /// this tile directly (upstream plthrow with the peek
    /// position preset — no targeting phase). Cleared on
    /// every `open`, so it can never go stale.
    blind_throw_target: Option<[i32; 3]>,
    /// Lane M2: the wait picker is a sleep picker (`$`)
    /// rather than a wait picker (`|`) — same entries,
    /// different title and completion log line.
    wait_sleep: bool,
    /// Parity P3: the selector-family `/` filter — the
    /// committed filter text ("" = none) and, while filter
    /// entry is open, the edit buffer (the list filters live
    /// on the buffer, as crafting's does).
    sel_filter: String,
    sel_edit: Option<String>,
    /// Slice 2: the Modern inventory's active category tab
    /// (index into `INVENTORY_TABS`; 0 = All). Modern view
    /// state only — Classic never reads it, so Classic's
    /// display model is unchanged. Cleared on `open`.
    inv_tab: usize,
    /// Collapsible sections (Joey, 2026-12-08): category
    /// ids (lowercased) whose Modern inventory section is
    /// collapsed. Session state like the tab, except it
    /// survives closing/reopening the inventory — a
    /// collapsed section stays collapsed until expanded.
    /// Empty = all expanded (the first-open look). Modern
    /// view state only; Classic never reads it.
    inv_collapsed: std::collections::HashSet<String>,
    /// The cursor item's SOURCE index captured by a
    /// section toggle, consumed by the next `sel_ensure`
    /// rebuild: if the item is still visible the cursor
    /// follows it to its new ordinal; if its section was
    /// the one collapsed, the numeric cursor stands and
    /// the next visible row slides into its place (clamped
    /// to the last visible row at the end of the list).
    inv_cursor_restore: Option<usize>,
    /// Parity P3: first visible display line of the
    /// selector-family list (scroll offset, in display
    /// lines — headings included).
    sel_top: usize,
    /// MessageLog scroll: lines scrolled UP from the newest
    /// page (0 = the latest messages fill the view). The
    /// reusable scrollable-text state (Lane M1).
    scroll_up: usize,
    /// MessageLog filter (Lane P6): the active filter string
    /// ("" = unfiltered; CDDA's Messages filter) and, while
    /// the filter input is open, the in-progress edit text.
    log_filter: String,
    log_filter_edit: Option<String>,
    /// MainMenu (Lane P6): the selected tab's sub-menu
    /// cursor, and the MOTD / Credits pane scroll (folded
    /// lines skipped from the top — CDDA's `sel_line`).
    sub_cursor: usize,
    menu_scroll: usize,
    /// Extended description (Lane P5): the selected tab and
    /// the text scroll (display lines skipped from the top —
    /// the M1 scrollable-text pattern, top-anchored like the
    /// main menu's text panes).
    desc_tab: DescTab,
    desc_scroll: usize,
    /// Look-around fast scroll (Lane P5, map K8): CDDA's
    /// TOGGLE_FAST_SCROLL (`f` in the LOOK context) — cursor
    /// steps multiply by FAST_SCROLL_OFFSET (5, the option's
    /// default). A function-static in upstream's
    /// look_around, so it persists across look sessions;
    /// the sim keeps it on the Ui for the same lifetime.
    look_fast_scroll: bool,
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
    /// fingerprint, inventory fingerprint, Modern-display
    /// fingerprint). Rebuilt only when the key changes, so
    /// rendering never rescans the corpus (see
    /// `craft_ensure_list`). The cached value is the visible
    /// recipe list plus its Modern display rows (headings +
    /// row views) and the pre-collapse match count.
    craft_cache: Option<(
        (usize, usize, String, u64, u64, u64, Option<usize>, usize),
        Vec<usize>,
        Vec<CraftDisplayRow>,
        usize,
    )>,
    /// Collapsible sections (slice 3, Joey's slice-2 rule
    /// applied to crafting): section keys whose Modern
    /// crafting section is collapsed. Session state like
    /// the favourites; survives close/reopen. Empty = all
    /// expanded. Modern view state only; Classic never
    /// reads it.
    craft_collapsed: std::collections::HashSet<String>,
    /// The Modern "Can craft now only" checkbox (mockup
    /// 02): filters the Modern list to recipes whose
    /// requirements are met. Session state; Classic
    /// ignores it (its list is CDDA's).
    craft_can_craft_only: bool,
    /// The cursor recipe captured by a section toggle /
    /// can-craft toggle, consumed by the next list rebuild
    /// (the inventory `inv_cursor_restore` shape).
    craft_cursor_restore: Option<usize>,
    /// The Modern requirements menu (Joey 2026-12-08):
    /// open over the crafting menu after an attempt with
    /// unmet requirements, listing what is missing grouped
    /// Skills / Materials / Tools. Modal while open: Esc /
    /// Enter / q / Close / click-outside dismisses it back
    /// to crafting with the cursor intact; other keys and
    /// clicks are swallowed. Modern view state only —
    /// Classic keeps the refusal message and never opens
    /// it. Cleared on `open` (a screen change dismisses).
    craft_requirements_open: bool,
    /// Character (slice 4): active tab, selected body
    /// part, collapsed Modern section keys (session
    /// state, survives close/reopen like inventory's).
    char_tab: CharacterTab,
    char_part: usize,
    char_collapsed: std::collections::HashSet<String>,
    /// Selectors (slice 5): per-stack chosen quantity by
    /// SOURCE index (absent = 1, the Classic one-unit
    /// rule). Adjusted with `+`/`-` on the cursor row or
    /// the Modern quantity prompt's buttons; cleared on
    /// `open` like the marks.
    sel_qty: std::collections::HashMap<usize, usize>,
    /// Selectors (slice 5): collapsed Modern section keys
    /// ("{state}:{category}") for Pickup / Drop /
    /// DropAdjacent / VerbSelect — session state like the
    /// inventory's, search overrides it the same way.
    sel_collapsed: std::collections::HashSet<String>,
    /// Transfer screen (FO4 rework): focused panel, each
    /// panel's cursor (ordinal in its flat filtered list),
    /// each panel's category filter (index into
    /// INVENTORY_TABS), the sort mode, the open quantity
    /// prompt, the DropAdjacent destination tile (None =
    /// the player's own tile), and a pending grid-click
    /// execution request. Modern view state only; Classic
    /// never reads any of it. Reset on `open`.
    transfer_focus: TransferSide,
    transfer_cursor: [usize; 2],
    transfer_cat: [usize; 2],
    transfer_sort: TransferSort,
    transfer_prompt: Option<TransferPrompt>,
    transfer_target: Option<[i32; 3]>,
    transfer_click: Option<TransferClick>,
    remaining_click: Option<RemainingClick>,
    /// Command palette (slice 5): the search query (typed
    /// live — palette letters type, arrows move), its
    /// cursor, and the state Esc returns to.
    palette_query: String,
    palette_cursor: usize,
    palette_prev: UiState,
    /// Contextual dropdown (slice 9): the right-clicked
    /// tile, its header name, the valid-actions entries,
    /// the click anchor in UI pixels (the box opens there),
    /// a pending grid-click execution request, and the
    /// anchor a right-button press parked while its terrain
    /// pick is in flight. Modern view state only.
    context_tile: [i32; 3],
    context_title: String,
    context_entries: Vec<TileAction>,
    context_anchor: (i32, i32),
    context_click: Option<usize>,
    pending_context_anchor: Option<(i32, i32)>,
    /// Classic-menus slice 1: Help filter + the state
    /// Esc returns to (Gameplay, or Look/List/Action when
    /// `?` opened it over one of those — CDDA registers
    /// HELP_KEYBINDINGS in those contexts too).
    help_filter: TextFilter,
    help_prev: UiState,
    /// ListItems: filter, tab, sort, return state (Look
    /// when opened with `V` from Look, else Gameplay),
    /// and whether the examine detail line is up.
    list_filter: TextFilter,
    list_tab: ListTab,
    list_sort: ListSort,
    list_prev: UiState,
    list_detail: bool,
    /// ActionMenu: the open category (None = top level).
    action_category: Option<usize>,
    /// Options return origin (slice 1).
    options_origin: OptionsOrigin,
    /// Batch crafting (slice 2, CDDA CYCLE_BATCH): the
    /// corpus index of the recipe batch mode is sizing,
    /// or None outside batch mode. While Some, the cursor
    /// IS the batch size minus one (CDDA: `batch_size =
    /// line + 1` over 50 copies of the recipe,
    /// crafting_gui.cpp) and the recipe list underneath
    /// is untouched, so `b` again restores it.
    craft_batch_recipe: Option<usize>,
    /// Inventory favorites (slice 2, CDDA INVENTORY
    /// TOGGLE_FAVORITE): item string ids, session-only
    /// like crafting favorites (no save system). Bounded
    /// identity: per item kind (sim stacks), where CDDA
    /// favorites are per item instance.
    item_favorites: std::collections::HashSet<String>,
    /// Compare (slice 2): the picked sides (first None
    /// while DEFAULTMODE `I` still needs its first pick),
    /// the return origin, and the origin menu's cursor to
    /// restore on Esc.
    compare_first: Option<CompareItem>,
    compare_second: Option<CompareItem>,
    compare_origin: CompareOrigin,
    compare_saved_cursor: usize,
    /// Related recipes (slice 2): the computed rows and
    /// the crafting cursor to restore on Esc.
    related_rows: Vec<RelatedRow>,
    related_saved_cursor: usize,
    /// Repair selector (slice 2b): the repair tool's item
    /// wire id (identity survives carried reordering).
    repair_tool_id: Option<u32>,
    /// Advanced inventory (slice 3): each pane's source,
    /// container-parent stack (ITEMS_PARENT `x` walks it
    /// back), focused pane (0 left / 1 right), per-pane
    /// cursors, sort mode, filter, category-selection
    /// mode (`t`), the notice line (CDDA popup refusals),
    /// the MOVE_VARIABLE quantity prompt buffer, and the
    /// examine-detail overlay flag.
    adv_sources: [AdvSource; 2],
    adv_parents: [Vec<(AdvSource, usize)>; 2],
    adv_focus: usize,
    adv_cursors: [usize; 2],
    adv_sort: AdvSort,
    adv_filter: TextFilter,
    adv_category_mode: bool,
    adv_notice: String,
    adv_qty: Option<String>,
    adv_detail: bool,
    /// Examine-contents overlay (slice 3): the container
    /// kind whose contents are up, over Inventory or
    /// AdvancedInventory. Esc closes the overlay only.
    contents_for: Option<u32>,
    contents_cursor: usize,
    /// Overmap (slice 4): cursor omt cell, uistate
    /// toggles (session state, survives close/reopen like
    /// CDDA's), zoom level (0..=2 glyph-grid scale),
    /// modal sub-mode, and the legend notice line.
    overmap_cursor: [i32; 3],
    overmap_toggles: crate::overmap::OvermapToggles,
    overmap_zoom: usize,
    overmap_mode: OvermapMode,
    overmap_notice: String,
    /// Missions (slice 5): tab (0 active / 1 completed /
    /// 2 failed) and the return state (Gameplay, or
    /// Overmap when opened with OVERMAP `M`). The list
    /// cursor is the shared `cursor`.
    mission_tab: usize,
    mission_prev: UiState,
    /// Factions (slice 5): tab 0..5 (YOUR FACTION /
    /// YOUR FOLLOWERS / OTHER FACTIONS / LORE /
    /// CREATURES); shared `cursor` lists the tab.
    faction_tab: usize,
    /// Diary (slice 5): focused pane (0 pages / 1 changes
    /// / 2 text, CDDA window_mode), page cursor, change
    /// cursor, text scroll, modal sub-mode.
    diary_pane: usize,
    diary_page: usize,
    diary_change: usize,
    diary_scroll: usize,
    diary_mode: DiaryMode,
    /// Scores (slice 5): tab 0..4 (achievements /
    /// conducts / scores / kills).
    scores_tab: usize,
    /// Bionics (slice 6): tab (0 active / 1 passive),
    /// examine mode, sort mode, modal sub-mode, detail
    /// scroll, notice line (CDDA popup shape).
    bionic_tab: usize,
    bionic_examine: bool,
    bionic_sort: BionicSort,
    bionic_mode: BionicMode,
    bionic_scroll: usize,
    /// Mutations (slice 6): tab, examine, modal, scroll.
    mutation_tab: usize,
    mutation_examine: bool,
    mutation_mode: MutationMode,
    mutation_scroll: usize,
    /// Medical (slice 6): focused column (0 health /
    /// 1 effects / 2 stats), per-column row cursors,
    /// info scroll.
    medical_col: usize,
    medical_cursors: [usize; 3],
    medical_scroll: usize,
    /// Body status (slice 6): info scroll (shared
    /// `cursor` lists the parts).
    body_scroll: usize,
    /// Sort armor (slice 6): tab (0 All, 1..=6 parts),
    /// piece selected for moving (worn id), modal,
    /// info scroll.
    sort_tab: usize,
    sort_selected: Option<u32>,
    sort_mode: SortMode,
    sort_scroll: usize,
    /// Slice-6 notice line (CDDA popup refusals shown
    /// on-screen as well as logged).
    slice6_notice: String,
    /// Verb-selector return (slice 6 sort-armor equip).
    verb_return: Option<VerbReturn>,
    /// Construction (slice 7): category tab index,
    /// FILTER text, hide-unavailable toggle (CDDA's
    /// function-static — session state, survives reopen),
    /// detail scroll, modal sub-mode, notice line, and
    /// the last selected group (uistate memory).
    con_tab: usize,
    con_filter: TextFilter,
    con_hide_unavailable: bool,
    con_scroll: usize,
    con_mode: ConstructionMode,
    con_notice: String,
    con_last_group: Option<String>,
    /// Zones (slice 7): show-all toggle (reset per open,
    /// CDDA local), modal sub-mode, stuff_changed (the
    /// save-prompt gate), notice line.
    zone_show_all: bool,
    zone_mode: ZoneMode,
    zone_changed: bool,
    zone_notice: String,
    /// Overmap return context (slice 7 SHOW_ZONE_ON_MAP):
    /// Esc/q/m/Enter return to Zones with cursor +
    /// show-all + changed restored.
    overmap_zone_return: Option<(usize, bool, bool)>,
    /// Help-over-slice-7 return context: (cursor,
    /// con_tab, zone_show_all, zone_changed) restored
    /// when Help closes back to Construction/Zones.
    help_slice7: Option<(usize, usize, bool, bool)>,
    /// Managers (slice 8): return origin (MainMenu
    /// Settings row vs Gameplay, the Options shape), the
    /// global/character tab, focused column, modal
    /// sub-mode, notice line, a pending click-confirm
    /// (click selected row = Enter), a pending
    /// Settings-open the world must snapshot for, and
    /// the Help-over-manager return context.
    mgr_origin: OptionsOrigin,
    mgr_settings_row: usize,
    mgr_scope: crate::managers::RuleScope,
    mgr_col: usize,
    mgr_mode: MgrMode,
    mgr_notice: String,
    mgr_click_confirm: bool,
    mgr_open_pending: Option<ManagerKind>,
    help_manager: Option<(usize, crate::managers::RuleScope, usize)>,
    /// Colors state (slice 8): Ui-owned global config
    /// (CDDA colors are config, not save state), applied
    /// to the Classic grid by `apply_color_remap`. The
    /// snapshot is taken when the manager opens; "no" to
    /// Save changes restores it.
    colors: crate::managers::ColorState,
    colors_snapshot: Option<crate::managers::ColorState>,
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
            menu_style: MenuStyle::Classic,
            menu_overrides: [None; 3],
            video: None,
            pending_video_request: None,
            store,
            kind,
            width,
            height,
            grid: CellGrid::new(layout.cols, layout.rows),
            prev_grid: None,
            font,
            cursor: 0,
            look_cursor: [0, 0, 0],
            marked: std::collections::HashSet::new(),
            sel_rows: Vec::new(),
            sel_cache_key: None,
            sel_match_count: 0,
            verb: ItemVerb::Wield,
            action_source: None,
            action_cursor: 0,
            target_throw: None,
            blind_throw_target: None,
            wait_sleep: false,
            sel_filter: String::new(),
            sel_edit: None,
            inv_tab: 0,
            inv_collapsed: std::collections::HashSet::new(),
            inv_cursor_restore: None,
            sel_top: 0,
            scroll_up: 0,
            log_filter: String::new(),
            log_filter_edit: None,
            sub_cursor: 0,
            menu_scroll: 0,
            desc_tab: DescTab::Terrain,
            desc_scroll: 0,
            look_fast_scroll: false,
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
            craft_collapsed: std::collections::HashSet::new(),
            craft_can_craft_only: false,
            craft_cursor_restore: None,
            craft_requirements_open: false,
            char_tab: CharacterTab::Stats,
            char_part: crate::world::BP_TORSO,
            char_collapsed: std::collections::HashSet::new(),
            sel_qty: std::collections::HashMap::new(),
            sel_collapsed: std::collections::HashSet::new(),
            transfer_focus: TransferSide::Ground,
            transfer_cursor: [0, 0],
            transfer_cat: [0, 0],
            transfer_sort: TransferSort::Alpha,
            transfer_prompt: None,
            transfer_target: None,
            transfer_click: None,
            remaining_click: None,
            palette_query: String::new(),
            palette_cursor: 0,
            palette_prev: UiState::Gameplay,
            context_tile: [0, 0, 0],
            context_title: String::new(),
            context_entries: Vec::new(),
            context_anchor: (0, 0),
            context_click: None,
            pending_context_anchor: None,
            help_filter: TextFilter::default(),
            help_prev: UiState::Gameplay,
            list_filter: TextFilter::default(),
            list_tab: ListTab::Items,
            list_sort: ListSort::Distance,
            list_prev: UiState::Gameplay,
            list_detail: false,
            action_category: None,
            options_origin: OptionsOrigin::MainMenu,
            craft_batch_recipe: None,
            item_favorites: std::collections::HashSet::new(),
            compare_first: None,
            compare_second: None,
            compare_origin: CompareOrigin::Gameplay,
            compare_saved_cursor: 0,
            related_rows: Vec::new(),
            related_saved_cursor: 0,
            repair_tool_id: None,
            adv_sources: [AdvSource::Inventory, AdvSource::Tile(0, 0)],
            adv_parents: [Vec::new(), Vec::new()],
            adv_focus: 0,
            adv_cursors: [0, 0],
            adv_sort: AdvSort::None,
            adv_filter: TextFilter::default(),
            adv_category_mode: false,
            adv_notice: String::new(),
            adv_qty: None,
            adv_detail: false,
            contents_for: None,
            contents_cursor: 0,
            overmap_cursor: [0, 0, 0],
            overmap_toggles: crate::overmap::OvermapToggles::default(),
            overmap_zoom: 0,
            overmap_mode: OvermapMode::Map,
            overmap_notice: String::new(),
            mission_tab: 0,
            mission_prev: UiState::Gameplay,
            faction_tab: 0,
            diary_pane: 0,
            diary_page: 0,
            diary_change: 0,
            diary_scroll: 0,
            diary_mode: DiaryMode::Normal,
            scores_tab: 0,
            bionic_tab: 0,
            bionic_examine: false,
            bionic_sort: BionicSort::None,
            bionic_mode: BionicMode::Normal,
            bionic_scroll: 0,
            mutation_tab: 0,
            mutation_examine: false,
            mutation_mode: MutationMode::Normal,
            mutation_scroll: 0,
            medical_col: 0,
            medical_cursors: [0; 3],
            medical_scroll: 0,
            body_scroll: 0,
            sort_tab: 0,
            sort_selected: None,
            sort_mode: SortMode::Normal,
            sort_scroll: 0,
            slice6_notice: String::new(),
            verb_return: None,
            con_tab: 0,
            con_filter: TextFilter::default(),
            con_hide_unavailable: false,
            con_scroll: 0,
            con_mode: ConstructionMode::Normal,
            con_notice: String::new(),
            con_last_group: None,
            zone_show_all: false,
            zone_mode: ZoneMode::Normal,
            zone_changed: false,
            zone_notice: String::new(),
            overmap_zone_return: None,
            help_slice7: None,
            mgr_origin: OptionsOrigin::Gameplay,
            mgr_settings_row: 0,
            mgr_scope: crate::managers::RuleScope::Global,
            mgr_col: 0,
            mgr_mode: MgrMode::Normal,
            mgr_notice: String::new(),
            mgr_click_confirm: false,
            mgr_open_pending: None,
            help_manager: None,
            colors: crate::managers::ColorState::default(),
            colors_snapshot: None,
        }
    }

    pub fn state(&self) -> UiState {
        self.state
    }

    /// The menu presentation style (menu redesign).
    pub fn menu_style(&self) -> MenuStyle {
        self.menu_style
    }

    /// Set the menu presentation style. Applies
    /// immediately: the next render uses it. The cursor,
    /// filter and marks are shared view state, so switching
    /// styles mid-menu keeps the same cursor row.
    pub fn set_menu_style(&mut self, style: MenuStyle) {
        self.menu_style = style;
    }

    /// The style a menu renders in: its per-menu override
    /// wins, else the global default (plan §3, D3).
    pub fn effective_menu_style(&self, menu: MenuId) -> MenuStyle {
        self.menu_overrides[menu.index()].unwrap_or(self.menu_style)
    }

    /// The per-menu override, if one is set (`None` =
    /// follow the global default).
    pub fn menu_override(&self, menu: MenuId) -> Option<MenuStyle> {
        self.menu_overrides[menu.index()]
    }

    /// Set (or clear, with `None`) a per-menu override.
    /// Applies immediately: the next render uses it.
    pub fn set_menu_override(&mut self, menu: MenuId, style: Option<MenuStyle>) {
        self.menu_overrides[menu.index()] = style;
    }

    /// The video holder (slice 2): `None` until the
    /// engine's first `VideoState` echo arrives.
    pub fn video(&self) -> Option<&VideoHolder> {
        self.video.as_ref()
    }

    /// Apply the engine's authoritative `VideoState` echo:
    /// the ONLY write path for the holder (plan §2.1 — the
    /// sim never displays an unconfirmed value, so a
    /// clamped/rejected pick corrects itself here).
    /// Confirm transitions (slice 4) also settle the
    /// Options cursor: when a confirm appears while
    /// Options is open the cursor lands on Keep (the
    /// dialog's focus — Enter keeps, j+Enter reverts);
    /// when it resolves under a cursor sitting on
    /// Keep/Revert, the cursor falls back to the Window
    /// mode row instead of pointing past the row list.
    /// A confirm arriving while another screen is up
    /// touches nothing — the countdown is the engine's,
    /// and the rows are there when the user returns.
    pub fn apply_video_state(&mut self, state: &VideoStateT) {
        let was_pending = self.video.as_ref().is_some_and(|v| v.pending_confirm);
        self.video = Some(VideoHolder::from_wire(state));
        let now_pending = self.video.as_ref().is_some_and(|v| v.pending_confirm);
        if self.state == UiState::Options {
            if now_pending && !was_pending {
                self.cursor = 7; // Keep row
            } else if !now_pending && self.cursor > 6 {
                self.cursor = 5; // Window mode row
            }
        }
    }

    /// Take a queued video pick for the next UI publish
    /// (the `take_transfer_click` shape).
    pub fn take_video_request(&mut self) -> Option<VideoSettingsRequestT> {
        self.pending_video_request.take()
    }

    /// The two Video rows' (label, value) text, shared by
    /// the grid renderer and `options_menu_view` so Classic
    /// and Modern can never disagree (row parity). Before
    /// any echo both read "not available in this session"
    /// (plan §2.5) — never invented values.
    fn video_row_texts(&self) -> [(String, String); 2] {
        match &self.video {
            Some(video) => [
                (
                    format!("Window mode: {}", video.mode_text()),
                    video.mode_text().to_string(),
                ),
                (
                    format!("Resolution: {}", video.resolution_text()),
                    video.resolution_text(),
                ),
            ],
            None => [
                (
                    "Window mode: not available in this session".to_string(),
                    "not available in this session".to_string(),
                ),
                (
                    "Resolution: not available in this session".to_string(),
                    "not available in this session".to_string(),
                ),
            ],
        }
    }

    pub fn mode(&self) -> UiMode {
        self.state.mode()
    }

    /// Slice 5: selectors (Pickup / Drop / DropAdjacent /
    /// VerbSelect / ItemAction) and the command palette
    /// follow the GLOBAL style — there is no per-menu
    /// override row for them (Options carries Inventory /
    /// Crafting / Character only). Marked decision.
    pub fn modern_selectors(&self) -> bool {
        self.menu_style == MenuStyle::Modern
    }

    /// Whether the current state is the Modern transfer
    /// screen (Pickup / Drop / DropAdjacent in Modern
    /// style). VerbSelect/ItemAction are not transfer —
    /// they keep the slice-5 shape.
    pub fn is_transfer(&self) -> bool {
        self.state.is_selector() && self.modern_selectors()
    }

    /// Open DropAdjacent as a transfer screen on the chosen
    /// adjacent tile (Modern `D`: destination first, then
    /// transfer — the FO4 screen with the tile kept).
    pub fn open_transfer_adjacent(
        &mut self,
        target: [i32; 3],
        player_pos: Option<[i32; 3]>,
    ) {
        self.open_transfer_at(target, player_pos, TransferSide::Inventory);
    }

    /// Open the transfer screen on `target` with `focus`
    /// (slice 9: the dropdown's Pick up focuses the ground
    /// pile, Drop focuses the bag — same screen, same rules).
    pub fn open_transfer_at(
        &mut self,
        target: [i32; 3],
        player_pos: Option<[i32; 3]>,
        focus: TransferSide,
    ) {
        self.open(UiState::DropAdjacent, player_pos);
        self.transfer_target = Some(target);
        self.transfer_focus = focus;
    }

    /// Open the contextual dropdown (slice 9) on `tile`
    /// with the query's `entries`, anchored at the click.
    pub fn open_context_menu(
        &mut self,
        tile: [i32; 3],
        title: String,
        entries: Vec<TileAction>,
        anchor: (i32, i32),
    ) {
        self.open(UiState::ContextMenu, None);
        self.context_tile = tile;
        self.context_title = title;
        self.context_entries = entries;
        self.context_anchor = anchor;
        self.context_click = None;
    }

    pub fn context_tile(&self) -> [i32; 3] {
        self.context_tile
    }
    pub fn context_title(&self) -> &str {
        &self.context_title
    }
    pub fn context_entries(&self) -> &[TileAction] {
        &self.context_entries
    }
    pub fn context_anchor(&self) -> (i32, i32) {
        self.context_anchor
    }
    /// Take a pending dropdown grid-click execution request.
    pub fn take_context_click(&mut self) -> Option<usize> {
        self.context_click.take()
    }
    /// Park the right-click anchor while its pick flies.
    pub fn set_pending_context_anchor(&mut self, anchor: (i32, i32)) {
        self.pending_context_anchor = Some(anchor);
    }
    pub fn take_pending_context_anchor(&mut self) -> Option<(i32, i32)> {
        self.pending_context_anchor.take()
    }

    /// The dropdown box geometry in cells: (x0, y0, w, h),
    /// at the click anchor, clamped into the grid. Shared
    /// by the grid renderer and the grid click handler so
    /// they can never disagree.
    fn context_window(&self, layout: &Layout) -> (usize, usize, usize, usize) {
        let w = self
            .context_entries
            .iter()
            .map(|a| a.label().chars().count())
            .max()
            .unwrap_or(0)
            .max(self.context_title.chars().count())
            .max("Click an action. Esc: close".len())
            + 4;
        let h = self.context_entries.len() + 4;
        let cell_w = layout.cell_w.max(1) as i32;
        let cell_h = layout.cell_h.max(1) as i32;
        let want_x = (self.context_anchor.0 / cell_w).max(0) as usize;
        let want_y = (self.context_anchor.1 / cell_h).max(0) as usize;
        let x0 = want_x.min(layout.cols.saturating_sub(w));
        let y0 = want_y.min(layout.rows.saturating_sub(h));
        (x0, y0, w, h)
    }

    pub fn transfer_focus(&self) -> TransferSide {
        self.transfer_focus
    }
    pub fn transfer_cursor(&self, side: TransferSide) -> usize {
        self.transfer_cursor[side.index()]
    }
    pub fn transfer_category(&self, side: TransferSide) -> usize {
        self.transfer_cat[side.index()]
    }
    pub fn transfer_sort(&self) -> TransferSort {
        self.transfer_sort
    }
    pub fn transfer_prompt(&self) -> Option<&TransferPrompt> {
        self.transfer_prompt.as_ref()
    }
    pub fn transfer_target(&self) -> Option<[i32; 3]> {
        self.transfer_target
    }
    /// Take a pending grid-click execution request.
    pub fn take_transfer_click(&mut self) -> Option<TransferClick> {
        self.transfer_click.take()
    }
    pub fn take_remaining_click(&mut self) -> Option<RemainingClick> {
        self.remaining_click.take()
    }

    /// One panel's source rows.
    pub fn transfer_source<'a>(&self, view: &'a UiView, side: TransferSide) -> &'a [UiItemRow] {
        match side {
            TransferSide::Inventory => &view.carried_rows,
            TransferSide::Ground => &view.ground_rows,
        }
    }

    /// One panel's flat display list as SOURCE indices:
    /// category-filtered (the panel's ◀ ▶ cycle), then
    /// sorted (alphabetical default — FO4's flat list; no
    /// grouping, no collapsible sections on transfer).
    pub fn transfer_rows(&self, view: &UiView, side: TransferSide) -> Vec<usize> {
        let src = self.transfer_source(view, side);
        let cat = self.transfer_cat[side.index()];
        let mut idx: Vec<usize> = (0..src.len())
            .filter(|&i| {
                cat == 0 || inventory_tab_for_category(&src[i].category) == cat
            })
            .collect();
        match self.transfer_sort {
            TransferSort::Alpha => {
                idx.sort_by(|&a, &b| {
                    src[a]
                        .name
                        .to_lowercase()
                        .cmp(&src[b].name.to_lowercase())
                        .then(a.cmp(&b))
                });
            }
            TransferSort::Weight => {
                idx.sort_by(|&a, &b| {
                    (src[b].weight_g * src[b].count as u64)
                        .cmp(&(src[a].weight_g * src[a].count as u64))
                        .then(src[a].name.to_lowercase().cmp(&src[b].name.to_lowercase()))
                });
            }
            TransferSort::Volume => {
                idx.sort_by(|&a, &b| {
                    (src[b].volume_ml * src[b].count as u64)
                        .cmp(&(src[a].volume_ml * src[a].count as u64))
                        .then(src[a].name.to_lowercase().cmp(&src[b].name.to_lowercase()))
                });
            }
        }
        idx
    }

    /// The focused panel's selected stack: (side, source
    /// index, row). The detail pane and the Enter transfer
    /// both read this.
    pub fn transfer_selected(&self, view: &UiView) -> Option<(TransferSide, usize, UiItemRow)> {
        let side = self.transfer_focus;
        let rows = self.transfer_rows(view, side);
        let src = *rows.get(self.transfer_cursor[side.index()])?;
        let row = self.transfer_source(view, side).get(src)?.clone();
        Some((side, src, row))
    }

    /// Focus a panel and put its cursor on `ordinal`
    /// (clamped to the panel's list). Mouse-first entry:
    /// the Blitz row click sets this, then Enter transfers.
    pub fn set_transfer_cursor(&mut self, view: &UiView, side: TransferSide, ordinal: usize) {
        let len = self.transfer_rows(view, side).len();
        self.transfer_focus = side;
        self.transfer_cursor[side.index()] = if len == 0 {
            0
        } else {
            ordinal.min(len - 1)
        };
    }

    /// Cycle one panel's category filter (the ◀ ▶ at its
    /// title; FO4 cycles the focused panel's category).
    /// Cursor resets to the new list's first row.
    pub fn cycle_transfer_category(
        &mut self,
        view: &UiView,
        side: TransferSide,
        delta: i32,
    ) -> bool {
        let n = INVENTORY_TABS.len() as i32;
        let cur = self.transfer_cat[side.index()] as i32;
        self.transfer_cat[side.index()] = (cur + delta).rem_euclid(n) as usize;
        self.transfer_cursor[side.index()] = 0;
        let _ = view;
        true
    }

    /// Cycle the sort mode (FO4's Z), keeping the focused
    /// selection on the same stack where it survives.
    pub fn cycle_transfer_sort(&mut self, view: &UiView) -> bool {
        let selected = self.transfer_selected(view).map(|(side, src, _)| (side, src));
        self.transfer_sort = self.transfer_sort.next();
        if let Some((side, src)) = selected {
            let rows = self.transfer_rows(view, side);
            if let Some(ordinal) = rows.iter().position(|&i| i == src) {
                self.transfer_cursor[side.index()] = ordinal;
            }
        }
        true
    }

    fn move_transfer_cursor(&mut self, view: &UiView, delta: i32) -> bool {
        let side = self.transfer_focus;
        let len = self.transfer_rows(view, side).len();
        if len == 0 {
            return false;
        }
        let cur = self.transfer_cursor[side.index()] as i32;
        let next = (cur + delta).clamp(0, len as i32 - 1) as usize;
        if next == self.transfer_cursor[side.index()] {
            return false;
        }
        self.transfer_cursor[side.index()] = next;
        true
    }

    /// Clamp both cursors after a transfer mutated the
    /// lists (stacks moved/merged/emptied under them).
    pub fn clamp_transfer_cursors(&mut self, view: &UiView) {
        for side in [TransferSide::Inventory, TransferSide::Ground] {
            let len = self.transfer_rows(view, side).len();
            let cur = &mut self.transfer_cursor[side.index()];
            *cur = if len == 0 { 0 } else { (*cur).min(len - 1) };
        }
    }

    /// Open the amount popup for the selected stack
    /// (whole-stack default). Only for stacks above one —
    /// a single item has no amount to choose. Opened by
    /// the explicit amount option, never by plain transfer.
    pub fn open_transfer_prompt(&mut self, view: &UiView) -> bool {
        let Some((side, source, row)) = self.transfer_selected(view) else {
            return false;
        };
        if row.count <= 1 {
            return false;
        }
        self.transfer_prompt = Some(TransferPrompt {
            side,
            source,
            qty: row.count as usize,
            count: row.count as usize,
            name: row.name.clone(),
            typed: None,
        });
        true
    }

    /// Set the popup amount directly (1/Half/All quick
    /// choices), clamped to 1..=stack count.
    pub fn set_transfer_prompt_qty(&mut self, qty: usize) -> bool {
        let Some(prompt) = &mut self.transfer_prompt else {
            return false;
        };
        prompt.typed = None;
        let next = qty.clamp(1, prompt.count);
        if next == prompt.qty {
            return false;
        }
        prompt.qty = next;
        true
    }

    pub fn close_transfer_prompt(&mut self) {
        self.transfer_prompt = None;
    }

    /// Transfer-screen keys: CDDA only (Joey 2026-12-09)
    /// — j/k/arrows/PgUp/PgDn cursor (CDDA PICKUP up/down
    /// + paging), Esc exit (QUIT), Enter transfer
    /// (CONFIRM, world-intercepted). Panel/category/sort/
    /// amount/take-all are mouse buttons. Amount popup:
    /// +/-/= adjust (CDDA INCREASE/DECREASE_COUNT), digits
    /// type amount (CDDA quantity entry), Backspace edits,
    /// Esc/q cancels, Enter confirms. No search/marks/
    /// invlets on transfer.
    fn apply_transfer_key(&mut self, key_code: i32, view: &UiView) -> bool {
        if self.transfer_prompt.is_some() {
            match key_code {
                k if k == KEY_ESCAPE => {
                    self.transfer_prompt = None;
                    return true;
                }
                k if k == KEY_ENTER => return false,
                _ => {}
            }
            if key_code == KEY_BACKSPACE {
                return self.backspace_transfer_prompt();
            }
            let Some(ch) = char::from_u32(key_code as u32) else {
                return false;
            };
            return match ch {
                '+' | '=' => self.adjust_transfer_prompt(1),
                '-' => self.adjust_transfer_prompt(-1),
                '0'..='9' => self.type_transfer_prompt(ch as usize - '0' as usize),
                'q' => {
                    self.transfer_prompt = None;
                    true
                }
                _ => false,
            };
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                self.transfer_target = None;
                return true;
            }
            k if k == KEY_ENTER => return false,
            k if k == KEY_UP => return self.move_transfer_cursor(view, -1),
            k if k == KEY_DOWN => return self.move_transfer_cursor(view, 1),
            k if k == KEY_PAGE_UP => return self.move_transfer_cursor(view, -10),
            k if k == KEY_PAGE_DOWN => return self.move_transfer_cursor(view, 10),
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        // Keyboard = CDDA only (Joey 2026-12-09): j/k are
        // CDDA PICKUP up/down. FO4's Q/E category, Z sort,
        // A amount, R take-all, h/l panel switch were
        // invented — removed; all stay mouse buttons.
        match ch {
            'j' => self.move_transfer_cursor(view, 1),
            'k' => self.move_transfer_cursor(view, -1),
            _ => false,
        }
    }


    fn adjust_transfer_prompt(&mut self, delta: i32) -> bool {
        let Some(prompt) = &mut self.transfer_prompt else {
            return false;
        };
        prompt.typed = None;
        let next = (prompt.qty as i32 + delta).clamp(1, prompt.count as i32) as usize;
        if next == prompt.qty {
            return false;
        }
        prompt.qty = next;
        true
    }

    /// Digit entry in the amount popup: digits accumulate
    /// into the typed buffer (first digit replaces the
    /// whole-stack default), clamped to the stack count.
    fn type_transfer_prompt(&mut self, digit: usize) -> bool {
        let Some(prompt) = &mut self.transfer_prompt else {
            return false;
        };
        let typed = (prompt.typed.unwrap_or(0) * 10 + digit).min(prompt.count);
        prompt.typed = Some(typed);
        prompt.qty = typed.max(1);
        true
    }

    fn backspace_transfer_prompt(&mut self) -> bool {
        let Some(prompt) = &mut self.transfer_prompt else {
            return false;
        };
        let Some(typed) = prompt.typed else {
            return false;
        };
        let typed = typed / 10;
        prompt.typed = if typed == 0 { None } else { Some(typed) };
        prompt.qty = typed.max(1);
        true
    }

    // ---- Command palette (slice 5) -------------------------
    pub fn palette_query(&self) -> &str {
        &self.palette_query
    }
    pub fn palette_cursor(&self) -> usize {
        self.palette_cursor
    }
    /// Open the palette over the current state (Esc returns
    /// there). Query and cursor reset per open.
    pub fn open_palette(&mut self) {
        self.palette_prev = self.state;
        self.palette_query.clear();
        self.palette_cursor = 0;
        self.state = UiState::Palette;
    }
    /// Close the palette back to the state it opened over.
    pub fn close_palette(&mut self) {
        self.state = self.palette_prev;
    }
    pub fn set_palette_cursor(&mut self, idx: usize) {
        self.palette_cursor = idx;
    }
    /// The palette's filtered entry list for the current
    /// query: static actions first (mockup-04 order), then
    /// crafting recipes ("Craft {result}") — recipes only
    /// once the query says something, so the empty-query
    /// list is the action index, not 5,629 recipes. Match:
    /// every whitespace token of the query is a substring
    /// of label+detail+keywords (case-insensitive).
    pub fn palette_entries(&self) -> Vec<PaletteEntry> {
        let query = self.palette_query.to_lowercase();
        let tokens: Vec<&str> = query.split_whitespace().collect();
        let matches = |hay: &str| {
            let hay = hay.to_lowercase();
            tokens.iter().all(|t| hay.contains(t))
        };
        let mut out: Vec<PaletteEntry> = PALETTE_ACTIONS
            .iter()
            .filter(|(label, detail, _, kw)| {
                matches(&format!("{label} {detail} {kw}"))
            })
            .map(|(label, detail, key, kw)| PaletteEntry {
                label: label.to_string(),
                detail: detail.to_string(),
                key_hint: key.to_string(),
                keywords: kw.to_string(),
                action: PaletteAction::Key(*key),
            })
            .collect();
        // Options (slice 1): no CDDA key to replay, so it
        // is not in PALETTE_ACTIONS; the entry opens
        // Options with a Gameplay return origin.
        if matches("options settings menu style interface") {
            out.push(PaletteEntry {
                label: "Options".to_string(),
                detail: "menu style and interface settings".to_string(),
                key_hint: String::new(),
                keywords: "options settings".to_string(),
                action: PaletteAction::Options,
            });
        }
        // Managers (slice 8): same shape — unbound
        // DEFAULTMODE actions, opened directly.
        for kind in ManagerKind::ALL {
            if matches(&format!("{} {} {}", kind.label(), kind.detail(), kind.keywords())) {
                out.push(PaletteEntry {
                    label: kind.label().to_string(),
                    detail: kind.detail().to_string(),
                    key_hint: String::new(),
                    keywords: kind.keywords().to_string(),
                    action: PaletteAction::Manager(kind),
                });
            }
        }
        if !tokens.is_empty() {
            if let Some(index) = &self.craft_index {
                for (i, r) in index.recipes.iter().enumerate() {
                    let label = format!("Craft {}", r.result_name);
                    let skill = match (&r.skill_used, r.difficulty) {
                        (Some(s), Some(d)) => format!("{s} {d}"),
                        (Some(s), None) => s.clone(),
                        _ => "no skill".to_string(),
                    };
                    let detail = format!("recipe, {skill}");
                    // Recipe matching is word-prefix, not
                    // substring: "eat" must not flood the
                    // palette with every leather recipe
                    // (mockup 04's query shows actions).
                    let name_l = r.result_name.to_lowercase();
                    let recipe_matches = tokens.iter().all(|t| {
                        *t == "craft"
                            || *t == "make"
                            || name_l
                                .split(|c: char| !c.is_alphanumeric())
                                .any(|w| w.starts_with(t))
                    });
                    if recipe_matches {
                        out.push(PaletteEntry {
                            label,
                            detail,
                            key_hint: "&".to_string(),
                            keywords: "craft make recipe".to_string(),
                            action: PaletteAction::CraftRecipe(i),
                        });
                    }
                    if out.len() >= 200 {
                        break;
                    }
                }
            }
        }
        out
    }
    /// The palette entry under the cursor, if any.
    pub fn palette_selected(&self) -> Option<PaletteEntry> {
        self.palette_entries().into_iter().nth(self.palette_cursor)
    }
    /// Palette recipe entry (PAL-05): open Crafting with
    /// the committed filter set to the recipe's result
    /// name — opens on the recipe, never crafts it.
    pub fn open_crafting_recipe(&mut self, result_name: &str, player_pos: Option<[i32; 3]>) {
        self.open(UiState::Crafting, player_pos);
        self.craft_filter = result_name.to_string();
        self.craft_edit = None;
        self.craft_cache = None;
        self.cursor = 0;
    }
    /// The crafting index's recipe result name (palette
    /// recipe execution resolves it through the Ui, which
    /// owns the index).
    pub fn craft_recipe_result_name(&self, idx: usize) -> Option<String> {
        self.craft_index
            .as_ref()
            .and_then(|ix| ix.recipes.get(idx))
            .map(|r| r.result_name.clone())
    }

    // ---- Character (slice 4) -------------------------------
    pub fn character_tab(&self) -> CharacterTab { self.char_tab }
    pub fn character_part(&self) -> usize { self.char_part }
    pub fn character_modern(&self) -> bool {
        self.effective_menu_style(MenuId::Character) == MenuStyle::Modern
    }
    pub fn set_character_tab(&mut self, tab: CharacterTab) -> bool {
        if self.state != UiState::Character || tab == self.char_tab { return false; }
        self.char_tab = tab;
        true
    }
    pub fn select_character_part(&mut self, part: usize) -> bool {
        if self.state != UiState::Character || part >= 6 || part == self.char_part { return false; }
        self.char_part = part;
        true
    }
    pub fn character_section_collapsed(&self, key: &str) -> bool {
        self.char_collapsed.contains(key)
    }
    pub fn toggle_character_section(&mut self, key: &str) -> bool {
        if self.state != UiState::Character || !self.character_modern() { return false; }
        if !self.char_collapsed.remove(key) {
            self.char_collapsed.insert(key.to_string());
        }
        true
    }

    /// Shared Character content model: Classic grid,
    /// Modern grid fallback and Blitz all read these
    /// sections, so values cannot drift between styles.
    pub fn character_sections(&self, view: &UiView) -> Vec<CharacterSection> {
        let plain = CharacterLine::plain;
        let section = |key: &str, title: &str, lines: Vec<CharacterLine>| CharacterSection {
            key: key.to_string(), title: title.to_string(), lines,
        };
        let parts = view.body_parts.unwrap_or([0; 6]);
        let part_line = |part: usize| CharacterLine {
            text: format!("{}  {} / 100 HP", crate::world::BODY_PART_NAMES[part], parts[part]),
            part: Some(part),
            hp: Some(parts[part]),
        };
        match self.char_tab {
            CharacterTab::Stats => {
                let st = view.stats;
                let mean = parts.iter().sum::<i32>() / 6;
                let v = view.character.vitals;
                vec![
                    section("attributes", "Attributes", vec![
                        plain(format!("Strength: {}", st.strength)),
                        plain(format!("Dexterity: {}", st.dexterity)),
                        plain(format!("Intelligence: {}", st.intelligence)),
                        plain(format!("Perception: {}", st.perception)),
                    ]),
                    section("body", "Body", (0..6).map(part_line).collect()),
                    section("derived", "Derived", vec![
                        plain(format!("Speed: {}", view.speed)),
                        plain(format!("Move balance: {}", view.move_balance)),
                        plain(format!("Overall HP (mean of parts): {mean} / 100")),
                        plain(format!("Carried weight: {:.1} / {:.1} lbs", lbs(view.carried_weight_g), lbs(view.weight_capacity_g))),
                        plain(format!("Stamina: {}%", v.stamina_percent)),
                        plain(format!("Power: {} / {}", view.character.power.0, view.character.power.1)),
                    ]),
                    section("vitals", "Vitals", vec![
                        plain(format!("Focus: {}", v.focus)),
                        plain(format!("Mood: {}", v.mood)),
                        plain(format!("Weariness: {}", v.weariness)),
                        plain(format!("Pain: {}", v.pain)),
                        plain(format!("Thirst: {}", v.thirst)),
                        plain(format!("Hunger: {}", v.hunger)),
                        plain(format!("Rest: {}", v.rest)),
                        plain(format!("Moon: {}", view.character.moon_phase)),
                    ]),
                ]
            }
            CharacterTab::Encumbrance => {
                let enc = character_encumbrance(view);
                let mut sections = Vec::new();
                for part in 0..6 {
                    let mut lines = vec![part_line(part)];
                    let mut any = false;
                    for item in &view.character.worn_armor {
                        for portion in &item.portions {
                            if portion.covers.iter().any(|c| body_part_index(c) == Some(part)) {
                                any = true;
                                let cov = portion.coverage.map(|c| format!("coverage {c}%")).unwrap_or_else(|| "coverage not in defs".to_string());
                                let enc_txt = match (portion.encumbrance_min, portion.encumbrance_max) {
                                    (Some(lo), Some(hi)) => format!("encumbrance {lo}-{hi}"),
                                    (Some(v), None) | (None, Some(v)) => format!("encumbrance {v}"),
                                    (None, None) => "encumbrance not in defs".to_string(),
                                };
                                lines.push(plain(format!("{} - {cov}, {enc_txt}", item.name)));
                            }
                        }
                    }
                    if !any {
                        lines.push(plain("No armor worn on this part".to_string()));
                    }
                    let e = enc[part];
                    let mut total = if e.min == e.max {
                        format!("Encumbrance (def range total): {}", e.min)
                    } else {
                        format!("Encumbrance (def range total): {}-{}", e.min, e.max)
                    };
                    if e.unknown_portions > 0 {
                        total.push_str(&format!(" (+{} portion(s) without encumbrance in defs)", e.unknown_portions));
                    }
                    lines.push(plain(total));
                    sections.push(section(
                        &format!("enc-{}", crate::world::BODY_PART_NAMES[part].to_ascii_lowercase().replace(' ', "-")),
                        crate::world::BODY_PART_NAMES[part],
                        lines,
                    ));
                }
                // Covers outside the six-part model.
                let mut other: Vec<CharacterLine> = Vec::new();
                for item in &view.character.worn_armor {
                    for portion in &item.portions {
                        let extra: Vec<&String> = portion.covers.iter().filter(|c| body_part_index(c).is_none()).collect();
                        if !extra.is_empty() {
                            other.push(plain(format!("{} covers {}", item.name, extra.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", "))));
                        }
                    }
                }
                if !other.is_empty() {
                    other.push(plain("Hands/feet/eyes/mouth are not in the six-part body model".to_string()));
                    sections.push(section("enc-other", "Other covered parts", other));
                }
                sections
            }
            CharacterTab::Skills => {
                let trained: Vec<CharacterLine> = view.character.skills.iter()
                    .filter(|(_, level)| *level > 0)
                    .map(|(id, level)| plain(format!("{id}: {level}")))
                    .collect();
                let untrained: Vec<CharacterLine> = view.character.skills.iter()
                    .filter(|(_, level)| *level <= 0)
                    .map(|(id, level)| plain(format!("{id}: {level}")))
                    .collect();
                vec![
                    section("skills-trained", "Trained skills", if trained.is_empty() {
                        vec![plain("No trained skills yet".to_string())]
                    } else { trained }),
                    section("skills-untrained", "Untrained skills", untrained),
                ]
            }
            CharacterTab::Traits => {
                let lines = if view.character.traits.is_empty() {
                    vec![plain("No traits".to_string())]
                } else {
                    view.character.traits.iter().map(|t| {
                        if t.description.is_empty() {
                            plain(format!("{} - (no description in defs)", t.name))
                        } else {
                            plain(format!("{} - {}", t.name, t.description))
                        }
                    }).collect()
                };
                vec![section("traits", "Traits", lines)]
            }
            CharacterTab::Bionics => {
                let lines = if view.character.bionics.is_empty() {
                    vec![plain("No bionics installed".to_string())]
                } else {
                    view.character.bionics.iter().map(|b| {
                        plain(format!("{} - {}", b.name, if b.activated { "active" } else { "inactive" }))
                    }).collect()
                };
                vec![
                    section("power", "Power", vec![
                        plain(format!("Power: {} / {}", view.character.power.0, view.character.power.1)),
                    ]),
                    section("bionics", "Installed bionics", lines),
                ]
            }
            CharacterTab::Effects => {
                let lines = if view.character.effects.is_empty() {
                    vec![plain("No active effects".to_string())]
                } else {
                    view.character.effects.iter().map(|e| {
                        let dur = e.duration_seconds.map(|d| format!(", {d}s remaining")).unwrap_or_default();
                        plain(format!("{} - intensity {}{dur}", e.name, e.intensity))
                    }).collect()
                };
                let v = view.character.vitals;
                vec![
                    section("effects", "Active effects", lines),
                    section("effects-vitals", "Vitals", vec![
                        plain(format!("Pain: {}", v.pain)),
                        plain(format!("Mood: {}", v.mood)),
                        plain(format!("Focus: {}", v.focus)),
                        plain(format!("Thirst: {}", v.thirst)),
                        plain(format!("Hunger: {}", v.hunger)),
                        plain(format!("Weariness: {}", v.weariness)),
                    ]),
                ]
            }
            CharacterTab::Proficiencies => {
                let lines = if view.character.proficiencies.is_empty() {
                    vec![plain("No proficiencies known".to_string())]
                } else {
                    view.character.proficiencies.iter().map(|p| {
                        plain(format!("{} - {}", p.name, if p.known { "known" } else { "learning" }))
                    }).collect()
                };
                vec![section("proficiencies", "Proficiencies", lines)]
            }
        }
    }

    fn apply_character_key(&mut self, key_code: i32) -> bool {
        match key_code {
            k if k == KEY_ESCAPE => { self.state = UiState::Gameplay; return true; }
            // Tab cycles (CDDA NEXT_TAB). Left/Right tab
            // cycle removed 2026-12-09: CDDA PLAYER_INFO
            // tabs are w/e/r/t/x/c/v, arrows are not tab keys.
            k if k == KEY_TAB => {
                self.char_tab = CharacterTab::from_index(self.char_tab.index() + 1);
                return true;
            }
            k if k == KEY_DOWN => {
                return self.select_character_part((self.char_part + 1) % 6);
            }
            k if k == KEY_UP => {
                return self.select_character_part((self.char_part + 5) % 6);
            }
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else { return false };
        if ch == 'q' {
            self.state = UiState::Gameplay;
            return true;
        }
        if let Some(tab) = CharacterTab::ALL.iter().find(|t| t.key() == ch) {
            return self.set_character_tab(*tab);
        }
        match ch {
            'j' => self.select_character_part((self.char_part + 1) % 6),
            'k' => self.select_character_part((self.char_part + 5) % 6),
            _ => false,
        }
    }

    /// Character tab-bar spans (tab, first col, end col),
    /// shared by grid renderer + click hit-test.
    fn character_tab_spans(&self) -> Vec<(CharacterTab, usize, usize)> {
        let modern = self.character_modern();
        let mut spans = Vec::new();
        let mut col = 2usize;
        for tab in CharacterTab::ALL {
            let label = if modern {
                format!(" {} ", tab.name())
            } else {
                format!("[{}] {}", tab.key(), tab.name())
            };
            let w = label.chars().count();
            spans.push((tab, col, col + w));
            col += w + 1;
        }
        spans
    }

    /// Grid content lines with click metadata:
    /// (text, heading key, part).
    fn character_grid_lines(&self, view: &UiView) -> Vec<(String, Option<String>, Option<usize>)> {
        let modern = self.character_modern();
        let mut out = Vec::new();
        for sec in self.character_sections(view) {
            let collapsed = modern && self.character_section_collapsed(&sec.key);
            let heading = if modern {
                if collapsed {
                    format!("[+] {} ({})", sec.title, sec.lines.len())
                } else {
                    format!("[-] {}", sec.title)
                }
            } else {
                sec.title.clone()
            };
            out.push((heading, Some(sec.key.clone()), None));
            if !collapsed {
                for line in sec.lines {
                    let marker = if line.part == Some(self.char_part) { "> " } else { "  " };
                    out.push((format!("{marker}{}", line.text), None, line.part));
                }
            }
            out.push((String::new(), None, None));
        }
        out
    }

    fn apply_character_click(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        let layout = self.layout();
        if x < 0 || y < 0 { return false; }
        let col = (x as usize) / layout.cell_w.max(1) as usize;
        let row = (y as usize) / layout.cell_h.max(1) as usize;
        if row == 3 {
            for (tab, start, end) in self.character_tab_spans() {
                if col >= start && col < end {
                    return self.set_character_tab(tab);
                }
            }
            return false;
        }
        if row < 5 { return false; }
        let lines = self.character_grid_lines(view);
        let Some((_, heading, part)) = lines.get(row - 5) else { return false };
        if let Some(key) = heading.clone() {
            return self.toggle_character_section(&key);
        }
        if let Some(part) = *part {
            return self.select_character_part(part);
        }
        false
    }

    fn render_character(&mut self, view: &UiView, layout: &Layout) {
        let modern = self.character_modern();
        let lines = self.character_grid_lines(view);
        let spans = self.character_tab_spans();
        let g = &mut self.grid;
        g.clear(COL_BG);
        if layout.cols >= 4 && layout.rows >= 8 {
            g.border(0, 0, layout.cols, layout.rows, COL_FG, COL_BG);
        }
        let title = if modern { "Character (Modern)" } else { "Character" };
        g.text_bold(2, 1, title, COL_ACCENT, COL_BG);
        for (tab, start, _) in spans {
            let label = if modern {
                format!(" {} ", tab.name())
            } else {
                format!("[{}] {}", tab.key(), tab.name())
            };
            if tab == self.char_tab {
                g.text_bold(start, 3, &label, COL_ACCENT, COL_HILITE_BG);
            } else {
                g.text(start, 3, &label, COL_FG, COL_BG);
            }
        }
        let bottom = layout.rows.saturating_sub(3);
        for (i, (text, heading, part)) in lines.iter().enumerate() {
            let y = 5 + i;
            if y > bottom { break; }
            if heading.is_some() {
                g.text_bold(2, y, text, COL_PINK, COL_BG);
            } else if *part == Some(self.char_part) {
                g.fill_bg(1, y, layout.cols.saturating_sub(2), 1, COL_HILITE_BG);
                g.text(2, y, text, COL_ACCENT, COL_HILITE_BG);
            } else {
                g.text(2, y, text, COL_FG, COL_BG);
            }
        }
        if layout.rows >= 4 {
            let footer = if modern {
                "Tab/Left/Right: tab  j/k: body part  Esc: back"
            } else {
                "w/e/r/t/x/c/v: tab  Tab: next tab  j/k: body part  Esc: back"
            };
            g.text(2, layout.rows - 2, footer, COL_DIM, COL_BG);
        }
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

    /// The structured menu state for the Blitz renderer, when
    /// the open menu is Modern (menu redesign slice 1B
    /// follow-up). `None` in Classic and in every state whose
    /// Modern renderer has not landed — the engine then shows
    /// the grid, exactly as before. This slice: Options only,
    /// gated on the global style (Options has no per-menu
    /// override of its own; it is the screen that sets them).
    /// Sent immediately before the accompanying `UiFrame`;
    /// a `UiFrame` with no preceding `MenuView` clears the
    /// engine's Blitz menu.
    pub fn menu_view(&self) -> Option<MenuViewT> {
        if self.state == UiState::Options && self.menu_style == MenuStyle::Modern {
            Some(self.options_menu_view())
        } else {
            None
        }
    }

    /// The Options screen as a `MenuView`, from live state —
    /// the same rows `render_options` draws (radio marks,
    /// override lines, cursor), in wire form. Unconditional
    /// on style: `menu_view` gates publishing, and the
    /// engine's in-process document builder reads this so
    /// there is exactly one row model. The section headings
    /// and the "Applies immediately" note are template text
    /// in the engine's document builder, as they were in
    /// `options_html` before the wire existed.
    pub fn options_menu_view(&self) -> MenuViewT {
        let global = self.menu_style;
        let mark = |style: MenuStyle| if global == style { "(*)" } else { "( )" };
        // Generated object-API tables are #[non_exhaustive]
        // outside proto, so build via Default + field writes
        // (the same pattern as SnapshotT in world.rs).
        let row = |id: String,
                   label: String,
                   detail: Option<String>,
                   kind: MenuRowKind,
                   selected: bool,
                   checked_text: String,
                   grid_row: i32,
                   enabled: bool| {
            let mut row = MenuRowT::default();
            row.id = Some(id);
            row.label = Some(label);
            row.detail = detail;
            row.kind = kind;
            row.selected = selected;
            row.checked_text = Some(checked_text);
            row.grid_row = grid_row;
            row.enabled = enabled;
            row
        };
        let mut rows = vec![
            row(
                "modern-radio".to_string(),
                format!(
                    "{} Modern  -  search, tabs, preview, command palette",
                    mark(MenuStyle::Modern)
                ),
                Some("Same actions as Classic. Nothing removed.".to_string()),
                MenuRowKind::Radio,
                self.cursor == 0,
                mark(MenuStyle::Modern).to_string(),
                Self::OPTIONS_SELECT_ROWS[0] as i32,
                true,
            ),
            row(
                "classic-radio".to_string(),
                format!(
                    "{} Classic  -  menus exactly as in CDDA 0.I-1",
                    mark(MenuStyle::Classic)
                ),
                Some("Parity layout, hotkeys and footers unchanged.".to_string()),
                MenuRowKind::Radio,
                self.cursor == 1,
                mark(MenuStyle::Classic).to_string(),
                Self::OPTIONS_SELECT_ROWS[1] as i32,
                true,
            ),
        ];
        for (i, menu) in MenuId::ALL.iter().enumerate() {
            let checked = match self.menu_override(*menu) {
                Some(style) => style.name().to_string(),
                None => format!("Default ({})", global.name()),
            };
            rows.push(row(
                format!("ov-{}", menu.name().to_ascii_lowercase()),
                format!("{}: {}", menu.name(), checked),
                None,
                MenuRowKind::Row,
                self.cursor == i + 2,
                checked,
                Self::OPTIONS_SELECT_ROWS[i + 2] as i32,
                true,
            ));
        }
        // Video rows (slices 2-3): stable ids video-mode /
        // video-resolution, checked_text carrying the
        // confirmed value — the same rows the grid draws,
        // so Modern row parity holds. `enabled` is explicit
        // on the wire (slice 3) so the document renders the
        // disabled states without parsing display text:
        // both rows disabled before the first echo, the
        // resolution row disabled in Borderless (D2).
        let video_texts = self.video_row_texts();
        let video_enabled = [
            self.video.is_some(),
            matches!(&self.video, Some(v) if v.mode != WindowMode::Borderless),
        ];
        for (i, (id, detail)) in [
            ("video-mode", None),
            // Plan §2.3: sizes are physical pixels; say so
            // where the row can carry a detail line.
            ("video-resolution", Some("Physical pixels.".to_string())),
        ]
        .into_iter()
        .enumerate()
        {
            let (label, checked) = &video_texts[i];
            rows.push(row(
                id.to_string(),
                label.clone(),
                detail,
                MenuRowKind::Row,
                self.cursor == i + 5,
                checked.clone(),
                Self::OPTIONS_SELECT_ROWS[i + 5] as i32,
                video_enabled[i],
            ));
        }
        // Keep/Revert rows (slice 4, D7=A): present only
        // while the engine's echo says a confirm is
        // pending. The prompt + countdown rides the Keep
        // row's detail (the grid draws it as its own line
        // above the rows); checked_text carries the whole
        // seconds left, the value the document pill shows.
        if let Some(confirm) = self.video.as_ref().and_then(|v| v.confirm_text()) {
            let seconds = self
                .video
                .as_ref()
                .map(|v| v.confirm_remaining_ms.div_ceil(1000))
                .unwrap_or(0);
            for (i, (id, label, detail)) in [
                ("video-keep", "Keep", Some(confirm)),
                ("video-revert", "Revert", None),
            ]
            .into_iter()
            .enumerate()
            {
                rows.push(row(
                    id.to_string(),
                    label.to_string(),
                    detail,
                    MenuRowKind::Row,
                    self.cursor == i + 7,
                    format!("{seconds} s"),
                    Self::OPTIONS_SELECT_ROWS[i + 7] as i32,
                    true,
                ));
            }
        }
        let mut view = MenuViewT::default();
        view.menu_id = Some("options".to_string());
        view.title = Some("Options / Interface".to_string());
        view.rows = Some(rows);
        view.cursor = self.cursor as i32;
        view.footer = Some("j/k move   Enter: select   Esc/q: back".to_string());
        view.cell_w = self.font.cell_w;
        view.cell_h = self.font.cell_h;
        view
    }
    // -----------------------------------------------------------------
    // Slice 8 (live-loop publish + Modern HUD): the sim
    // publishes DATA, never pixels. These builders mirror
    // exactly what the engine's in-process document
    // builders read today (`inventory_html` /
    // `crafting_html` / `character_html` in
    // crates/engine/src/blitz_menu.rs, and
    // `render_gameplay` above for the HUD), so an engine
    // template fed only the payload produces the same
    // document. Conventions the template relies on:
    // - Text is raw data, never HTML-escaped; the
    //   template escapes. The in-process builders'
    //   `&nbsp;` separators ride as U+00A0 characters and
    //   their `<br>` as '\n' (footer/header_line).
    // - Count suffixes are NOT baked into labels where a
    //   `count` field exists (item rows); the detail
    //   title has no count field, so it carries the full
    //   "name xN" the pane's <h1> shows.
    // - A button row's `selected` marks the inventory
    //   detail's primary (first) verb, as the document's
    //   `primary` class does.
    // - Clicks with `action_keys` send those keys;
    //   clicks without send `menu-action:<id>` Text
    //   inputs (World::apply_input dispatch, rules.rs).
    // -----------------------------------------------------------------

    /// The Modern Inventory screen as a `MenuView`
    /// (slice 8), mirroring `inventory_html`: tabs,
    /// search + match count, the selector display model
    /// as heading/item rows, the pinned worn pane, the
    /// capacity header line, and the cursor item's
    /// detail pane with exactly `verb_entries` (the
    /// world's `item_action_entries` for the cursor
    /// item — the same set Enter's item-action menu
    /// shows) plus the inert Examine button.
    pub fn inventory_menu_view(
        &mut self,
        view: &UiView,
        verb_entries: &[ActionEntry],
    ) -> MenuViewT {
        self.sel_ensure(view);
        let cursor = self.cursor;
        let tabs: Vec<MenuRowT> = INVENTORY_TABS
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let mut row = MenuRowT::default();
                row.id = Some(format!("tab-{}", name.to_ascii_lowercase()));
                row.label = Some(name.to_string());
                row.kind = MenuRowKind::Row;
                row.selected = i == self.inv_tab;
                row.ordinal = i as i32;
                row
            })
            .collect();
        let mut rows: Vec<MenuRowT> = Vec::new();
        let mut ordinal = 0usize;
        for row in self.sel_rows.clone() {
            match row {
                SelRow::Heading {
                    name,
                    category,
                    collapsed,
                    count,
                } => {
                    let mut r = MenuRowT::default();
                    r.id = Some(format!(
                        "inv-heading-{}",
                        category.to_ascii_lowercase()
                    ));
                    r.label = Some(name);
                    r.kind = MenuRowKind::Heading;
                    r.collapsed = collapsed;
                    r.count = count as i32;
                    rows.push(r);
                }
                SelRow::Item(src) => {
                    if let Some(item) = view.carried_rows.get(src) {
                        let mut r = MenuRowT::default();
                        r.id = Some(format!("inv-row-{ordinal}"));
                        r.label = Some(item.name.clone());
                        r.kind = MenuRowKind::Row;
                        r.selected = ordinal == cursor;
                        r.count = item.count as i32;
                        r.ordinal = ordinal as i32;
                        r.columns = Some(vec![
                            format!(
                                "{:.2} kg",
                                kg(item.weight_g * item.count as u64)
                            ),
                            format!(
                                "{:.2} L",
                                item.volume_ml as f64 * item.count as f64 / 1000.0
                            ),
                        ]);
                        rows.push(r);
                    }
                    ordinal += 1;
                }
            }
        }
        let worn_lines: Vec<MenuLineT> = if view.worn_names.is_empty() {
            vec![menu_line("(none worn)", "")]
        } else {
            view.worn_names
                .iter()
                .map(|name| menu_line(name, ""))
                .collect()
        };
        let vol_ml: u64 = view
            .carried_rows
            .iter()
            .map(|x| x.volume_ml * x.count as u64)
            .sum();
        let longest_mm = view
            .carried_rows
            .iter()
            .map(|x| x.length_mm)
            .max()
            .unwrap_or(0);
        // The capacity line verbatim; the document's
        // &nbsp; separators are U+00A0 in the payload.
        let header_line = format!(
            "Weight {:.1} / {:.1} lbs\u{a0}\u{a0}\u{a0}Volume {:.2} L\u{a0}\u{a0}\u{a0}Longest {} in",
            lbs(view.carried_weight_g),
            lbs(view.weight_capacity_g),
            vol_ml as f64 / 1000.0,
            (longest_mm as f64 / 25.4).round() as i64
        );
        let detail = match self
            .cursor_source()
            .and_then(|src| view.carried_rows.get(src))
        {
            Some(item) => {
                // MenuDetail has no count field: the full
                // "name xN" rides in the title, exactly
                // the pane's <h1>.
                let title = if item.count > 1 {
                    format!("{} x{}", item.name, item.count)
                } else {
                    item.name.clone()
                };
                let description = if item.description.is_empty() {
                    "(no description in defs)".to_string()
                } else {
                    item.description.clone()
                };
                let category = view
                    .item_categories
                    .iter()
                    .find(|(id, _, _)| id == &item.category)
                    .map(|c| c.1.clone())
                    .unwrap_or_else(|| item.category.clone());
                let mut stats = vec![
                    menu_line(
                        "Weight",
                        &format!(
                            "{:.2} kg each, {:.2} kg total",
                            kg(item.weight_g),
                            kg(item.weight_g * item.count as u64)
                        ),
                    ),
                    menu_line(
                        "Volume",
                        &format!(
                            "{:.2} L each, {:.2} L total",
                            item.volume_ml as f64 / 1000.0,
                            item.volume_ml as f64 * item.count as f64 / 1000.0
                        ),
                    ),
                ];
                if item.length_mm > 0 {
                    stats.push(menu_line(
                        "Length",
                        &format!("{:.1} in", item.length_mm as f64 / 25.4),
                    ));
                }
                stats.push(menu_line("Category", &category));
                // Data gap, declared (as in the document):
                // item melee damage is not in the defs.
                stats.push(menu_line("Damage", "not in def data"));
                if view.wielded_name.as_deref() == Some(item.name.as_str()) {
                    stats.push(menu_line("Status", "wielded"));
                }
                if view.worn_names.iter().any(|n| n == &item.name) {
                    stats.push(menu_line("Status", "worn"));
                }
                let mut buttons: Vec<MenuRowT> = verb_entries
                    .iter()
                    .enumerate()
                    .map(|(i, entry)| {
                        let mut label = entry.verb.menu_label().to_string();
                        if let Some(first) = label.get_mut(0..1) {
                            first.make_ascii_uppercase();
                        }
                        let mut b = MenuRowT::default();
                        b.id = Some(format!(
                            "verb-{}",
                            entry.verb.menu_label().replace(' ', "-")
                        ));
                        b.label = Some(format!("{label} ({})", entry.key));
                        b.kind = MenuRowKind::Button;
                        // The document's `primary` class.
                        b.selected = i == 0;
                        b.action_keys =
                            Some(vec![KEY_ENTER, entry.key as i32]);
                        b
                    })
                    .collect();
                // Examine: the detail pane IS the
                // examination; no action keys, no turn.
                let mut examine = MenuRowT::default();
                examine.id = Some("verb-examine".to_string());
                examine.label = Some("Examine".to_string());
                examine.kind = MenuRowKind::Button;
                buttons.push(examine);
                let mut d = MenuDetailT::default();
                d.title = Some(title);
                d.description = Some(description);
                d.stats = Some(stats);
                d.buttons = Some(buttons);
                d.notes = Some(vec![format!(
                    "Only verbs that apply to {} are listed.",
                    item.name
                )]);
                d
            }
            None => {
                let mut d = MenuDetailT::default();
                d.title = Some("(no item selected)".to_string());
                d
            }
        };
        let mut out = MenuViewT::default();
        out.menu_id = Some("inventory".to_string());
        out.title = Some("Inventory".to_string());
        out.rows = Some(rows);
        out.cursor = cursor as i32;
        out.footer = Some(
            "j/k move\u{a0}\u{a0}/ search\u{a0}\u{a0}Enter: actions\u{a0}\u{a0}Esc: back\u{a0}\u{a0}Right-click: actions"
                .to_string(),
        );
        out.cell_w = self.font.cell_w;
        out.cell_h = self.font.cell_h;
        out.tabs = Some(tabs);
        out.search_text = Some(self.sel_filter_text().to_string());
        out.match_count = self.sel_match_count as i32;
        out.detail = Some(Box::new(detail));
        out.panels = Some(vec![menu_group(
            "WORN - pinned, always visible",
            worn_lines,
        )]);
        out.flags = Some(Vec::new());
        out.header_line = Some(header_line);
        out
    }

    /// The Modern Crafting screen as a `MenuView`
    /// (slice 8), mirroring `crafting_html`: category +
    /// subcategory tabs, search + match count, the
    /// can-craft flag, the display rows windowed to the
    /// document's PAGE around the cursor, the window
    /// note, and the selected recipe's detail (verdict,
    /// stats, SKILLS/COMPONENTS/TOOLS/RESULT groups,
    /// favourite + Craft buttons, notes) with the
    /// requirements verdict riding in the payload.
    /// The empty-list message rides in `list_note`
    /// (the document's craft-empty div is under the
    /// rows, where the window note also sits); only if
    /// a window note already occupies `list_note` does
    /// it become a trailing Text row instead.
    pub fn crafting_menu_view(&mut self, view: &UiView) -> MenuViewT {
        let display = self.craft_display(view);
        let tabs: Vec<MenuRowT> = display
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| {
                let mut r = MenuRowT::default();
                r.id = Some(format!("craft-tab-{}", craft_slug(&tab.id)));
                r.label = Some(tab.label.clone());
                r.kind = MenuRowKind::Row;
                r.selected = i == display.tab;
                r.ordinal = i as i32;
                r
            })
            .collect();
        let subtabs: Vec<MenuRowT> = display
            .tabs
            .get(display.tab)
            .map(|tab| {
                tab.subs
                    .iter()
                    .enumerate()
                    .map(|(i, (_, label))| {
                        let mut r = MenuRowT::default();
                        r.id = Some(format!("craft-sub-{i}"));
                        r.label = Some(label.clone());
                        r.kind = MenuRowKind::Row;
                        r.selected = i == display.sub;
                        r.ordinal = i as i32;
                        r
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Window the display rows around the cursor,
        // exactly as the document does (PAGE = 34).
        const PAGE: usize = 34;
        let cursor_line = display
            .rows
            .iter()
            .position(|row| {
                matches!(row, CraftDisplayRow::Recipe(r) if r.ordinal == display.cursor)
            })
            .unwrap_or(0);
        let mut start = cursor_line.saturating_sub(PAGE / 3);
        if start + PAGE > display.rows.len() {
            start = display.rows.len().saturating_sub(PAGE);
        }
        // Keep the section heading with its first
        // windowed row.
        if start > 0
            && matches!(display.rows.get(start), Some(CraftDisplayRow::Recipe(_)))
        {
            if let Some(h) = display.rows[..start]
                .iter()
                .rposition(|row| matches!(row, CraftDisplayRow::Heading { .. }))
            {
                start = h;
            }
        }
        let end = (start + PAGE).min(display.rows.len());
        let mut rows: Vec<MenuRowT> = Vec::new();
        for row in &display.rows[start..end] {
            match row {
                CraftDisplayRow::Heading {
                    key,
                    label,
                    collapsed,
                    count,
                } => {
                    let mut r = MenuRowT::default();
                    r.id = Some(format!("craft-heading-{}", craft_slug(key)));
                    r.label = Some(label.clone());
                    r.kind = MenuRowKind::Heading;
                    r.collapsed = *collapsed;
                    r.count = *count as i32;
                    rows.push(r);
                }
                CraftDisplayRow::Recipe(rec) => {
                    let mut sub_parts: Vec<String> = Vec::new();
                    match (&rec.skill_used, rec.difficulty) {
                        (Some(skill), Some(diff)) => {
                            sub_parts.push(format!("{skill} {diff}"))
                        }
                        (Some(skill), None) => sub_parts.push(skill.clone()),
                        _ => sub_parts.push("no skill".to_string()),
                    }
                    if let Some(t) = &rec.time_text {
                        sub_parts.push(t.clone());
                    }
                    sub_parts.push(rec.verdict.clone());
                    let mut r = MenuRowT::default();
                    r.id = Some(format!("craft-row-{}", rec.ordinal));
                    r.label = Some(rec.name.clone());
                    r.detail = Some(sub_parts.join(" · "));
                    r.kind = MenuRowKind::Row;
                    r.selected = rec.ordinal == display.cursor;
                    r.favorite = rec.favorite;
                    r.craftable = rec.can_craft;
                    r.ordinal = rec.ordinal as i32;
                    rows.push(r);
                }
            }
        }
        let mut list_note = if display.rows.len() > end - start {
            format!(
                "Showing part of {} matches — search, tabs or collapse sections to narrow.",
                display.match_count
            )
        } else {
            String::new()
        };
        if let Some(msg) = &display.empty_message {
            if list_note.is_empty() {
                list_note = msg.clone();
            } else {
                let mut r = MenuRowT::default();
                r.id = Some("craft-empty".to_string());
                r.label = Some(msg.clone());
                r.kind = MenuRowKind::Text;
                rows.push(r);
            }
        }
        let (detail, requirements) = match &display.selected {
            Some(d) => {
                let skill = match (&d.skill_used, d.difficulty) {
                    (Some(s), Some(diff)) => format!("{s} {diff}"),
                    (Some(s), None) => s.clone(),
                    _ => "none".to_string(),
                };
                let mut stats = vec![menu_line("Skill", &skill)];
                if let Some(t) = &d.time_text {
                    stats.push(menu_line("Time", t));
                }
                stats.push(menu_line("Craftable in the dark?", d.dark_text));
                stats.push(menu_line("Nearby", &d.nearby.to_string()));
                let req_group = |title: &str, reqs: &[CraftRequirement]| {
                    let lines = if reqs.is_empty() {
                        vec![menu_ok_line("none required", true)]
                    } else {
                        reqs.iter()
                            .map(|r| menu_ok_line(&r.text, r.ok))
                            .collect()
                    };
                    menu_group(title, lines)
                };
                let mut result_lines: Vec<MenuLineT> = Vec::new();
                if !d.materials.is_empty() {
                    result_lines.push(menu_line(
                        "Material",
                        &d.materials.join(", "),
                    ));
                }
                for (label, value) in [
                    ("Volume", &d.volume_text),
                    ("Weight", &d.weight_text),
                    ("Length", &d.length_text),
                    ("Category", &d.category),
                    ("Price", &d.price_text),
                ] {
                    if let Some(v) = value {
                        result_lines.push(menu_line(label, v));
                    }
                }
                let description = if d.description.is_empty() {
                    "(no description in defs)".to_string()
                } else {
                    d.description.clone()
                };
                let mut favorite = MenuRowT::default();
                favorite.id = Some("craft-favorite".to_string());
                favorite.label = Some(
                    if d.favorite {
                        "★ Favorite"
                    } else {
                        "☆ Favorite"
                    }
                    .to_string(),
                );
                favorite.kind = MenuRowKind::Button;
                favorite.favorite = d.favorite;
                favorite.action_keys = Some(vec!['*' as i32]);
                let mut craft = MenuRowT::default();
                craft.id = Some("craft-button".to_string());
                // The button text is "[ Enter ] Craft
                // {name}"; the payload label is the name,
                // the template adds the fixed prefix and
                // the disabled class from the verdict.
                craft.label = Some(d.name.clone());
                craft.kind = MenuRowKind::Button;
                craft.craftable = d.can_craft;
                craft.action_keys = Some(vec![KEY_ENTER]);
                let note = if d.can_craft {
                    "Requirements met. Crafting takes the recipe time."
                        .to_string()
                } else {
                    format!(
                        "Missing: {}. Attempting the craft lists what is missing.",
                        d.missing.join(", ")
                    )
                };
                let mut detail = MenuDetailT::default();
                detail.title = Some(d.name.clone());
                detail.description = Some(description);
                detail.verdict = Some(d.verdict.clone());
                detail.verdict_ok = d.can_craft;
                detail.has_verdict = true;
                detail.stats = Some(stats);
                detail.groups = Some(vec![
                    req_group("SKILLS", &d.skills),
                    req_group("COMPONENTS", &d.components),
                    req_group("TOOLS", &d.tools),
                    menu_group("RESULT", result_lines),
                ]);
                detail.buttons = Some(vec![favorite, craft]);
                detail.notes = Some(vec![
                    note,
                    "Failure chance and learned state are not simulated."
                        .to_string(),
                ]);
                (detail, Some(Box::new(d.verdict_view.to_proto())))
            }
            None => {
                let mut detail = MenuDetailT::default();
                detail.title = Some("(no recipe selected)".to_string());
                (detail, None)
            }
        };
        let mut out = MenuViewT::default();
        out.menu_id = Some("crafting".to_string());
        out.title = Some("Crafting".to_string());
        out.rows = Some(rows);
        out.cursor = display.cursor as i32;
        out.footer = Some(
            "j/k move\u{a0}\u{a0}/ search\u{a0}\u{a0}* favorite\u{a0}\u{a0}Tab: category\u{a0}\u{a0}Left/Right: subcategory\nEnter: craft\u{a0}\u{a0}Esc: back"
                .to_string(),
        );
        out.cell_w = self.font.cell_w;
        out.cell_h = self.font.cell_h;
        out.tabs = Some(tabs);
        out.subtabs = Some(subtabs);
        out.search_text = Some(display.filter.clone());
        out.match_count = display.match_count as i32;
        out.detail = Some(Box::new(detail));
        out.flags = Some(if display.can_craft_only {
            vec!["can_craft_only".to_string()]
        } else {
            Vec::new()
        });
        out.list_note = Some(list_note);
        out.requirements = requirements;
        out
    }

    /// The Modern Character screen as a `MenuView`
    /// (slice 8), mirroring `character_html`: the seven
    /// tabs, the body-part panel (rendered as the body
    /// map on Stats/Encumbrance — the `body_map` flag),
    /// the shared sections as heading/text rows
    /// (collapsed sections carry no lines, as in the
    /// document), and the selected part's detail pane.
    /// Body-panel lines are in the document's map
    /// layout order (head; l-arm, torso, r-arm; l-leg,
    /// r-leg); each line's id carries its part index.
    pub fn character_menu_view(&mut self, view: &UiView) -> MenuViewT {
        let tab = self.char_tab;
        let selected_part = self.char_part;
        let parts = view.body_parts.unwrap_or([0; 6]);
        let tabs: Vec<MenuRowT> = CharacterTab::ALL
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut r = MenuRowT::default();
                r.id = Some(format!("char-tab-{}", t.slug()));
                r.label = Some(t.name().to_string());
                r.kind = MenuRowKind::Row;
                r.selected = *t == tab;
                r.ordinal = i as i32;
                r
            })
            .collect();
        let body_lines: Vec<MenuLineT> = [
            crate::world::BP_HEAD,
            crate::world::BP_L_ARM,
            crate::world::BP_TORSO,
            crate::world::BP_R_ARM,
            crate::world::BP_L_LEG,
            crate::world::BP_R_LEG,
        ]
        .iter()
        .map(|&part| {
            let mut line = menu_line(
                crate::world::BODY_PART_NAMES[part],
                &format!("{}%", parts[part]),
            );
            line.id = Some(format!("char-part-{part}"));
            line.selected = part == selected_part;
            line
        })
        .collect();
        let mut rows: Vec<MenuRowT> = Vec::new();
        for sec in self.character_sections(view) {
            let collapsed = self.character_section_collapsed(&sec.key);
            let mut heading = MenuRowT::default();
            heading.id = Some(format!("char-heading-{}", sec.key));
            heading.label = Some(sec.title.clone());
            heading.kind = MenuRowKind::Heading;
            heading.collapsed = collapsed;
            heading.count = sec.lines.len() as i32;
            rows.push(heading);
            if !collapsed {
                for line in &sec.lines {
                    let mut r = MenuRowT::default();
                    r.id = Some(match line.part {
                        Some(part) => format!("char-row-part-{part}"),
                        None => String::new(),
                    });
                    r.label = Some(line.text.clone());
                    r.kind = MenuRowKind::Text;
                    r.selected = line.part == Some(selected_part);
                    if let Some(part) = line.part {
                        r.ordinal = part as i32;
                    }
                    rows.push(r);
                }
            }
        }
        // Detail pane: selected part, stats, armor worn
        // on the part, effects — the document's facts.
        let hp = parts[selected_part];
        let enc = character_encumbrance(view)[selected_part];
        let mut armor_lines: Vec<MenuLineT> = Vec::new();
        for item in &view.character.worn_armor {
            for portion in &item.portions {
                if portion
                    .covers
                    .iter()
                    .any(|c| body_part_index(c) == Some(selected_part))
                {
                    let cov = portion
                        .coverage
                        .map(|c| format!("coverage {c}%"))
                        .unwrap_or_else(|| {
                            "coverage not in defs".to_string()
                        });
                    let enc_txt = match (
                        portion.encumbrance_min,
                        portion.encumbrance_max,
                    ) {
                        (Some(lo), Some(hi)) => {
                            format!("encumbrance {lo}-{hi}")
                        }
                        (Some(v), None) | (None, Some(v)) => {
                            format!("encumbrance {v}")
                        }
                        (None, None) => {
                            "encumbrance not in defs".to_string()
                        }
                    };
                    armor_lines.push(menu_line(
                        "",
                        &format!("{} - {cov}, {enc_txt}", item.name),
                    ));
                }
            }
        }
        if armor_lines.is_empty() {
            armor_lines.push(menu_line("", "No armor worn on this part"));
        }
        let effect_lines: Vec<MenuLineT> =
            if view.character.effects.is_empty() {
                vec![menu_line("", "No active effects")]
            } else {
                view.character
                    .effects
                    .iter()
                    .map(|e| {
                        menu_line(
                            "",
                            &format!(
                                "{} - intensity {}",
                                e.name, e.intensity
                            ),
                        )
                    })
                    .collect()
            };
        let st = view.stats;
        let v = view.character.vitals;
        let mut detail = MenuDetailT::default();
        detail.title = Some(format!(
            "{} - {}%",
            crate::world::BODY_PART_NAMES[selected_part],
            hp
        ));
        detail.stats = Some(vec![
            menu_line("Str", &st.strength.to_string()),
            menu_line("Dex", &st.dexterity.to_string()),
            menu_line("Int", &st.intelligence.to_string()),
            menu_line("Per", &st.perception.to_string()),
            menu_line("Speed", &view.speed.to_string()),
            menu_line(
                "Encumbrance (def range)",
                &format!("{}-{}", enc.min, enc.max),
            ),
            menu_line("Focus", &v.focus.to_string()),
            menu_line("Mood", &v.mood.to_string()),
            menu_line("Pain", &v.pain.to_string()),
            menu_line("Thirst", &v.thirst.to_string()),
            menu_line("Hunger", &v.hunger.to_string()),
            menu_line("Weariness", &v.weariness.to_string()),
        ]);
        detail.groups = Some(vec![
            menu_group("ARMOR ON THIS PART", armor_lines),
            menu_group("EFFECTS", effect_lines),
        ]);
        let mut out = MenuViewT::default();
        out.menu_id = Some("character".to_string());
        out.title = Some("Character".to_string());
        out.rows = Some(rows);
        out.cursor = selected_part as i32;
        out.footer = Some(
            "Tab: next tab\u{a0}\u{a0}j/k: body part\u{a0}\u{a0}Esc: back"
                .to_string(),
        );
        out.cell_w = self.font.cell_w;
        out.cell_h = self.font.cell_h;
        out.tabs = Some(tabs);
        out.detail = Some(Box::new(detail));
        out.panels = Some(vec![menu_group("", body_lines)]);
        out.flags = Some(
            if matches!(tab, CharacterTab::Stats | CharacterTab::Encumbrance) {
                vec!["body_map".to_string()]
            } else {
                Vec::new()
            },
        );
        out
    }

    // -----------------------------------------------------------------
    // Slice 8b (live-loop publish for the remaining Modern
    // menus): payload builders mirroring the engine's
    // in-process documents (`transfer_html` / `selector_html`
    // / `item_action_html` / `palette_html` / `look_html` /
    // `extended_desc_html` / `wait_html` / `log_html` /
    // `main_menu_html` / `context_html` in
    // crates/engine/src/blitz_menu.rs), which now delegate
    // through these builders, so payload and in-process
    // documents are byte-identical. The 8a conventions hold
    // (raw text, U+00A0 for `&nbsp;`, '\n' for `<br>`,
    // formatted columns/strings sim-side); 8b additions:
    // - `detail.buttons` carries every document button not
    //   in rows/tabs (footer, prompt, controls-row and
    //   panel buttons); the template renders each where it
    //   belongs by id. A button with `action_keys` sends
    //   those keys on click; without, the click is a
    //   mouse-only `menu-action:<id>` (rules.rs dispatch).
    // - A row's `checked_text` carries its tag/check/key
    //   hint text verbatim (transfer [worn]/[wielded] tags,
    //   selector [x] check, palette key hint); a text
    //   row's `detail` carries its CSS class token
    //   (look/description lines).
    // - `panels` carries the transfer panels (+ the amount
    //   prompt as a third group when open) and the
    //   look/targeting info lines (label = class token,
    //   value = the formatted line).
    // No schema change: the 8a payload shape carries every
    // 8b menu.
    // -----------------------------------------------------------------

    /// Base `MenuView` for an 8b builder: id, title, cell
    /// metrics; the builder fills the rest.
    fn menu_view_base(&self, menu_id: &str, title: &str) -> MenuViewT {
        let mut out = MenuViewT::default();
        out.menu_id = Some(menu_id.to_string());
        out.title = Some(title.to_string());
        out.cell_w = self.font.cell_w;
        out.cell_h = self.font.cell_h;
        out
    }

    /// The FO4 transfer screen as a `MenuView` (slice 8b),
    /// mirroring `transfer_html`: both panels' flat rows
    /// (left then right, ids carry the side), category
    /// arrows in `tabs`, panel titles/categories/footers
    /// in `panels`, the focused side in `flags`, the
    /// selected stack's detail, footer + amount-option +
    /// prompt buttons in `detail.buttons`, and the amount
    /// popup as a third panel group when open.
    pub fn transfer_menu_view(&self, view: &UiView) -> MenuViewT {
        let focus = self.transfer_focus;
        let mut rows: Vec<MenuRowT> = Vec::new();
        let mut panels: Vec<MenuGroupT> = Vec::new();
        for side in [TransferSide::Inventory, TransferSide::Ground] {
            let (slug, title) = match side {
                TransferSide::Inventory => ("left", "MY INVENTORY"),
                TransferSide::Ground => ("right", "GROUND"),
            };
            let cat = INVENTORY_TABS[self.transfer_category(side)];
            let src = self.transfer_source(view, side);
            let cursor = self.transfer_cursor(side);
            for (ordinal, &src_i) in self.transfer_rows(view, side).iter().enumerate() {
                let Some(item) = src.get(src_i) else { continue };
                let mut r = MenuRowT::default();
                r.id = Some(format!("tr-row-{slug}-{ordinal}"));
                r.label = Some(item.name.clone());
                r.kind = MenuRowKind::Row;
                r.selected = ordinal == cursor;
                r.count = item.count as i32;
                r.ordinal = ordinal as i32;
                r.checked_text = Some(
                    match (item.worn, item.wielded) {
                        (true, true) => "worn wielded",
                        (true, false) => "worn",
                        (false, true) => "wielded",
                        (false, false) => "",
                    }
                    .to_string(),
                );
                r.columns = Some(vec![format!(
                    "{:.2} kg",
                    kg(item.weight_g * item.count as u64)
                )]);
                rows.push(r);
            }
            let foot = match side {
                TransferSide::Inventory => format!(
                    "Weight {:.1}/{:.1} lbs",
                    lbs(view.carried_weight_g),
                    lbs(view.weight_capacity_g)
                ),
                TransferSide::Ground => {
                    format!("Sort: {}", self.transfer_sort().name())
                }
            };
            panels.push(menu_group(
                title,
                vec![menu_line("category", cat), menu_line("foot", &foot)],
            ));
        }
        if let Some(prompt) = self.transfer_prompt() {
            panels.push(menu_group(
                "prompt",
                vec![
                    menu_line("verb", prompt.verb()),
                    menu_line("name", &prompt.name),
                    menu_line("qty", &prompt.qty.to_string()),
                    menu_line("count", &prompt.count.to_string()),
                ],
            ));
        }
        let selected = self.transfer_selected(view);
        let mut buttons: Vec<MenuRowT> = Vec::new();
        let detail = match &selected {
            Some((side, _src, item)) => {
                let title = if item.count > 1 {
                    format!("{} ({})", item.name, item.count)
                } else {
                    item.name.clone()
                };
                let description = if item.description.is_empty() {
                    "(no description in defs)".to_string()
                } else {
                    item.description.clone()
                };
                let mut stats = vec![
                    menu_line(
                        "Weight",
                        &format!("{:.2} kg", kg(item.weight_g)),
                    ),
                    menu_line(
                        "Volume",
                        &format!("{:.2} L", item.volume_ml as f64 / 1000.0),
                    ),
                ];
                if let Some(price) = item.price_cents {
                    stats.push(menu_line(
                        "Value",
                        &format!("${}.{:02}", price.abs() / 100, price.abs() % 100),
                    ));
                }
                if item.count > 1 {
                    let verb = match side {
                        TransferSide::Ground => "Take",
                        TransferSide::Inventory => "Drop",
                    };
                    let mut b = menu_button(
                        "tr-amount-option",
                        &format!("{verb} amount…"),
                        &[],
                    );
                    b.selected = true;
                    buttons.push(b);
                }
                let mut d = MenuDetailT::default();
                d.title = Some(title);
                d.description = Some(description);
                d.stats = Some(stats);
                d
            }
            None => {
                let mut d = MenuDetailT::default();
                d.title = Some("(nothing selected)".to_string());
                d
            }
        };
        buttons.push(menu_button("tr-transfer", "TRANSFER", &[KEY_ENTER]));
        if let Some((side, _src, item)) = &selected {
            if item.count > 1 {
                let verb = match side {
                    TransferSide::Ground => "TAKE",
                    TransferSide::Inventory => "DROP",
                };
                buttons.push(menu_button(
                    "tr-amount",
                    &format!("{verb} AMOUNT…"),
                    &[],
                ));
            }
        }
        buttons.push(menu_button("tr-take-all", "TAKE ALL", &[]));
        buttons.push(menu_button("tr-sort", "SORT", &[]));
        buttons.push(menu_button("tr-exit", "EXIT", &[KEY_ESCAPE]));
        if let Some(prompt) = self.transfer_prompt() {
            buttons.push(menu_button("tr-prompt-minus", "-", &['-' as i32]));
            buttons.push(menu_button("tr-prompt-plus", "+", &['+' as i32]));
            buttons.push(menu_button("tr-prompt-one", "1", &[]));
            buttons.push(menu_button("tr-prompt-half", "Half", &[]));
            buttons.push(menu_button("tr-prompt-all", "All", &[]));
            buttons.push(menu_button(
                "tr-prompt-confirm",
                &format!("{} {}", prompt.verb(), prompt.qty),
                &[KEY_ENTER],
            ));
            buttons.push(menu_button("tr-prompt-cancel", "Cancel", &[KEY_ESCAPE]));
        }
        let mut detail = detail;
        detail.buttons = Some(buttons);
        let title = match self.state {
            UiState::Pickup => "Pick up",
            UiState::Drop => "Drop",
            UiState::DropAdjacent => "Drop adjacent",
            _ => "Transfer",
        };
        let mut out = self.menu_view_base("transfer", title);
        out.rows = Some(rows);
        out.cursor = self.transfer_cursor(focus) as i32;
        out.tabs = Some(vec![
            menu_button("tr-cat-left-prev", "<", &[]),
            menu_button("tr-cat-left-next", ">", &[]),
            menu_button("tr-cat-right-prev", "<", &[]),
            menu_button("tr-cat-right-next", ">", &[]),
        ]);
        out.detail = Some(Box::new(detail));
        out.panels = Some(panels);
        out.flags = Some(vec![
            match focus {
                TransferSide::Inventory => "focus-left",
                TransferSide::Ground => "focus-right",
            }
            .to_string(),
        ]);
        out
    }

    /// The mockup-06 selector as a `MenuView` (slice 8b),
    /// mirroring `selector_html`'s non-transfer shape
    /// (VerbSelect in the live loop; Pickup/Drop/
    /// DropAdjacent in Modern are the transfer screen):
    /// search + match count, heading/item rows with check
    /// state and quantity suffix, the capacity header
    /// line, quantity controls (selector states), and the
    /// cursor item's detail with confirm/mark-all.
    pub fn selector_menu_view(&mut self, view: &UiView) -> MenuViewT {
        self.sel_ensure(view);
        let state = self.state;
        let selector = state.is_selector();
        let title = match state {
            UiState::Pickup => "Pick up".to_string(),
            UiState::Drop => "Drop".to_string(),
            UiState::DropAdjacent => "Drop adjacent".to_string(),
            _ => self.verb.title().to_string(),
        };
        let src: &[UiItemRow] = match state {
            UiState::Pickup => &view.ground_rows,
            UiState::VerbSelect => &view.verb_rows,
            _ => &view.carried_rows,
        };
        let cursor = self.cursor;
        let mut rows: Vec<MenuRowT> = Vec::new();
        let mut ordinal = 0usize;
        for row in self.sel_rows.clone() {
            match row {
                SelRow::Heading {
                    name,
                    category,
                    collapsed,
                    count,
                } => {
                    let mut r = MenuRowT::default();
                    r.id = Some(format!(
                        "sel-heading-{}",
                        category.to_ascii_lowercase()
                    ));
                    r.label = Some(name);
                    r.kind = MenuRowKind::Heading;
                    r.collapsed = collapsed;
                    r.count = count as i32;
                    rows.push(r);
                }
                SelRow::Item(src_i) => {
                    if let Some(item) = src.get(src_i) {
                        let mut r = MenuRowT::default();
                        r.id = Some(format!("sel-row-{ordinal}"));
                        r.label = Some(item.name.clone());
                        r.kind = MenuRowKind::Row;
                        r.selected = ordinal == cursor;
                        r.count = item.count as i32;
                        r.ordinal = ordinal as i32;
                        if selector {
                            r.checked_text = Some(
                                if self.is_marked(src_i) {
                                    "[x]"
                                } else {
                                    "[ ]"
                                }
                                .to_string(),
                            );
                            if self.sel_quantity(src_i) > 1 {
                                r.detail = Some(format!(
                                    " (take {})",
                                    self.sel_quantity(src_i)
                                ));
                            }
                        }
                        r.columns = Some(vec![
                            format!(
                                "{:.2} kg",
                                kg(item.weight_g * item.count as u64)
                            ),
                            format!(
                                "{:.2} L",
                                item.volume_ml as f64 * item.count as f64 / 1000.0
                            ),
                        ]);
                        rows.push(r);
                    }
                    ordinal += 1;
                }
            }
        }
        let vol_ml: u64 = view
            .carried_rows
            .iter()
            .map(|x| x.volume_ml * x.count as u64)
            .sum();
        let header_line = format!(
            "Capacity: {:.1} / {:.1} lbs\u{a0}\u{a0}\u{a0}Volume: {:.2} L",
            lbs(view.carried_weight_g),
            lbs(view.weight_capacity_g),
            vol_ml as f64 / 1000.0
        );
        let confirm_label = match state {
            UiState::Pickup => "Take (pick up)".to_string(),
            UiState::Drop => "Drop".to_string(),
            UiState::DropAdjacent => "Drop adjacent...".to_string(),
            _ => {
                let mut label = self.verb.menu_label().to_string();
                if let Some(first) = label.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                label
            }
        };
        let cursor_src = self.cursor_source();
        let mut buttons: Vec<MenuRowT> = Vec::new();
        if selector {
            buttons.push(menu_button("sel-mark-all", "Mark all", &[',' as i32]));
            buttons.push(menu_button("sel-qty-minus", "-", &['-' as i32]));
            buttons.push(menu_button("sel-qty-plus", "+", &['+' as i32]));
        }
        let detail = match cursor_src.and_then(|s| src.get(s)) {
            Some(item) => {
                let title = if item.count > 1 {
                    format!("{} x{} - actions", item.name, item.count)
                } else {
                    format!("{} - actions", item.name)
                };
                let description = if item.description.is_empty() {
                    "(no description in defs)".to_string()
                } else {
                    item.description.clone()
                };
                let mut confirm =
                    menu_button("sel-confirm", &confirm_label, &[KEY_ENTER]);
                confirm.selected = true;
                buttons.push(confirm);
                buttons.push(menu_button(
                    "sel-mark-all-2",
                    "Mark all",
                    &[',' as i32],
                ));
                let mut d = MenuDetailT::default();
                d.title = Some(title);
                d.description = Some(description);
                d.stats = Some(vec![
                    menu_line(
                        "Weight",
                        &format!("{:.2} kg each", kg(item.weight_g)),
                    ),
                    menu_line(
                        "Volume",
                        &format!("{:.2} L each", item.volume_ml as f64 / 1000.0),
                    ),
                ]);
                d.notes = Some(vec![format!(
                    "{} marked. Enter confirms; quantity costs a turn per unit beyond the first stack.",
                    self.marked_count()
                )]);
                d
            }
            None => {
                let mut confirm =
                    menu_button("sel-confirm", &confirm_label, &[KEY_ENTER]);
                confirm.selected = true;
                buttons.push(confirm);
                let mut d = MenuDetailT::default();
                d.title = Some("(nothing selected)".to_string());
                d
            }
        };
        let mut detail = detail;
        detail.buttons = Some(buttons);
        let qty_lines = if selector {
            let (qty, count) = match cursor_src.and_then(|s| src.get(s).map(|r| (s, r))) {
                Some((s, row)) => (self.sel_quantity(s), row.count),
                None => (0, 0),
            };
            vec![
                menu_line("qty", &qty.to_string()),
                menu_line("count", &count.to_string()),
            ]
        } else {
            Vec::new()
        };
        let mut out = self.menu_view_base("selector", &title);
        out.rows = Some(rows);
        out.cursor = cursor as i32;
        out.footer = Some(
            if selector {
                "Click: mark\u{a0}\u{a0}, mark all\u{a0}\u{a0}+/- quantity\u{a0}\u{a0}/ search\u{a0}\u{a0}Enter: confirm\u{a0}\u{a0}Esc: back"
            } else {
                "Click: select\u{a0}\u{a0}/ search\u{a0}\u{a0}Enter: confirm\u{a0}\u{a0}Esc: back"
            }
            .to_string(),
        );
        out.search_text = Some(self.sel_filter_text().to_string());
        out.match_count = self.sel_match_count as i32;
        out.detail = Some(Box::new(detail));
        out.panels = Some(vec![menu_group("", qty_lines)]);
        out.flags = Some(if selector {
            vec!["selector".to_string()]
        } else {
            Vec::new()
        });
        out.header_line = Some(header_line);
        out
    }

    /// The item-action menu as a `MenuView` (slice 8b),
    /// mirroring `item_action_html`: the cursor item and
    /// exactly its applicable verbs, each button carrying
    /// its item-action hotkey.
    pub fn item_action_menu_view(&self, view: &UiView) -> MenuViewT {
        let item_name = self
            .action_source
            .and_then(|s| view.carried_rows.get(s))
            .map(|r| r.name.clone())
            .unwrap_or_default();
        let rows: Vec<MenuRowT> = view
            .action_entries
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let mut label = entry.verb.menu_label().to_string();
                if let Some(first) = label.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                let mut r = menu_button(
                    &format!(
                        "sel-verb-{}",
                        entry.verb.menu_label().replace(' ', "-")
                    ),
                    &format!("{label} ({})", entry.key),
                    &[entry.key as i32],
                );
                r.selected = i == self.action_cursor;
                r.ordinal = i as i32;
                r
            })
            .collect();
        let mut detail = MenuDetailT::default();
        detail.title = Some(format!("{item_name} - actions"));
        detail.notes = Some(vec![format!(
            "Only verbs that apply to {item_name} are listed. Esc: back"
        )]);
        let mut out = self.menu_view_base("item-action", &item_name);
        out.rows = Some(rows);
        out.cursor = self.action_cursor as i32;
        out.detail = Some(Box::new(detail));
        out
    }

    /// The command palette as a `MenuView` (slice 8b),
    /// mirroring `palette_html`: query text, the filtered
    /// entries windowed to the document's page around the
    /// cursor (global ordinals in the row ids), key hints
    /// in `checked_text`. A row click is mouse-only
    /// (select + Enter in the dispatch).
    pub fn palette_menu_view(&self) -> MenuViewT {
        let entries = self.palette_entries();
        let cursor = self.palette_cursor;
        let page = 14usize;
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        let rows: Vec<MenuRowT> = entries
            .iter()
            .enumerate()
            .skip(top)
            .take(page)
            .map(|(i, entry)| {
                let mut r = MenuRowT::default();
                r.id = Some(format!("pal-row-{i}"));
                r.label = Some(entry.label.clone());
                r.detail = Some(entry.detail.clone());
                r.kind = MenuRowKind::Row;
                r.selected = i == cursor;
                r.checked_text = Some(entry.key_hint.clone());
                r.ordinal = i as i32;
                r
            })
            .collect();
        let mut out = self.menu_view_base("palette", "Command palette");
        out.rows = Some(rows);
        out.cursor = cursor as i32;
        out.footer = Some(
            "Type what you want to do. No hotkey to memorize.\nEvery palette entry runs the same action as its key. F4 or Esc: back"
                .to_string(),
        );
        out.search_text = Some(self.palette_query.clone());
        out.match_count = entries.len() as i32;
        out
    }

    /// Look / targeting as a `MenuView` (slice 8b),
    /// mirroring `look_html`: targeting facts as a panel
    /// group (label = class token, value = formatted
    /// line), the tile's info lines as text rows (detail
    /// = class token), the action buttons, and the
    /// direction pad in `tabs` (each pad button carries
    /// its vi key; the template draws the fixed pad).
    pub fn look_menu_view(&self, view: &UiView) -> MenuViewT {
        let targeting = self.state == UiState::Targeting;
        let throw = self.target_throw.is_some();
        let title = if targeting && throw {
            "Throw"
        } else if targeting {
            "Fire"
        } else {
            "Look around"
        };
        let mut info: Vec<MenuLineT> = Vec::new();
        if targeting {
            if let Some(t) = &view.target {
                if let Some(item) = &t.throw_item {
                    info.push(menu_line(
                        "rem-accent",
                        &format!("Throwing: {item}"),
                    ));
                }
                if let Some(gun) = &t.gun_name {
                    info.push(menu_line("rem-accent", &format!("Weapon: {gun}")));
                    for (name, n, sel) in &t.ammo {
                        info.push(menu_line(
                            if *sel { "rem-accent" } else { "rem-dim" },
                            &format!(
                                "Ammo: {name} x{n}{}",
                                if *sel { " (selected)" } else { "" }
                            ),
                        ));
                    }
                    info.push(menu_line(
                        "rem-accent",
                        &format!("Mode: {}", t.mode),
                    ));
                }
                info.push(menu_line(
                    if t.in_range { "rem-accent" } else { "rem-warn" },
                    &format!(
                        "Distance: {}.{} / {} tiles{}",
                        t.distance_tenths / 10,
                        (t.distance_tenths % 10).abs(),
                        t.max_range,
                        if t.in_range { "" } else { " (out of range)" }
                    ),
                ));
            }
        }
        let rows: Vec<MenuRowT> = view
            .look_lines
            .iter()
            .map(|line| {
                let mut r = MenuRowT::default();
                r.id = Some(String::new());
                r.label = Some(line.text.clone());
                r.detail = Some(
                    match line.kind {
                        LookLineKind::Area => "rem-area",
                        LookLineKind::Name => "rem-name",
                        LookLineKind::Body => "rem-body",
                        LookLineKind::Warn => "rem-warn",
                    }
                    .to_string(),
                );
                r.kind = MenuRowKind::Text;
                r
            })
            .collect();
        let buttons = if targeting && throw {
            vec![
                menu_button("rem-confirm", "Confirm throw", &[KEY_ENTER]),
                menu_button("rem-close", "Cancel", &[KEY_ESCAPE]),
            ]
        } else if targeting {
            vec![
                menu_button("rem-confirm", "Confirm target", &[KEY_ENTER]),
                menu_button("rem-ammo", "Switch ammo", &['o' as i32]),
                menu_button("rem-mode", "Switch mode", &['s' as i32]),
                menu_button("rem-close", "Cancel", &[KEY_ESCAPE]),
            ]
        } else {
            let fs = if self.look_fast_scroll { "on" } else { "off" };
            vec![
                menu_button(
                    "rem-extended",
                    "Extended description",
                    &['e' as i32],
                ),
                menu_button("rem-blind", "Blind throw", &['t' as i32]),
                menu_button(
                    "rem-fast",
                    &format!("Fast scroll: {fs}"),
                    &['f' as i32],
                ),
                menu_button("rem-close", "Close", &[KEY_ESCAPE]),
            ]
        };
        let mut detail = MenuDetailT::default();
        detail.buttons = Some(buttons);
        // Direction pad: the vi keys, in pad order.
        let pad: Vec<MenuRowT> = [
            (-1, -1, 'y'),
            (0, -1, 'k'),
            (1, -1, 'u'),
            (-1, 0, 'h'),
            (1, 0, 'l'),
            (-1, 1, 'b'),
            (0, 1, 'j'),
            (1, 1, 'n'),
        ]
        .iter()
        .map(|(dx, dy, key)| {
            menu_button(
                &format!("rem-dir-{dx}-{dy}"),
                &format!("{dx},{dy}"),
                &[*key as i32],
            )
        })
        .collect();
        let mut out = self.menu_view_base(
            if targeting { "targeting" } else { "look" },
            title,
        );
        out.rows = Some(rows);
        out.footer = Some(format!(
            "Movement keys, click a direction or a tile to move the cursor. Esc: {}",
            if targeting { "cancel" } else { "close" }
        ));
        out.tabs = Some(pad);
        out.detail = Some(Box::new(detail));
        out.panels = Some(vec![menu_group("target", info)]);
        out
    }

    /// The extended description as a `MenuView` (slice
    /// 8b), mirroring `extended_desc_html`: clickable
    /// tabs carrying their CDDA keys, the active tab's
    /// lines as text rows, Back button.
    pub fn extended_desc_menu_view(&self, view: &UiView) -> MenuViewT {
        let active = self.desc_tab;
        let tabs: Vec<MenuRowT> = DescTab::ALL
            .iter()
            .enumerate()
            .map(|(i, tab)| {
                let mut r = menu_button(
                    &format!("rem-desc-{}", tab.key()),
                    tab.name(),
                    &[tab.key() as i32],
                );
                r.selected = *tab == active;
                r.ordinal = i as i32;
                r
            })
            .collect();
        let lines = active.lines(&view.look_desc);
        let rows: Vec<MenuRowT> = if lines.is_empty() {
            let mut r = MenuRowT::default();
            r.id = Some(String::new());
            r.label = Some(active.empty_text().to_string());
            r.detail = Some("rem-dim".to_string());
            r.kind = MenuRowKind::Text;
            vec![r]
        } else {
            lines
                .iter()
                .map(|l| {
                    let mut r = MenuRowT::default();
                    r.id = Some(String::new());
                    if l == "--" {
                        r.label = Some("———".to_string());
                        r.detail = Some("rem-dim".to_string());
                    } else {
                        r.label = Some(l.clone());
                        r.detail = Some("rem-body".to_string());
                    }
                    r.kind = MenuRowKind::Text;
                    r
                })
                .collect()
        };
        let mut detail = MenuDetailT::default();
        detail.buttons = Some(vec![menu_button(
            "rem-close",
            "Back to look",
            &[KEY_ESCAPE],
        )]);
        let mut out = self.menu_view_base("extended-desc", "Extended description");
        out.rows = Some(rows);
        out.cursor = DescTab::ALL.iter().position(|t| *t == active).unwrap_or(0) as i32;
        out.tabs = Some(tabs);
        out.detail = Some(Box::new(detail));
        out
    }

    /// The wait/sleep picker as a `MenuView` (slice 8b),
    /// mirroring `wait_html`: each duration row carries
    /// its entry hotkey.
    pub fn wait_menu_view(&self, view: &UiView) -> MenuViewT {
        let title = if self.wait_sleep {
            "Sleep for how long?"
        } else {
            "Wait for how long?"
        };
        let rows: Vec<MenuRowT> = view
            .wait_entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let mut r = menu_button(
                    &format!("rem-wait-{i}"),
                    &e.label,
                    &[e.key as i32],
                );
                r.kind = MenuRowKind::Row;
                r.selected = i == self.cursor;
                r.ordinal = i as i32;
                r
            })
            .collect();
        let mut out = self.menu_view_base("wait", title);
        out.rows = Some(rows);
        out.cursor = self.cursor as i32;
        out.footer = Some("Click a duration. Esc: cancel".to_string());
        out
    }

    /// The message log as a `MenuView` (slice 8b),
    /// mirroring `log_html`: search text (+ editing flag),
    /// match count, the page window of filtered messages
    /// (label = line with count, detail = timestamp), and
    /// the clear/scroll/close buttons with their keys.
    /// The search box itself is mouse-only
    /// (`menu-action:rem-log-search` sends `/`).
    pub fn log_menu_view(&self, view: &UiView) -> MenuViewT {
        let shown = self
            .log_filter_edit
            .as_deref()
            .unwrap_or(&self.log_filter)
            .to_string();
        let editing = self.log_filter_edit.is_some();
        let filtered = self.log_filtered_messages(view);
        let matches = filtered.len();
        let page = 26usize;
        let max_up = matches.saturating_sub(page);
        let up = self.scroll_up.min(max_up);
        let end = matches - up;
        let start = end.saturating_sub(page);
        let rows: Vec<MenuRowT> = filtered[start..end]
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let mut r = MenuRowT::default();
                r.id = Some(String::new());
                r.label = Some(m.with_count());
                r.detail = Some(m.time.clone());
                r.kind = MenuRowKind::Text;
                r.ordinal = (start + i) as i32;
                r
            })
            .collect();
        let mut detail = MenuDetailT::default();
        detail.buttons = Some(vec![
            menu_button("rem-log-clear", "Clear search", &['r' as i32]),
            menu_button("rem-log-up", "Scroll up", &[KEY_UP]),
            menu_button("rem-log-down", "Scroll down", &[KEY_DOWN]),
            menu_button("rem-close", "Close", &[KEY_ESCAPE]),
        ]);
        let mut out = self.menu_view_base("message-log", "Message log");
        out.rows = Some(rows);
        out.footer = Some(
            "Filter syntax matches Classic, including type: prefixes (e.g. good:). Esc: close"
                .to_string(),
        );
        out.search_text = Some(shown);
        out.match_count = matches as i32;
        out.detail = Some(Box::new(detail));
        out.flags = Some(if editing {
            vec!["editing".to_string()]
        } else {
            Vec::new()
        });
        out
    }

    /// The main menu as a `MenuView` (slice 8b),
    /// mirroring `main_menu_html`: tabs carrying their
    /// CDDA hotkeys, sub-items as rows (mouse-only:
    /// select, and Settings > Options opens), the MOTD /
    /// Credits text in `detail.description` (flag
    /// "text"), the empty/not-imported line in
    /// `list_note`, version in `header_line`, tip in
    /// `footer`.
    pub fn main_menu_menu_view(&self, view: &UiView) -> MenuViewT {
        let cursor = self.cursor;
        let tabs: Vec<MenuRowT> = MENU_TABS
            .iter()
            .enumerate()
            .map(|(i, (label, hot))| {
                let mut r = menu_button(
                    &format!("rem-menu-tab-{i}"),
                    label,
                    &[*hot as i32],
                );
                r.selected = i == cursor;
                r.ordinal = i as i32;
                r
            })
            .collect();
        let mut rows: Vec<MenuRowT> = Vec::new();
        let mut flags: Vec<String> = Vec::new();
        let mut list_note = String::new();
        let mut detail = MenuDetailT::default();
        match cursor {
            0 | 7 => {
                let text = if cursor == 0 {
                    view.motd.as_deref()
                } else {
                    view.credits.as_deref()
                };
                match text {
                    None => {
                        list_note =
                            "(not imported in this defs build)".to_string()
                    }
                    Some(text) => {
                        let plain = strip_markup_tags(text);
                        let shown: Vec<&str> =
                            plain.lines().skip(self.menu_scroll).take(24).collect();
                        detail.description = Some(shown.join("\n"));
                        flags.push("text".to_string());
                    }
                }
            }
            _ => {
                let items = self.menu_sub_items(view);
                if items.is_empty() {
                    list_note = "(nothing here yet)".to_string();
                }
                rows = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let mut r = MenuRowT::default();
                        r.id = Some(format!("rem-menu-item-{i}"));
                        r.label = Some(item.clone());
                        r.kind = MenuRowKind::Row;
                        r.selected = i == self.sub_cursor;
                        r.ordinal = i as i32;
                        r
                    })
                    .collect();
            }
        }
        let mut out =
            self.menu_view_base("main-menu", "Cataclysm: Dark Days Ahead");
        out.rows = Some(rows);
        out.cursor = cursor as i32;
        out.footer = Some(
            view.tip
                .as_ref()
                .map(|t| format!("Tip of the day: {t}"))
                .unwrap_or_default(),
        );
        out.tabs = Some(tabs);
        out.detail = Some(Box::new(detail));
        out.flags = Some(flags);
        out.header_line = Some(MENU_VERSION.to_string());
        out.list_note = Some(list_note);
        out
    }

    /// The contextual dropdown as a `MenuView` (slice
    /// 8b), mirroring `context_html`: tile-name title,
    /// one row per valid action (mouse-only dispatch
    /// executes), the clamped anchor in `header_line`
    /// as "{left},{top}".
    pub fn context_menu_view(&self) -> MenuViewT {
        let (ax, ay) = self.context_anchor;
        let left = ax.clamp(0, 980);
        let top = ay.clamp(0, 420);
        let rows: Vec<MenuRowT> = self
            .context_entries
            .iter()
            .enumerate()
            .map(|(i, action)| {
                let mut r = MenuRowT::default();
                r.id = Some(format!("ctx-{i}"));
                r.label = Some(action.label().to_string());
                r.kind = MenuRowKind::Row;
                r.selected = i == self.cursor;
                r.ordinal = i as i32;
                r
            })
            .collect();
        let mut out = self.menu_view_base("context", &self.context_title.clone());
        out.rows = Some(rows);
        out.cursor = self.cursor as i32;
        out.footer = Some("Click an action. Esc: close".to_string());
        out.header_line = Some(format!("{left},{top}"));
        out
    }

    /// The Modern HUD as a `HudView` (slice 8): every
    /// fact `render_gameplay`'s Classic sidebar shows,
    /// derived from the same `UiView` fields, as
    /// label/value lines — sidebar fields in sidebar
    /// order, minimap glyph rows as "minimap" lines,
    /// per-part HP, and the recent-message tail (last
    /// 20, with repeat counts).
    pub fn hud_view(&self, view: &UiView) -> HudViewT {
        let s = view.stats;
        let v = view.character.vitals;
        let mut sidebar: Vec<MenuLineT> = vec![
            menu_line("Stam", &format!("{}%", v.stamina_percent)),
            menu_line("Speed", &view.speed.to_string()),
            menu_line(
                "Move",
                &if view.in_vehicle {
                    format!("{}", view.move_balance)
                } else {
                    format!("{}(W)", view.move_balance)
                },
            ),
            menu_line("Str", &s.strength.to_string()),
            menu_line("Dex", &s.dexterity.to_string()),
            menu_line(
                "Power",
                &format!(
                    "{}/{}",
                    view.character.power.0, view.character.power.1
                ),
            ),
            menu_line("Int", &s.intelligence.to_string()),
            menu_line("Per", &s.perception.to_string()),
            menu_line("Safe", if v.safe_mode { "On" } else { "Off" }),
            menu_line("Focus", &v.focus.to_string()),
            menu_line("Mood", &v.mood.to_string()),
            menu_line("Weariness", &v.weariness.to_string()),
            // The sim has no activity system, so "None"
            // is true by construction (as in the sidebar).
            menu_line("Activity", "None"),
            menu_line("Pain", &v.pain.to_string()),
            menu_line("Thirst", &v.thirst.to_string()),
            menu_line("Rest", &v.rest.to_string()),
            menu_line("Hunger", &v.hunger.to_string()),
            menu_line("Weary Malus", &v.weariness.to_string()),
        ];
        if let Some(name) = &view.wielded_name {
            sidebar.push(menu_line("Wielding", name));
        }
        let weather = {
            let mut ch = view.weather.chars();
            match ch.next() {
                Some(f) => f.to_uppercase().collect::<String>() + ch.as_str(),
                None => String::new(),
            }
        };
        // view.clock is "Day {n}  {hh}:{mm}".
        let (day, tod) = view
            .clock
            .split_once("  ")
            .map_or((view.clock.as_str(), ""), |(d, t)| (d, t));
        // The sidebar's own lbs divisor (render_gameplay
        // divides by 453.592, not lbs()'s 453.59237) so
        // the HUD weight matches Classic exactly.
        let sidebar_lbs = |grams: u64| grams as f64 / 453.592;
        sidebar.push(menu_line("Place", &view.place_name));
        sidebar.push(menu_line("Lighting", view.lighting));
        sidebar.push(menu_line("Weather", &weather));
        sidebar.push(menu_line("Moon", &view.character.moon_phase));
        sidebar.push(menu_line("Date", day));
        sidebar.push(menu_line("Time", tod));
        sidebar.push(menu_line(
            "Weight",
            &format!(
                "{:.1}/{:.1} lbs",
                sidebar_lbs(view.carried_weight_g),
                sidebar_lbs(view.weight_capacity_g)
            ),
        ));
        for row in &view.minimap {
            let glyphs: String = row.iter().map(|&(ch, _)| ch).collect();
            sidebar.push(menu_line("minimap", &glyphs));
        }
        let body_parts: Vec<MenuLineT> = match view.body_parts {
            Some(parts) => (0..6)
                .map(|part| {
                    menu_line(
                        crate::world::BODY_PART_NAMES[part],
                        &parts[part].to_string(),
                    )
                })
                .collect(),
            None => Vec::new(),
        };
        let log_start = view.messages.len().saturating_sub(20);
        let log: Vec<String> = view.messages[log_start..]
            .iter()
            .map(|m| m.with_count())
            .collect();
        // Structured entries for the BG3 combat log
        // (mockup 03): a deeper tail than the plain
        // sidebar strings, so the expanded log window
        // has history to show.
        let entry_start = view.messages.len().saturating_sub(60);
        let log_entries: Vec<HudLogEntryT> = view.messages[entry_start..]
            .iter()
            .map(|m| {
                let mut entry = HudLogEntryT::default();
                entry.category = m.category;
                entry.combat = m.combat;
                entry.text = Some(m.text.clone());
                entry.count = m.count as i32;
                entry.segments = Some(
                    m.segments
                        .iter()
                        .map(|s| {
                            let mut seg = HudLogSegmentT::default();
                            seg.text = Some(s.text.clone());
                            seg.kind = s.kind;
                            seg
                        })
                        .collect(),
                );
                entry
            })
            .collect();
        let mut out = HudViewT::default();
        out.sidebar = Some(sidebar);
        out.body_parts = Some(body_parts);
        out.log = Some(log);
        out.log_entries = Some(log_entries);
        out.cell_w = self.font.cell_w;
        out.cell_h = self.font.cell_h;
        out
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
        self.blind_throw_target = None;
        self.state = state;
        self.cursor = 0;
        self.marked.clear();
        self.sel_qty.clear();
        self.sel_rows.clear();
        self.sel_cache_key = None;
        self.sel_filter.clear();
        self.sel_edit = None;
        self.inv_tab = 0;
        // Collapsed sections deliberately survive `open`
        // (session state); a pending cursor restore does
        // not — the cursor resets above.
        self.inv_cursor_restore = None;
        self.sel_top = 0;
        self.scroll_up = 0;
        // A half-typed crafting filter never survives a
        // screen change (the committed filter does — CDDA
        // keeps it for the session).
        self.craft_edit = None;
        self.craft_cursor_restore = None;
        self.craft_requirements_open = false;
        // Transfer screen resets per open; the focused
        // panel is the side the verb came from (Pickup
        // starts on the ground pile, Drop on your bag).
        self.transfer_focus = if state == UiState::Pickup {
            TransferSide::Ground
        } else {
            TransferSide::Inventory
        };
        self.transfer_cursor = [0, 0];
        self.transfer_cat = [0, 0];
        self.transfer_sort = TransferSort::Alpha;
        self.transfer_prompt = None;
        self.transfer_target = None;
        self.transfer_click = None;
        self.remaining_click = None;
        self.context_click = None;
        // Slice 1 states reset per open; Options opened
        // through the generic path is the MainMenu entry
        // (in-game entry uses `open_options`).
        self.help_filter = TextFilter::default();
        self.list_filter = TextFilter::default();
        // Slice 2 transient state never survives a screen
        // change (compare/related openers set state
        // directly, not through `open`, so their origin
        // cursor/batch survive the round trip).
        // item_favorites deliberately survive: session
        // state like craft_favorites.
        self.craft_batch_recipe = None;
        self.compare_first = None;
        if state != UiState::RepairSelect {
            self.repair_tool_id = None;
        }
        self.compare_second = None;
        self.related_rows.clear();
        self.list_detail = false;
        self.action_category = None;
        if state == UiState::Options {
            self.options_origin = OptionsOrigin::MainMenu;
        }
        if state == UiState::Character {
            self.char_tab = CharacterTab::Stats;
        }
        // Slice 3: advinv defaults (left Inventory, right
        // Directly below you — CDDA's saved-layout default
        // shape) and no contents overlay survive a screen
        // change.
        self.adv_sources = [AdvSource::Inventory, AdvSource::Tile(0, 0)];
        self.adv_parents = [Vec::new(), Vec::new()];
        self.adv_focus = 0;
        self.adv_cursors = [0, 0];
        self.adv_sort = AdvSort::None;
        self.adv_filter = TextFilter::default();
        self.adv_category_mode = false;
        self.adv_notice.clear();
        self.adv_qty = None;
        self.adv_detail = false;
        self.contents_for = None;
        self.contents_cursor = 0;
        // Slice 4: overmap opens centred on the player
        // (CDDA origin_pos); toggles/zoom are session
        // uistate and survive, the modal sub-mode does not.
        self.overmap_mode = OvermapMode::Map;
        self.overmap_notice.clear();
        if state == UiState::Overmap {
            self.overmap_cursor =
                crate::overmap::omt_of(player_pos.unwrap_or([0, 0, 0]));
        }
        if state == UiState::LookAround || state == UiState::Targeting {
            self.look_cursor = player_pos.unwrap_or([0, 0, 0]);
        }
        // Slice 5: missions/factions/diary/scores open on
        // their first tab/pane; modal diary state never
        // survives a screen change. Diary page cursor is
        // clamped at render/key time (the Ui does not own
        // the page count).
        if state == UiState::Missions {
            self.mission_tab = 0;
        }
        if state == UiState::Factions {
            self.faction_tab = 0;
        }
        if state == UiState::Diary {
            self.diary_pane = 0;
            self.diary_change = 0;
            self.diary_scroll = 0;
        }
        if state == UiState::Scores {
            self.scores_tab = 0;
        }
        self.diary_mode = DiaryMode::Normal;
        // Slice 6: modal sub-modes and notices never
        // survive a screen change; tabs reset on open
        // (bionics/mutations initial tab is refined by
        // the openers in rules.rs, which know the counts).
        self.bionic_mode = BionicMode::Normal;
        self.mutation_mode = MutationMode::Normal;
        self.sort_mode = SortMode::Normal;
        self.sort_selected = None;
        self.slice6_notice.clear();
        if state != UiState::VerbSelect {
            self.verb_return = None;
        }
        if state == UiState::Bionics {
            self.bionic_tab = 0;
            self.bionic_examine = false;
            self.bionic_scroll = 0;
        }
        if state == UiState::Mutations {
            self.mutation_tab = 0;
            self.mutation_examine = false;
            self.mutation_scroll = 0;
        }
        if state == UiState::Medical {
            self.medical_col = 0;
            self.medical_cursors = [0; 3];
            self.medical_scroll = 0;
        }
        if state == UiState::BodyStatus {
            self.body_scroll = 0;
            // Torso first (CDDA opens on the torso part).
            self.cursor = crate::world::BP_TORSO;
        }
        if state == UiState::SortArmor {
            self.sort_tab = 0;
            self.sort_scroll = 0;
        }
        // Slice 7: modal sub-modes and notices never
        // survive a screen change. Construction keeps its
        // tab + hide-unavailable toggle across opens
        // (CDDA uistate / function-static) but clears the
        // filter (construction_menu clears it on entry);
        // zones resets show-all + changed per open
        // (CDDA locals).
        self.con_mode = ConstructionMode::Normal;
        self.con_notice.clear();
        self.con_scroll = 0;
        if state == UiState::Construction {
            self.con_filter = TextFilter::default();
        }
        self.zone_mode = ZoneMode::Normal;
        self.zone_notice.clear();
        if state == UiState::Zones {
            self.zone_show_all = false;
            self.zone_changed = false;
        }
        if state != UiState::Overmap {
            self.overmap_zone_return = None;
        }
        // Slice 8: manager modal state never survives a
        // screen change (open_manager sets origin/tab
        // after this reset).
        self.mgr_mode = MgrMode::Normal;
        self.mgr_notice.clear();
        self.mgr_col = 0;
        self.mgr_click_confirm = false;
    }

    // ---- Slice 8 managers -----------------------------------
    //
    // Entry deviation (declared, slice-1 Options shape):
    // CDDA reaches the five managers from the Esc
    // main-menu popup (handle_main_menu, action.cpp) and
    // MainMenu Settings (main_menu.cpp: Autopickup /
    // Safemode / Colors). The sim's Esc on the map is
    // pinned to cancel/no-op, so in-game entry is the
    // action menu / command palette beside Options, and
    // Settings entries open with origin-tracked return.
    // Keyboard inside each manager is its CDDA context
    // exactly (keybindings.json); mouse row/tab clicks
    // are the only addition.

    /// First manager list row / page size (shared by the
    /// renderer and the click hit-test).
    const MGR_LIST_TOP: usize = 5;
    fn mgr_page_rows(&self) -> usize {
        self.layout().rows.saturating_sub(8).max(1)
    }

    /// Open a manager with a return origin. The world
    /// snapshots state for the save-changes revert
    /// (rules.rs `open_manager`); Settings entry through
    /// `apply_menu_key`/click parks `mgr_open_pending`
    /// for the same snapshot.
    pub fn open_manager(&mut self, kind: ManagerKind, origin: OptionsOrigin, settings_row: usize) {
        self.open(kind.state(), None);
        self.mgr_origin = origin;
        self.mgr_settings_row = settings_row;
        self.mgr_scope = match kind {
            // auto_note.cpp opens on the Character tab.
            ManagerKind::AutoNotes => crate::managers::RuleScope::Character,
            _ => crate::managers::RuleScope::Global,
        };
        self.mgr_col = 0;
        self.mgr_mode = MgrMode::Normal;
        self.mgr_notice.clear();
        if kind == ManagerKind::Colors {
            self.colors_snapshot = Some(self.colors.clone());
        }
    }

    pub fn mgr_open_pending(&mut self) -> Option<ManagerKind> {
        self.mgr_open_pending.take()
    }
    pub fn mgr_capturing(&self) -> bool {
        self.mgr_mode != MgrMode::Normal
    }
    pub fn take_mgr_click_confirm(&mut self) -> bool {
        std::mem::take(&mut self.mgr_click_confirm)
    }
    pub fn mgr_scope(&self) -> crate::managers::RuleScope {
        self.mgr_scope
    }
    pub fn set_mgr_mode(&mut self, mode: MgrMode) {
        self.mgr_mode = mode;
    }
    pub fn set_mgr_notice(&mut self, notice: String) {
        self.mgr_notice = notice;
    }
    pub fn colors_state(&self) -> &crate::managers::ColorState {
        &self.colors
    }
    pub fn colors_mut(&mut self) -> &mut crate::managers::ColorState {
        &mut self.colors
    }
    pub fn colors_changed(&self) -> bool {
        self.colors_snapshot.as_ref().is_some_and(|s| *s != self.colors)
    }
    pub fn colors_revert(&mut self) {
        if let Some(snap) = self.colors_snapshot.take() {
            self.colors = snap;
        }
    }

    /// Leave a manager for its origin (Gameplay, or the
    /// MainMenu Settings tab on the entry's row).
    pub fn manager_back(&mut self) {
        match self.mgr_origin {
            OptionsOrigin::Gameplay => {
                self.state = UiState::Gameplay;
            }
            OptionsOrigin::MainMenu => {
                self.state = UiState::MainMenu;
                self.cursor = TAB_SETTINGS;
                self.sub_cursor = self.mgr_settings_row;
            }
        }
        self.mgr_mode = MgrMode::Normal;
    }

    /// Discovered auto-note categories in category order
    /// (the manager lists only discovered extras,
    /// auto_note.cpp).
    fn autonote_rows(
        view: &UiView,
    ) -> Vec<&'static crate::managers::AutoNoteCategory> {
        crate::managers::AUTONOTE_CATEGORIES
            .iter()
            .filter(|c| view.managers.autonotes.discovered.contains(c.id))
            .collect()
    }

    fn mgr_len(&self, view: &UiView) -> usize {
        match self.state {
            UiState::AutoPickup => {
                view.managers.autopickup.rules(self.mgr_scope).len()
            }
            UiState::Safemode => {
                view.managers.safemode.rules(self.mgr_scope).len()
            }
            UiState::AutoNotes => Self::autonote_rows(view).len(),
            UiState::Distraction => crate::managers::DISTRACTIONS.len() + 1,
            UiState::Colors => crate::managers::color_row_names().len(),
            _ => 0,
        }
    }

    fn mgr_max_col(&self) -> usize {
        match self.state {
            UiState::AutoPickup => 1,
            UiState::Safemode => 5,
            UiState::Colors => 1,
            _ => 0,
        }
    }

    /// Manager keys: view keys are the Ui's, world
    /// mutations return a `ManagerAction` for the
    /// centralized dispatcher (the zones shape). Never a
    /// turn.
    pub fn apply_manager_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<ManagerAction>) {
        use crate::managers::RuleScope;
        let len = self.mgr_len(view);
        if len > 0 && self.cursor >= len {
            self.cursor = len - 1;
        }
        // Modal sub-modes capture keys first.
        match self.mgr_mode.clone() {
            MgrMode::Edit { title, mut buf, purpose } => {
                match key_code {
                    k if k == KEY_ESCAPE => {
                        self.mgr_mode = MgrMode::Normal;
                        return (true, None);
                    }
                    k if k == KEY_BACKSPACE => {
                        buf.pop();
                        self.mgr_mode = MgrMode::Edit { title, buf, purpose };
                        return (true, None);
                    }
                    k if k == KEY_ENTER => {
                        self.mgr_mode = MgrMode::Normal;
                        return (true, self.mgr_edit_submit(purpose, buf, view));
                    }
                    _ => {}
                }
                if let Some(ch) = char::from_u32(key_code as u32) {
                    if (32..127).contains(&key_code) {
                        match purpose {
                            MgrEditPurpose::AutoNoteSymbol { .. } => {
                                if buf.is_empty() {
                                    buf.push(ch);
                                }
                            }
                            MgrEditPurpose::SafemodeProximity { .. } => {
                                if ch.is_ascii_digit() || (ch == '-' && buf.is_empty()) {
                                    buf.push(ch);
                                }
                            }
                            _ => buf.push(ch),
                        }
                        self.mgr_mode = MgrMode::Edit { title, buf, purpose };
                        return (true, None);
                    }
                }
                return (false, None);
            }
            MgrMode::Test { title, lines, mut scroll } => {
                let page = self.mgr_page_rows();
                let max = lines.len().saturating_sub(page);
                match key_code {
                    k if k == KEY_ESCAPE || k == KEY_ENTER => {
                        self.mgr_mode = MgrMode::Normal;
                        return (true, None);
                    }
                    k if k == KEY_UP => scroll = scroll.saturating_sub(1),
                    k if k == KEY_DOWN => scroll = (scroll + 1).min(max),
                    k if k == KEY_PAGE_UP => scroll = scroll.saturating_sub(page),
                    k if k == KEY_PAGE_DOWN => scroll = (scroll + page).min(max),
                    _ => match char::from_u32(key_code as u32) {
                        Some('q' | 'Q' | ' ') => {
                            self.mgr_mode = MgrMode::Normal;
                            return (true, None);
                        }
                        Some('k') => scroll = scroll.saturating_sub(1),
                        Some('j') => scroll = (scroll + 1).min(max),
                        _ => return (false, None),
                    },
                }
                self.mgr_mode = MgrMode::Test { title, lines, scroll };
                return (true, None);
            }
            MgrMode::Pick { title, items, mut cursor, purpose } => {
                let n = items.len();
                match key_code {
                    k if k == KEY_ESCAPE => {
                        self.mgr_mode = MgrMode::Normal;
                        return (true, None);
                    }
                    k if k == KEY_ENTER => {
                        self.mgr_mode = MgrMode::Normal;
                        let picked = items.get(cursor).cloned().unwrap_or_default();
                        return (true, Some(self.mgr_pick_submit(purpose, picked)));
                    }
                    k if k == KEY_UP => {
                        cursor = cursor.checked_sub(1).unwrap_or(n.saturating_sub(1));
                    }
                    k if k == KEY_DOWN => {
                        cursor = if n == 0 { 0 } else { (cursor + 1) % n };
                    }
                    _ => match char::from_u32(key_code as u32) {
                        Some('q' | 'Q') => {
                            self.mgr_mode = MgrMode::Normal;
                            return (true, None);
                        }
                        Some('k') => {
                            cursor = cursor.checked_sub(1).unwrap_or(n.saturating_sub(1));
                        }
                        Some('j') => {
                            cursor = if n == 0 { 0 } else { (cursor + 1) % n };
                        }
                        _ => return (false, None),
                    },
                }
                self.mgr_mode = MgrMode::Pick { title, items, cursor, purpose };
                return (true, None);
            }
            MgrMode::SaveConfirm => {
                return match char::from_u32(key_code as u32) {
                    Some('y' | 'Y') => (true, Some(ManagerAction::QuitSave)),
                    Some('n' | 'N') => (true, Some(ManagerAction::QuitRevert)),
                    _ if key_code == KEY_ESCAPE => {
                        (true, Some(ManagerAction::QuitRevert))
                    }
                    _ => (false, None),
                };
            }
            MgrMode::MasterConfirm => {
                return match char::from_u32(key_code as u32) {
                    Some('y' | 'Y') => {
                        (true, Some(ManagerAction::MasterPrompt { enable: true }))
                    }
                    Some('n' | 'N') => {
                        (true, Some(ManagerAction::MasterPrompt { enable: false }))
                    }
                    _ if key_code == KEY_ESCAPE => {
                        (true, Some(ManagerAction::MasterPrompt { enable: false }))
                    }
                    _ => (false, None),
                };
            }
            MgrMode::Normal => {}
        }
        // QUIT (all five contexts): Esc / q / Q / Space.
        if key_code == KEY_ESCAPE
            || matches!(char::from_u32(key_code as u32), Some('q' | 'Q' | ' '))
        {
            return (true, Some(ManagerAction::QuitRequest));
        }
        // NEXT_TAB cycles global/character (auto-notes:
        // character/global) where the manager has tabs.
        if key_code == KEY_TAB
            && matches!(
                self.state,
                UiState::AutoPickup | UiState::Safemode | UiState::AutoNotes
            )
        {
            self.mgr_scope = match self.mgr_scope {
                RuleScope::Global => RuleScope::Character,
                RuleScope::Character => RuleScope::Global,
            };
            self.cursor = 0;
            self.mgr_col = 0;
            return (true, None);
        }
        // Column navigation (register_leftright: h/l +
        // arrows); distraction Left/Right toggles instead
        // (distraction_manager.cpp CONFIRM/LEFT/RIGHT).
        let left = key_code == KEY_LEFT
            || char::from_u32(key_code as u32) == Some('h');
        let right = key_code == KEY_RIGHT
            || char::from_u32(key_code as u32) == Some('l');
        if left || right {
            if self.state == UiState::Distraction {
                return (true, Some(ManagerAction::DistractionToggle { idx: self.cursor }));
            }
            let max = self.mgr_max_col();
            let next = if left {
                self.mgr_col.saturating_sub(1)
            } else {
                (self.mgr_col + 1).min(max)
            };
            if next != self.mgr_col {
                self.mgr_col = next;
                return (true, None);
            }
            return (false, None);
        }
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return (changed, None);
        }
        let scope = self.mgr_scope;
        let idx = self.cursor;
        let has_row = len > 0;
        if key_code == KEY_ENTER {
            return (true, self.mgr_confirm(view));
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return (false, None);
        };
        match self.state {
            UiState::AutoPickup => match ch {
                'a' | 'A' => {
                    self.mgr_mode = MgrMode::Edit {
                        title: "Pickup Rule:".to_string(),
                        buf: String::new(),
                        purpose: MgrEditPurpose::AutoPickupAdd,
                    };
                    (true, None)
                }
                'r' | 'R' if has_row => {
                    (true, Some(ManagerAction::RemoveRule { scope, idx }))
                }
                'c' | 'C' if has_row => {
                    self.cursor = len;
                    (true, Some(ManagerAction::CopyRule { scope, idx }))
                }
                'm' | 'M' if has_row => {
                    let other = match scope {
                        RuleScope::Global => {
                            view.managers.autopickup.character.len()
                        }
                        RuleScope::Character => {
                            view.managers.autopickup.global.len()
                        }
                    };
                    self.mgr_scope = match scope {
                        RuleScope::Global => RuleScope::Character,
                        RuleScope::Character => RuleScope::Global,
                    };
                    self.cursor = other;
                    (true, Some(ManagerAction::SwapRule { scope, idx }))
                }
                'e' | 'E' if has_row => (
                    true,
                    Some(ManagerAction::SetRuleActive { scope, idx, active: true }),
                ),
                'd' | 'D' if has_row => (
                    true,
                    Some(ManagerAction::SetRuleActive { scope, idx, active: false }),
                ),
                // MOVE_RULE_UP swaps with the NEXT row and
                // MOVE_RULE_DOWN with the PREVIOUS in CDDA's
                // code (auto_pickup.cpp) — upstream naming
                // kept verbatim, cursor follows the rule.
                '=' | '+' if has_row && idx + 1 < len => {
                    self.cursor = idx + 1;
                    (true, Some(ManagerAction::MoveRule { scope, idx, delta: 1 }))
                }
                '-' if has_row && idx > 0 => {
                    self.cursor = idx - 1;
                    (true, Some(ManagerAction::MoveRule { scope, idx, delta: -1 }))
                }
                't' | 'T' if has_row => {
                    (true, Some(ManagerAction::TestRule { scope, idx }))
                }
                's' | 'S' => (true, Some(ManagerAction::ToggleOption)),
                _ => (false, None),
            },
            UiState::Safemode => match ch {
                '~' | '`' => {
                    self.cursor = len + 1;
                    (true, Some(ManagerAction::AddDefaultRuleset { scope }))
                }
                'a' | 'A' => {
                    // CDDA appends an empty rule; Enter on
                    // the rule column edits it.
                    self.cursor = len;
                    (true, Some(ManagerAction::AddRule { pattern: String::new() }))
                }
                'r' | 'R' if has_row => {
                    (true, Some(ManagerAction::RemoveRule { scope, idx }))
                }
                'c' | 'C' if has_row => {
                    self.cursor = len;
                    (true, Some(ManagerAction::CopyRule { scope, idx }))
                }
                'm' | 'M' if has_row => {
                    let other = match scope {
                        RuleScope::Global => view.managers.safemode.character.len(),
                        RuleScope::Character => view.managers.safemode.global.len(),
                    };
                    self.mgr_scope = match scope {
                        RuleScope::Global => RuleScope::Character,
                        RuleScope::Character => RuleScope::Global,
                    };
                    self.cursor = other;
                    (true, Some(ManagerAction::SwapRule { scope, idx }))
                }
                'e' | 'E' if has_row => (
                    true,
                    Some(ManagerAction::SetRuleActive { scope, idx, active: true }),
                ),
                'd' | 'D' if has_row => (
                    true,
                    Some(ManagerAction::SetRuleActive { scope, idx, active: false }),
                ),
                '=' | '+' if has_row && idx + 1 < len => {
                    self.cursor = idx + 1;
                    (true, Some(ManagerAction::MoveRule { scope, idx, delta: 1 }))
                }
                '-' if has_row && idx > 0 => {
                    self.cursor = idx - 1;
                    (true, Some(ManagerAction::MoveRule { scope, idx, delta: -1 }))
                }
                't' | 'T' if has_row => {
                    (true, Some(ManagerAction::TestRule { scope, idx }))
                }
                's' | 'S' => (true, Some(ManagerAction::ToggleOption)),
                _ => (false, None),
            },
            UiState::AutoNotes => match ch {
                'e' | 'E' if has_row => {
                    let cat = Self::autonote_rows(view)[idx].id;
                    (
                        true,
                        Some(ManagerAction::AutoNoteSetEnabled { scope, cat, on: true }),
                    )
                }
                'd' | 'D' if has_row => {
                    let cat = Self::autonote_rows(view)[idx].id;
                    (
                        true,
                        Some(ManagerAction::AutoNoteSetEnabled { scope, cat, on: false }),
                    )
                }
                's' | 'S' => (true, Some(ManagerAction::ToggleOption)),
                '=' if has_row => {
                    let cat = Self::autonote_rows(view)[idx].id;
                    let buf = view
                        .managers
                        .autonotes
                        .custom(scope, cat)
                        .map(|(s, _)| s.clone())
                        .unwrap_or_default();
                    self.mgr_mode = MgrMode::Edit {
                        title: "Custom symbol:".to_string(),
                        buf,
                        purpose: MgrEditPurpose::AutoNoteSymbol { cat },
                    };
                    (true, None)
                }
                _ => (false, None),
            },
            UiState::Distraction => (false, None),
            UiState::Colors => match ch {
                'r' | 'R' => {
                    let row = crate::managers::color_row_names()[idx].clone();
                    (
                        true,
                        Some(ManagerAction::ColorRemoveCustom {
                            row,
                            invert: self.mgr_col == 1,
                        }),
                    )
                }
                't' | 'T' => {
                    self.mgr_mode = MgrMode::Pick {
                        title: "Load template:".to_string(),
                        items: crate::managers::COLOR_TEMPLATES
                            .iter()
                            .map(|t| t.file.to_string())
                            .collect(),
                        cursor: 0,
                        purpose: MgrPickPurpose::Template,
                    };
                    (true, None)
                }
                'c' | 'C' => {
                    let items: Vec<String> = crate::managers::BASE_THEMES
                        .iter()
                        .map(|t| t.file.to_string())
                        .collect();
                    let cursor = items
                        .iter()
                        .position(|f| f == self.colors.base_theme)
                        .unwrap_or(0);
                    self.mgr_mode = MgrMode::Pick {
                        title: "Load a color theme:".to_string(),
                        items,
                        cursor,
                        purpose: MgrPickPurpose::BaseTheme,
                    };
                    (true, None)
                }
                _ => (false, None),
            },
            _ => (false, None),
        }
    }

    /// CONFIRM (Enter) per manager/column.
    fn mgr_confirm(&mut self, view: &UiView) -> Option<ManagerAction> {
        let scope = self.mgr_scope;
        let idx = self.cursor;
        match self.state {
            UiState::AutoPickup => {
                let rule = view.managers.autopickup.rules(scope).get(idx)?;
                if self.mgr_col == 0 {
                    self.mgr_mode = MgrMode::Edit {
                        title: "Pickup Rule:".to_string(),
                        buf: rule.pattern.clone(),
                        purpose: MgrEditPurpose::AutoPickupEdit { idx },
                    };
                    None
                } else {
                    Some(ManagerAction::ToggleExclude { scope, idx })
                }
            }
            UiState::Safemode => {
                let rule = view.managers.safemode.rules(scope).get(idx)?.clone();
                match self.mgr_col {
                    0 => {
                        self.mgr_mode = MgrMode::Edit {
                            title: "Safe Mode Rule:".to_string(),
                            buf: rule.pattern.clone(),
                            purpose: MgrEditPurpose::SafemodeEdit { idx },
                        };
                        None
                    }
                    1 => Some(ManagerAction::CycleAttitude { scope, idx }),
                    2 => {
                        self.mgr_mode = MgrMode::Edit {
                            title: "Proximity:".to_string(),
                            buf: rule.proximity.to_string(),
                            purpose: MgrEditPurpose::SafemodeProximity { idx },
                        };
                        None
                    }
                    3 => Some(ManagerAction::ToggleWhitelist { scope, idx }),
                    4 => Some(ManagerAction::ToggleCategory { scope, idx }),
                    _ => Some(ManagerAction::CycleMovement { scope, idx }),
                }
            }
            UiState::AutoNotes => {
                let cat = Self::autonote_rows(view).get(idx)?.id;
                let on = !view.managers.autonotes.enabled(scope, cat);
                Some(ManagerAction::AutoNoteSetEnabled { scope, cat, on })
            }
            UiState::Distraction => {
                Some(ManagerAction::DistractionToggle { idx })
            }
            UiState::Colors => {
                let names = crate::managers::color_row_names();
                let row = names.get(idx)?.clone();
                let invert = self.mgr_col == 1;
                let current = if invert {
                    self.colors.invert_custom.get(&row)
                } else {
                    self.colors.custom.get(&row)
                };
                let cursor = current
                    .and_then(|c| names.iter().position(|n| n == c))
                    .unwrap_or(idx);
                self.mgr_mode = MgrMode::Pick {
                    title: if invert {
                        "Custom Invert color:".to_string()
                    } else {
                        "Custom Normal color:".to_string()
                    },
                    items: names,
                    cursor,
                    purpose: MgrPickPurpose::ColorCustom { row, invert },
                };
                None
            }
            _ => None,
        }
    }

    fn mgr_edit_submit(
        &mut self,
        purpose: MgrEditPurpose,
        buf: String,
        view: &UiView,
    ) -> Option<ManagerAction> {
        let scope = self.mgr_scope;
        match purpose {
            MgrEditPurpose::AutoPickupAdd => {
                // CDDA: empty pattern cancels the add.
                if buf.trim().is_empty() {
                    None
                } else {
                    self.cursor =
                        view.managers.autopickup.rules(scope).len();
                    Some(ManagerAction::AddRule { pattern: buf })
                }
            }
            MgrEditPurpose::AutoPickupEdit { idx } => {
                // CDDA: empty edit leaves the pattern.
                if buf.trim().is_empty() {
                    None
                } else {
                    Some(ManagerAction::EditRule { scope, idx, pattern: buf })
                }
            }
            MgrEditPurpose::SafemodeAdd => {
                Some(ManagerAction::AddRule { pattern: buf })
            }
            MgrEditPurpose::SafemodeEdit { idx } => {
                Some(ManagerAction::EditRule { scope, idx, pattern: buf })
            }
            MgrEditPurpose::SafemodeProximity { idx } => {
                // CDDA: empty resets to the option value.
                let value = buf
                    .trim()
                    .parse::<i32>()
                    .unwrap_or(crate::managers::SAFEMODE_PROXIMITY_DEFAULT);
                Some(ManagerAction::SetProximity { scope, idx, value })
            }
            MgrEditPurpose::AutoNoteSymbol { cat } => {
                if buf.is_empty() {
                    // Empty unsets the custom symbol.
                    Some(ManagerAction::AutoNoteSetCustom {
                        scope,
                        cat,
                        custom: None,
                    })
                } else {
                    // Then the color picker (auto_note.cpp).
                    let items = Self::autonote_color_names();
                    let current = view
                        .managers
                        .autonotes
                        .custom(scope, cat)
                        .map(|(_, c)| c.clone())
                        .unwrap_or_else(|| {
                            crate::managers::AUTONOTE_CATEGORIES
                                .iter()
                                .find(|c| c.id == cat)
                                .map(|c| c.color.to_string())
                                .unwrap_or_default()
                        });
                    let cursor =
                        items.iter().position(|n| *n == current).unwrap_or(0);
                    self.mgr_mode = MgrMode::Pick {
                        title: "Custom symbol color:".to_string(),
                        items,
                        cursor,
                        purpose: MgrPickPurpose::AutoNoteColor {
                            cat,
                            symbol: buf,
                        },
                    };
                    None
                }
            }
        }
    }

    fn autonote_color_names() -> Vec<String> {
        [
            "black", "white", "light_gray", "dark_gray", "red", "light_red",
            "green", "light_green", "blue", "light_blue", "cyan",
            "light_cyan", "magenta", "pink", "yellow", "brown",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn mgr_pick_submit(
        &mut self,
        purpose: MgrPickPurpose,
        picked: String,
    ) -> ManagerAction {
        match purpose {
            MgrPickPurpose::ColorCustom { row, invert } => {
                ManagerAction::ColorSetCustom { row, invert, target: picked }
            }
            MgrPickPurpose::Template => {
                let file = crate::managers::COLOR_TEMPLATES
                    .iter()
                    .find(|t| t.file == picked)
                    .map(|t| t.file)
                    .unwrap_or("default.json");
                ManagerAction::ColorLoadTemplate { file }
            }
            MgrPickPurpose::BaseTheme => {
                let file = crate::managers::BASE_THEMES
                    .iter()
                    .find(|t| t.file == picked)
                    .map(|t| t.file)
                    .unwrap_or("base_colors-default.json");
                ManagerAction::ColorLoadBase { file }
            }
            MgrPickPurpose::AutoNoteColor { cat, symbol } => {
                ManagerAction::AutoNoteSetCustom {
                    scope: self.mgr_scope,
                    cat,
                    custom: Some((symbol, picked)),
                }
            }
        }
    }

    /// Manager click (mouse only): tab click switches
    /// scope; row click selects; clicking the selected
    /// row confirms (Enter shape, world executes); picker
    /// row click selects + confirms.
    fn apply_manager_click(&mut self, col: usize, row: usize, view: &UiView) -> bool {
        let layout = self.layout();
        // Picker overlay geometry (shared with render).
        let page_rows = self.mgr_page_rows();
        if let MgrMode::Pick { items, cursor, .. } = &mut self.mgr_mode {
            let visible = items.len().min(page_rows);
            let (x0, y0, w, h) = Self::mgr_overlay_rect(&layout, visible);
            if col < x0 || col >= x0 + w || row < y0 + 1 || row >= y0 + h - 1 {
                return false;
            }
            let page = h.saturating_sub(2).max(1);
            let top = if *cursor >= page { *cursor + 1 - page } else { 0 };
            let idx = top + (row - (y0 + 1));
            if idx >= items.len() {
                return false;
            }
            *cursor = idx;
            self.mgr_click_confirm = true;
            return true;
        }
        if self.mgr_mode != MgrMode::Normal {
            return false;
        }
        // Tab row.
        if row == 2
            && matches!(
                self.state,
                UiState::AutoPickup | UiState::Safemode | UiState::AutoNotes
            )
        {
            let labels = self.mgr_tab_labels();
            let mut x = 2usize;
            for (scope, label) in labels {
                let w = label.chars().count();
                if col >= x && col < x + w {
                    if scope != self.mgr_scope {
                        self.mgr_scope = scope;
                        self.cursor = 0;
                        self.mgr_col = 0;
                        return true;
                    }
                    return false;
                }
                x += w + 1;
            }
            return false;
        }
        if row < Self::MGR_LIST_TOP {
            return false;
        }
        let len = self.mgr_len(view);
        let page = self.mgr_page_rows();
        let cursor = self.cursor.min(len.saturating_sub(1));
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        let idx = top + (row - Self::MGR_LIST_TOP);
        if idx >= len {
            return false;
        }
        if idx == self.cursor {
            self.mgr_click_confirm = true;
            return true;
        }
        self.cursor = idx;
        true
    }

    fn mgr_tab_labels(&self) -> Vec<(crate::managers::RuleScope, String)> {
        use crate::managers::RuleScope;
        let order = if self.state == UiState::AutoNotes {
            [RuleScope::Character, RuleScope::Global]
        } else {
            [RuleScope::Global, RuleScope::Character]
        };
        order
            .iter()
            .map(|&scope| {
                let name = match scope {
                    RuleScope::Global => "Global",
                    RuleScope::Character => "Character",
                };
                let label = if scope == self.mgr_scope {
                    format!("[<{name}>]")
                } else {
                    format!("[{name}]")
                };
                (scope, label)
            })
            .collect()
    }

    /// Centered overlay rect for manager popups (shared
    /// by renderer and click hit-test).
    fn mgr_overlay_rect(layout: &Layout, content: usize) -> (usize, usize, usize, usize) {
        let w = (layout.cols.saturating_sub(8)).clamp(30, 64);
        let h = (content + 2).clamp(5, layout.rows.saturating_sub(4).max(5));
        let x = layout.cols.saturating_sub(w) / 2;
        let y = layout.rows.saturating_sub(h) / 2;
        (x, y, w, h)
    }

    fn render_manager(&mut self, view: &UiView, layout: &Layout) {
        let tab_labels = self.mgr_tab_labels();
        let mgr_len = self.mgr_len(view);
        let mgr_page = self.mgr_page_rows();
        let mgr_notice = self.mgr_notice.clone();
        let color_names = crate::managers::color_row_names();
        let g = &mut self.grid;
        g.clear(COL_BG);
        let (title, header, colhead, footer): (String, String, String, String) =
            match self.state {
                UiState::AutoPickup => (
                    "Auto pickup manager".to_string(),
                    format!(
                        "Auto pickup enabled: {}  (s: switch option)",
                        if view.managers.autopickup.enabled { "True" } else { "False" }
                    ),
                    format!("{:<38} Inc/Exc", "Rule"),
                    "a add  r remove  c copy  m swap tab  e/d enable/disable  =/- move  t test  Enter edit  Tab tab  Esc quit"
                        .to_string(),
                ),
                UiState::Safemode => (
                    "Safe mode manager".to_string(),
                    format!(
                        "Safe mode enabled: {}  (s: switch option)",
                        if view.managers.safemode.enabled { "True" } else { "False" }
                    ),
                    format!(
                        "{:<28} {:<9} {:<6} {:<10} {:<8} Mode",
                        "Rule", "Attitude", "Dist", "B/W", "Category"
                    ),
                    "~ default ruleset  a add  r remove  c copy  m swap  e/d enable/disable  =/- move  t test  Enter edit column  Esc quit"
                        .to_string(),
                ),
                UiState::AutoNotes => (
                    "Auto notes manager".to_string(),
                    format!(
                        "Auto notes enabled: {}  (s: switch option)",
                        if view.managers.autonotes.map_extras_enabled {
                            "True"
                        } else {
                            "False"
                        }
                    ),
                    format!("{:<28} {:<8} Enabled", "Map Extra", "Symbol"),
                    "e enable  d disable  Enter toggle  = custom symbol  s switch option  Tab tab  Esc quit"
                        .to_string(),
                ),
                UiState::Distraction => {
                    let desc = if self.cursor < crate::managers::DISTRACTIONS.len() {
                        crate::managers::DISTRACTIONS[self.cursor].1
                    } else {
                        "Toggle all distractions."
                    };
                    (
                        "Distraction manager".to_string(),
                        desc.to_string(),
                        format!("{:<34} State", "Distraction"),
                        "Enter/Left/Right toggle  Esc quit".to_string(),
                    )
                }
                UiState::Colors => (
                    "Color manager".to_string(),
                    "r remove custom  t load template  c load a color theme  Enter edit  Some color changes may require a restart."
                        .to_string(),
                    format!("{:<20} {:<22} Invert", "Colorname", "Normal"),
                    "Left/Right column  Enter edit  r remove custom  t template  c base colors  Esc quit"
                        .to_string(),
                ),
                _ => return,
            };
        g.text_bold(2, 0, &title, COL_WHITE, COL_BG);
        g.text(2, 1, &header, COL_LIGHT_GRAY, COL_BG);
        if matches!(
            self.state,
            UiState::AutoPickup | UiState::Safemode | UiState::AutoNotes
        ) {
            let mut x = 2usize;
            for (scope, label) in &tab_labels {
                let scope = *scope;
                let (fg, bg) = if scope == self.mgr_scope {
                    (COL_BG, COL_ACCENT)
                } else {
                    (COL_FG, COL_BG)
                };
                x = g.text(x, 2, &label, fg, bg) + 1;
            }
        }
        g.text(2, 3, &colhead, COL_DIM, COL_BG);
        // Row lines.
        let mut lines: Vec<(String, bool)> = Vec::new(); // (text, dim)
        match self.state {
            UiState::AutoPickup => {
                for rule in view.managers.autopickup.rules(self.mgr_scope) {
                    let inactive = if rule.active { "" } else { " (inactive)" };
                    lines.push((
                        format!(
                            "{:<38} {}{}",
                            rule.pattern,
                            if rule.exclude { "Exclude" } else { "Include" },
                            inactive
                        ),
                        !rule.active,
                    ));
                }
                if lines.is_empty() {
                    lines.push(("(no rules — a adds one)".to_string(), true));
                }
            }
            UiState::Safemode => {
                if view.managers.safemode.empty() {
                    lines.push((
                        "Safe mode manager is currently inactive.".to_string(),
                        true,
                    ));
                    lines.push((
                        "Default rules are used. Add a rule to activate.".to_string(),
                        true,
                    ));
                    lines.push((
                        "Press ~ to add a default ruleset to get started.".to_string(),
                        true,
                    ));
                } else {
                    for rule in view.managers.safemode.rules(self.mgr_scope) {
                        let inactive = if rule.active { "" } else { " (inactive)" };
                        lines.push((
                            format!(
                                "{:<28} {:<9} {:<6} {:<10} {:<8} {}{}",
                                rule.pattern,
                                rule.attitude.label(),
                                rule.proximity,
                                if rule.whitelist { "Whitelist" } else { "Blacklist" },
                                rule.category.label(),
                                rule.movement.label(),
                                inactive
                            ),
                            !rule.active,
                        ));
                    }
                    if lines.is_empty() {
                        lines.push(("(no rules in this tab)".to_string(), true));
                    }
                }
            }
            UiState::AutoNotes => {
                let rows = Self::autonote_rows(view);
                if rows.is_empty() {
                    lines.push((
                        "Discover more special encounters to populate this list"
                            .to_string(),
                        true,
                    ));
                } else {
                    for cat in rows {
                        let (symbol, _color) = view
                            .managers
                            .autonotes
                            .custom(self.mgr_scope, cat.id)
                            .map(|(s, c)| (s.clone(), c.clone()))
                            .unwrap_or_else(|| {
                                (cat.symbol.to_string(), cat.color.to_string())
                            });
                        let on = view.managers.autonotes.enabled(self.mgr_scope, cat.id);
                        lines.push((
                            format!(
                                "{:<28} {:<8} {}",
                                cat.name,
                                symbol,
                                if on { "yes" } else { "no" }
                            ),
                            !on,
                        ));
                    }
                }
            }
            UiState::Distraction => {
                for (i, (name, _)) in crate::managers::DISTRACTIONS.iter().enumerate() {
                    let on = view.managers.distractions.enabled[i];
                    lines.push((
                        format!(
                            "{:<34} {}",
                            name,
                            if on { "Enabled" } else { "Disabled" }
                        ),
                        !on,
                    ));
                }
                let all_on = view.managers.distractions.toggle_all;
                lines.push((
                    format!(
                        "{:<34} {}",
                        "Toggle all",
                        if all_on { "Enabled" } else { "Disabled" }
                    ),
                    !all_on,
                ));
            }
            UiState::Colors => {
                for name in crate::managers::color_row_names() {
                    let (fg, bg) = self
                        .colors
                        .resolved_pair(&name, false)
                        .unwrap_or((COL_FG, COL_BG));
                    let normal = match self.colors.custom.get(&name) {
                        Some(c) => format!("{name} -> {c}"),
                        None => name.clone(),
                    };
                    let invert = match self.colors.invert_custom.get(&name) {
                        Some(c) => format!("invert -> {c}"),
                        None => "invert".to_string(),
                    };
                    lines.push((
                        format!("{:<20} {:<22} {}", name, normal, invert),
                        false,
                    ));
                    // Sample swatch in the row's own colors
                    // at the right edge (drawn after text).
                    let _ = (fg, bg);
                }
            }
            _ => {}
        }
        let len = mgr_len;
        let cursor = if len == 0 { 0 } else { self.cursor.min(len - 1) };
        let page = mgr_page;
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        for (i, (text, dim)) in lines.iter().skip(top).take(page).enumerate() {
            let idx = top + i;
            let y = Self::MGR_LIST_TOP + i;
            if y >= layout.rows.saturating_sub(2) {
                break;
            }
            let selected = idx == cursor && len > 0;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(0, y, layout.cols, 1, bg);
                g.text(0, y, ">", COL_WHITE, bg);
            }
            let fg = if *dim { COL_DIM } else { COL_FG };
            g.text(2, y, text, fg, bg);
            if self.state == UiState::Colors {
                if let Some(name) = color_names.get(idx) {
                    if let Some((fg, bg2)) = self.colors.resolved_pair(name, false) {
                        let x = layout.cols.saturating_sub(6);
                        g.text(x, y, "Text", fg, bg2);
                    }
                }
            }
        }
        if !mgr_notice.is_empty() && layout.rows >= 2 {
            g.text(2, layout.rows - 2, &mgr_notice, COL_YELLOW, COL_BG);
        }
        if layout.rows >= 1 {
            g.text(2, layout.rows - 1, &footer, COL_DIM, COL_BG);
        }
        self.render_mgr_overlay(layout);
    }

    fn render_mgr_overlay(&mut self, layout: &Layout) {
        let (title, body): (String, Vec<String>) = match &self.mgr_mode {
            MgrMode::Normal => return,
            MgrMode::Edit { title, buf, purpose } => {
                let mut body = vec![format!("{buf}_")];
                match purpose {
                    MgrEditPurpose::AutoPickupAdd
                    | MgrEditPurpose::AutoPickupEdit { .. } => {
                        body.push(String::new());
                        body.push("Wildcard * matches any text.".to_string());
                        body.push("m:material = any material matches;".to_string());
                        body.push("M:material = all materials match.".to_string());
                    }
                    MgrEditPurpose::SafemodeProximity { .. } => {
                        body.push("0 = any distance. Empty resets.".to_string());
                    }
                    MgrEditPurpose::AutoNoteSymbol { .. } => {
                        body.push("One character; empty unsets.".to_string());
                    }
                    _ => {}
                }
                (title.clone(), body)
            }
            MgrMode::Test { title, lines, scroll } => {
                let page = self.mgr_page_rows();
                let mut body: Vec<String> =
                    lines.iter().skip(*scroll).take(page).cloned().collect();
                body.push(String::new());
                body.push(
                    "Content/suffix matches are not displayed. Esc closes."
                        .to_string(),
                );
                (title.clone(), body)
            }
            MgrMode::Pick { title, items, cursor, .. } => {
                let page = self.mgr_page_rows();
                let top = if *cursor >= page { cursor + 1 - page } else { 0 };
                let body = items
                    .iter()
                    .enumerate()
                    .skip(top)
                    .take(page)
                    .map(|(i, item)| {
                        if i == *cursor {
                            format!("> {item}")
                        } else {
                            format!("  {item}")
                        }
                    })
                    .collect();
                (title.clone(), body)
            }
            MgrMode::SaveConfirm => (
                "Save changes?".to_string(),
                vec!["y: save    n/Esc: revert".to_string()],
            ),
            MgrMode::MasterConfirm => (
                "Enable auto notes?".to_string(),
                vec![
                    "Auto notes (master option) is off.".to_string(),
                    "y: enable    n/Esc: leave off".to_string(),
                ],
            ),
        };
        let content = match &self.mgr_mode {
            MgrMode::Pick { items, .. } => items.len().min(self.mgr_page_rows()),
            _ => body.len(),
        };
        let (x0, y0, w, h) = Self::mgr_overlay_rect(layout, content);
        let g = &mut self.grid;
        g.fill_bg(x0, y0, w, h, COL_BG);
        g.border(x0, y0, w, h, COL_ACCENT, COL_BG);
        g.text_bold(x0 + 2, y0, &format!(" {title} "), COL_WHITE, COL_BG);
        for (i, line) in body.iter().enumerate() {
            if y0 + 1 + i >= y0 + h - 1 {
                break;
            }
            let selected = line.starts_with("> ");
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(x0 + 1, y0 + 1 + i, w - 2, 1, bg);
            }
            g.text(x0 + 2, y0 + 1 + i, line, COL_FG, bg);
        }
    }

    /// Colors application (slice 8): remap the Classic
    /// grid's mapped UI colors through the custom/theme
    /// state. Declared mapping (sim palette constant ->
    /// CDDA color name): WHITE->c_white,
    /// LIGHT_GRAY/FG->c_light_gray, DIM->c_dark_gray,
    /// RED->c_light_red, LIGHT_RED->c_light_red,
    /// GREEN/LIGHT_GREEN->c_light_green, BLUE->c_blue,
    /// LIGHT_BLUE/ACCENT->c_light_blue, CYAN->c_cyan,
    /// LIGHT_CYAN->c_light_cyan, YELLOW->c_yellow,
    /// BROWN->c_brown, PINK->c_pink, BG->c_black, and
    /// the selection hilite bg -> c_light_gray's invert.
    /// An entry remaps only when it has a custom override
    /// or a non-default base theme is loaded, so the
    /// default state renders byte-identical to before.
    /// Unmapped CDDA colors (h_*, fg/bg combos) are the
    /// named remainder.
    fn apply_color_remap(&mut self) {
        if self.colors.is_default() {
            return;
        }
        let theme_default = self.colors.base_theme == "base_colors-default.json";
        let mut map: Vec<([u8; 4], [u8; 4])> = Vec::new();
        let entries: [([u8; 4], &str); 15] = [
            (COL_WHITE, "c_white"),
            (COL_LIGHT_GRAY, "c_light_gray"),
            (COL_FG, "c_light_gray"),
            (COL_DIM, "c_dark_gray"),
            (COL_RED, "c_light_red"),
            (COL_LIGHT_RED, "c_light_red"),
            (COL_GREEN, "c_light_green"),
            (COL_LIGHT_GREEN, "c_light_green"),
            (COL_BLUE, "c_blue"),
            (COL_LIGHT_BLUE, "c_light_blue"),
            (COL_ACCENT, "c_light_blue"),
            (COL_CYAN, "c_cyan"),
            (COL_LIGHT_CYAN, "c_light_cyan"),
            (COL_YELLOW, "c_yellow"),
            (COL_BROWN, "c_brown"),
        ];
        for (from, name) in entries {
            if theme_default && !self.colors.custom.contains_key(name) {
                continue;
            }
            if let Some((fg, _)) = self.colors.resolved_pair(name, false) {
                if fg != from {
                    map.push((from, fg));
                }
            }
        }
        // Pink + background + hilite invert.
        if !theme_default || self.colors.custom.contains_key("c_pink") {
            if let Some((fg, _)) = self.colors.resolved_pair("c_pink", false) {
                map.push((COL_PINK, fg));
            }
        }
        if !theme_default || self.colors.custom.contains_key("c_black") {
            if let Some((fg, _)) = self.colors.resolved_pair("c_black", false) {
                map.push((COL_BG, fg));
            }
        }
        if !theme_default || self.colors.invert_custom.contains_key("c_light_gray") {
            if let Some((_, bg)) = self.colors.resolved_pair("c_light_gray", true) {
                map.push((COL_HILITE_BG, bg));
            }
        }
        if map.is_empty() {
            return;
        }
        for cell in &mut self.grid.cells {
            for (from, to) in &map {
                if cell.fg == *from {
                    cell.fg = *to;
                }
                if cell.bg == *from {
                    cell.bg = *to;
                }
            }
        }
    }

    /// Slice-6 openers with initial-tab rules: CDDA
    /// bionics/mutations open on ACTIVE when any
    /// activatable entry exists, else PASSIVE
    /// (bionics_ui.cpp / mutation_ui.cpp tab init).
    pub fn open_bionics(&mut self, any_active: bool) {
        self.open(UiState::Bionics, None);
        self.bionic_tab = if any_active { 0 } else { 1 };
    }
    pub fn open_mutations(&mut self, any_active: bool) {
        self.open(UiState::Mutations, None);
        self.mutation_tab = if any_active { 0 } else { 1 };
    }
    /// Return to Sort Armor after the equip selector
    /// (slice 6), restoring tab/cursor.
    pub fn reopen_sort_armor(&mut self, tab: usize, cursor: usize) {
        self.open(UiState::SortArmor, None);
        self.sort_tab = tab;
        self.cursor = cursor;
    }
    pub fn verb_return(&self) -> Option<VerbReturn> {
        self.verb_return
    }
    pub fn set_verb_return(&mut self, ret: Option<VerbReturn>) {
        self.verb_return = ret;
    }
    pub fn sort_tab(&self) -> usize {
        self.sort_tab
    }
    /// True while a slice-6 modal captures keys (`?`
    /// help must not open over it).
    pub fn slice6_capturing(&self) -> bool {
        self.bionic_mode != BionicMode::Normal
            || self.mutation_mode != MutationMode::Normal
            || self.sort_mode != SortMode::Normal
    }
    pub fn set_slice6_notice(&mut self, notice: String) {
        self.slice6_notice = notice;
    }

    /// Open Missions over `prev` (Gameplay `M`, or
    /// Overmap `M` — Esc returns there).
    pub fn open_missions(&mut self, prev: UiState) {
        self.open(UiState::Missions, None);
        self.mission_prev = prev;
    }

    pub fn mission_tab(&self) -> usize {
        self.mission_tab
    }
    pub fn faction_tab(&self) -> usize {
        self.faction_tab
    }
    pub fn diary_page(&self) -> usize {
        self.diary_page
    }
    pub fn scores_tab(&self) -> usize {
        self.scores_tab
    }
    /// True while a diary modal (edit/query) captures
    /// keys — `?` help must not open over it.
    pub fn diary_capturing(&self) -> bool {
        self.diary_mode != DiaryMode::Normal
    }

    /// Open the verb selector (Lane M2a) for `verb`: a
    /// fresh selector (cursor/filter reset, as `open` does)
    /// whose rows the world builds from the verb's
    /// eligibility set.
    pub fn open_verb(&mut self, verb: ItemVerb, player_pos: Option<[i32; 3]>) {
        self.open(UiState::VerbSelect, player_pos);
        self.verb = verb;
    }

    /// The verb selector's verb.
    pub fn verb(&self) -> ItemVerb {
        self.verb
    }

    /// Open the item-action menu (Lane M2a) for the carried
    /// stack with SOURCE index `source`. Deliberately NOT
    /// `open()`: the inventory underneath keeps its cursor
    /// and filter, so Esc returns to exactly the row the
    /// menu was opened from.
    pub fn open_action_menu(&mut self, source: usize) {
        self.state = UiState::ItemAction;
        self.action_source = Some(source);
        self.action_cursor = 0;
    }

    /// The item-action menu's item (carried SOURCE index).
    pub fn action_source(&self) -> Option<usize> {
        self.action_source
    }

    /// The item-action menu's cursor.
    pub fn action_cursor(&self) -> usize {
        self.action_cursor
    }

    /// Open targeting (Lane M2a): `throw_source` is the
    /// carried SOURCE index of the item to throw, or None
    /// for fire. The look cursor starts on the player (via
    /// `open`, as in LookAround).
    pub fn open_targeting(&mut self, throw_source: Option<usize>, player_pos: Option<[i32; 3]>) {
        self.open(UiState::Targeting, player_pos);
        self.target_throw = throw_source;
    }

    /// The targeting payload: Some(carried SOURCE index)
    /// for a throw, None for fire.
    pub fn target_throw(&self) -> Option<usize> {
        self.target_throw
    }

    /// Open the blind-throw selector (LOK-08): the throw
    /// verb selector with the look tile remembered.
    pub fn open_blind_throw(&mut self, target: [i32; 3], player_pos: Option<[i32; 3]>) {
        self.open_verb(ItemVerb::Throw, player_pos);
        self.blind_throw_target = Some(target);
    }

    pub fn blind_throw_target(&self) -> Option<[i32; 3]> {
        self.blind_throw_target
    }

    /// Slice 6 menus (look/targeting/wait/log/main menu)
    /// follow the GLOBAL style only — no per-menu
    /// override rows exist for them (decision, marked:
    /// same as selectors/palette in slice 5).
    pub fn modern_remaining(&self) -> bool {
        self.menu_style == MenuStyle::Modern
    }

    pub fn log_filter(&self) -> &str {
        &self.log_filter
    }
    pub fn log_filter_edit(&self) -> Option<&str> {
        self.log_filter_edit.as_deref()
    }
    pub fn log_scroll_up(&self) -> usize {
        self.scroll_up
    }
    /// Filtered message count under the active filter
    /// (the Modern search box's match count; same
    /// predicate as Classic).
    /// Messages under the active filter, oldest first
    /// (the Modern log document's rows).
    pub fn log_filtered_messages<'a>(&self, view: &'a UiView) -> Vec<&'a UiMessage> {
        view.messages
            .iter()
            .filter(|m| Self::log_filter_match(m, &self.log_filter))
            .collect()
    }
    pub fn log_match_count(&self, view: &UiView) -> usize {
        view.messages
            .iter()
            .filter(|m| Self::log_filter_match(m, &self.log_filter))
            .count()
    }
    pub fn sub_cursor(&self) -> usize {
        self.sub_cursor
    }
    pub fn menu_scroll(&self) -> usize {
        self.menu_scroll
    }
    pub fn look_fast_scroll(&self) -> bool {
        self.look_fast_scroll
    }
    pub fn set_cursor(&mut self, idx: usize) {
        self.cursor = idx;
    }
    pub fn set_sub_cursor(&mut self, idx: usize) {
        self.sub_cursor = idx;
    }

    /// Open the wait picker (`sleep` = the `$` sleep picker
    /// rather than the `|` wait picker).
    pub fn open_wait(&mut self, sleep: bool) {
        self.open(UiState::WaitMenu, None);
        self.wait_sleep = sleep;
    }

    /// Whether the wait picker is a sleep picker.
    pub fn wait_sleep(&self) -> bool {
        self.wait_sleep
    }

    // ---- Classic-menus slice 1: Help / ListItems /
    // ActionMenu / in-game Options ---------------------

    /// Open Help over `prev` (Esc/`q` return there).
    pub fn open_help(&mut self, prev: UiState) {
        // Slice 3: Help over advinv returns to the same
        // panes (CDDA registers HELP_KEYBINDINGS in
        // ADVANCED_INVENTORY); `open` would reset them.
        let om_cursor = self.overmap_cursor;
        // Slice 5: Help over missions/factions/diary/
        // scores returns to the same tab/pane/page (CDDA
        // registers HELP_KEYBINDINGS in all four).
        let slice5 = (
            self.mission_tab,
            self.mission_prev,
            self.faction_tab,
            self.diary_pane,
            self.diary_page,
            self.scores_tab,
            self.cursor,
        );
        // Slice 7: Help over construction/zones returns
        // to the same tab/cursor/toggles (CDDA registers
        // HELP_KEYBINDINGS in both contexts).
        self.help_slice7 = if matches!(
            prev,
            UiState::Construction | UiState::Zones
        ) {
            Some((
                self.cursor,
                self.con_tab,
                self.zone_show_all,
                self.zone_changed,
            ))
        } else {
            None
        };
        // Slice 8: Help over a manager returns to the
        // same tab/column/cursor (HELP_KEYBINDINGS is
        // registered in all five manager contexts).
        self.help_manager = if prev.is_manager() {
            Some((self.cursor, self.mgr_scope, self.mgr_col))
        } else {
            None
        };
        let mgr_origin = (self.mgr_origin, self.mgr_settings_row);
        let adv = (
            self.adv_sources,
            self.adv_parents.clone(),
            self.adv_focus,
            self.adv_cursors,
            self.adv_sort,
        );
        self.open(UiState::Help, None);
        self.help_prev = prev;
        self.mgr_origin = mgr_origin.0;
        self.mgr_settings_row = mgr_origin.1;
        if prev == UiState::Overmap {
            self.overmap_cursor = om_cursor;
        }
        if prev == UiState::AdvancedInventory {
            self.adv_sources = adv.0;
            self.adv_parents = adv.1;
            self.adv_focus = adv.2;
            self.adv_cursors = adv.3;
            self.adv_sort = adv.4;
        }
        // Slice 6: Help over bionics/mutations/medical/
        // body/sort returns to the same tab/cursor (CDDA
        // registers HELP_KEYBINDINGS in all five).
        let slice6 = (
            self.bionic_tab,
            self.bionic_examine,
            self.bionic_sort,
            self.mutation_tab,
            self.mutation_examine,
            self.medical_col,
            self.medical_cursors,
            self.sort_tab,
            self.sort_selected,
            self.cursor,
        );
        if matches!(
            prev,
            UiState::Missions | UiState::Factions | UiState::Diary | UiState::Scores
        ) {
            self.mission_tab = slice5.0;
            self.mission_prev = slice5.1;
            self.faction_tab = slice5.2;
            self.diary_pane = slice5.3;
            self.diary_page = slice5.4;
            self.scores_tab = slice5.5;
            self.cursor = slice5.6;
        }
        if matches!(
            prev,
            UiState::Bionics
                | UiState::Mutations
                | UiState::Medical
                | UiState::BodyStatus
                | UiState::SortArmor
        ) {
            self.bionic_tab = slice6.0;
            self.bionic_examine = slice6.1;
            self.bionic_sort = slice6.2;
            self.mutation_tab = slice6.3;
            self.mutation_examine = slice6.4;
            self.medical_col = slice6.5;
            self.medical_cursors = slice6.6;
            self.sort_tab = slice6.7;
            self.sort_selected = slice6.8;
            self.cursor = slice6.9;
        }
    }

    /// Help rows under the current filter, in table order.
    pub fn help_rows(&self) -> Vec<(&'static str, &'static str, &'static str, bool)> {
        KEYBINDINGS
            .iter()
            .copied()
            .filter(|(ctx, key, name, _)| {
                self.help_filter
                    .matches(&format!("{ctx} {key} {name}"))
            })
            .collect()
    }

    pub fn help_filter(&self) -> &TextFilter {
        &self.help_filter
    }

    /// Open ListItems over `prev`. `show_monsters` picks
    /// the initial tab (CDDA: if the current list is
    /// empty, switch to the non-empty one).
    pub fn open_list_items(&mut self, prev: UiState, show_monsters: bool) {
        self.open(UiState::ListItems, None);
        self.list_prev = prev;
        self.list_tab = if show_monsters {
            ListTab::Monsters
        } else {
            ListTab::Items
        };
        self.list_sort = ListSort::Distance;
    }

    pub fn list_tab(&self) -> ListTab {
        self.list_tab
    }
    pub fn list_sort(&self) -> ListSort {
        self.list_sort
    }

    /// ListItems rows for the current tab, filtered and
    /// sorted (CDDA sort cycle; monsters sort by
    /// distance/name — category modes collapse to those).
    pub fn list_display_entries(&self, view: &UiView) -> Vec<UiListEntry> {
        let src = match self.list_tab {
            ListTab::Items => &view.nearby_items,
            ListTab::Monsters => &view.nearby_monsters,
        };
        let mut rows: Vec<UiListEntry> = src
            .iter()
            .filter(|e| {
                self.list_filter
                    .matches(&format!("{} {}", e.name, e.category))
            })
            .cloned()
            .collect();
        let name_key = |e: &UiListEntry| e.name.to_lowercase();
        match self.list_sort {
            ListSort::Distance => rows.sort_by(|a, b| {
                a.distance
                    .cmp(&b.distance)
                    .then_with(|| name_key(a).cmp(&name_key(b)))
            }),
            ListSort::Name => rows.sort_by(|a, b| {
                name_key(a)
                    .cmp(&name_key(b))
                    .then_with(|| a.distance.cmp(&b.distance))
            }),
            ListSort::CategoryDistance => rows.sort_by(|a, b| {
                a.category
                    .cmp(&b.category)
                    .then_with(|| a.distance.cmp(&b.distance))
                    .then_with(|| name_key(a).cmp(&name_key(b)))
            }),
            ListSort::CategoryName => rows.sort_by(|a, b| {
                a.category
                    .cmp(&b.category)
                    .then_with(|| name_key(a).cmp(&name_key(b)))
            }),
        }
        rows
    }

    /// Open the action menu (Enter in Gameplay).
    pub fn open_actions_menu(&mut self) {
        self.open(UiState::ActionMenu, None);
    }

    /// Action-menu rows for the current level. Top level
    /// is CDDA's shape (categories, then Help) plus
    /// Options: DEVIATION (assistant default for Joey to
    /// weigh) — in CDDA Options/managers live in the Esc
    /// main-menu popup (`handle_main_menu`, action.cpp),
    /// not the action menu; the sim's Esc on the map is
    /// pinned to cancel/no-op (input_codes_gate) and its
    /// MainMenu is the entry screen, so the action menu
    /// is the in-game Options home that does not break
    /// either. Slice 8 lists the five managers beside
    /// Options on the same declared deviation (CDDA
    /// handle_main_menu order).
    pub fn action_menu_rows(&self) -> Vec<ActionMenuEntry> {
        match self.action_category {
            None => {
                let mut rows: Vec<ActionMenuEntry> = ACTION_CATEGORIES
                    .iter()
                    .enumerate()
                    .map(|(i, (name, _))| ActionMenuEntry {
                        label: format!("{name}\u{2026}"),
                        key_hint: String::new(),
                        kind: ActionMenuKind::Category(i),
                    })
                    .collect();
                rows.push(ActionMenuEntry {
                    label: "Help\u{2026}".to_string(),
                    key_hint: "0".to_string(),
                    kind: ActionMenuKind::Action(PaletteAction::Key('0')),
                });
                rows.push(ActionMenuEntry {
                    label: "Options".to_string(),
                    key_hint: String::new(),
                    kind: ActionMenuKind::Action(PaletteAction::Options),
                });
                for kind in ManagerKind::ALL {
                    rows.push(ActionMenuEntry {
                        label: kind.label().to_string(),
                        key_hint: String::new(),
                        kind: ActionMenuKind::Action(PaletteAction::Manager(kind)),
                    });
                }
                rows
            }
            Some(cat) => {
                let mut rows: Vec<ActionMenuEntry> = ACTION_CATEGORIES[cat]
                    .1
                    .iter()
                    .map(|(label, key)| ActionMenuEntry {
                        label: label.to_string(),
                        key_hint: key.to_string(),
                        kind: ActionMenuKind::Action(PaletteAction::Key(*key)),
                    })
                    .collect();
                rows.push(ActionMenuEntry {
                    label: "Back\u{2026}".to_string(),
                    key_hint: String::new(),
                    kind: ActionMenuKind::Back,
                });
                rows
            }
        }
    }

    /// Activate action-menu row `idx` (Enter or click —
    /// one path): category/back navigation happens here;
    /// an action row returns its action for the world to
    /// execute through the centralized dispatcher.
    pub fn action_menu_activate(&mut self, idx: usize) -> Option<PaletteAction> {
        let rows = self.action_menu_rows();
        let entry = rows.get(idx)?;
        match entry.kind {
            ActionMenuKind::Category(cat) => {
                self.action_category = Some(cat);
                self.cursor = 0;
                None
            }
            ActionMenuKind::Back => {
                self.action_category = None;
                self.cursor = 0;
                None
            }
            ActionMenuKind::Action(action) => Some(action),
        }
    }

    /// Open Options with an explicit return origin.
    pub fn open_options(&mut self, origin: OptionsOrigin) {
        self.open(UiState::Options, None);
        self.options_origin = origin;
    }

    pub fn options_origin(&self) -> OptionsOrigin {
        self.options_origin
    }

    // ---- Classic-menus slice 2: compare / related ----

    /// Category display name for a carried row (compare).
    fn compare_category_name(view: &UiView, row: &UiItemRow) -> String {
        view.item_categories
            .iter()
            .find(|(id, _, _)| id == &row.category)
            .map(|c| c.1.clone())
            .unwrap_or_else(|| row.category.clone())
    }

    /// Open the compare selector (slice 2). `first` is
    /// pre-picked from Inventory (cursor item) / Crafting
    /// (recipe result); None for DEFAULTMODE `I`, which
    /// picks both (CDDA `game_menus::inv::compare`,
    /// game_inventory.cpp: "Select two items to compare
    /// them."). Bounded: carried stacks only — CDDA also
    /// offers nearby ground/vehicle items, which the sim
    /// view does not carry as rows (declared). The origin
    /// cursor (and crafting batch mode) survive: state is
    /// set directly, not through `open`.
    pub fn open_compare_select(
        &mut self,
        origin: CompareOrigin,
        first: Option<CompareItem>,
    ) {
        self.compare_saved_cursor = self.cursor;
        self.compare_origin = origin;
        self.compare_first = first;
        self.compare_second = None;
        self.state = UiState::CompareSelect;
        self.cursor = 0;
    }

    /// Inventory `I`: compare the cursor item with a
    /// picked carried item. DEVIATION (task-directed,
    /// declared): CDDA 0.I-1 has no INVENTORY COMPARE
    /// binding (keybindings.json: COMPARE is CRAFTING +
    /// LIST_ITEMS, `compare` is DEFAULTMODE); the flow
    /// mirrors CDDA's crafting compare with the cursor
    /// item as the fixed side. False when nothing is
    /// carried / no cursor row (caller logs CDDA's
    /// "There are no items to compare.").
    pub fn open_compare_from_inventory(&mut self, view: &UiView) -> bool {
        self.sel_ensure(view);
        let Some(src) = self.cursor_source() else {
            return false;
        };
        let Some(row) = view.carried_rows.get(src) else {
            return false;
        };
        let first = CompareItem::from_row(row, Self::compare_category_name(view, row));
        self.open_compare_select(CompareOrigin::Inventory, Some(first));
        true
    }

    /// Crafting `I` (CDDA COMPARE, "Compare recipe to item
    /// in inventory"): recipe result vs a picked carried
    /// item (crafting_gui.cpp compare_recipe_with_item).
    pub fn open_compare_from_crafting(&mut self, view: &UiView) -> bool {
        if view.carried_rows.is_empty() {
            return false;
        }
        let Some(recipe) = self.craft_selected_recipe(view) else {
            return false;
        };
        let first = CompareItem::from_recipe(&recipe);
        self.open_compare_select(CompareOrigin::Crafting, Some(first));
        true
    }

    /// Leave compare (selector or screen) back to the
    /// origin menu with its cursor restored.
    fn close_compare(&mut self) -> bool {
        self.state = self.compare_origin.state();
        self.cursor = self.compare_saved_cursor;
        self.compare_first = None;
        self.compare_second = None;
        true
    }

    /// Pick the compare selector's cursor row (Enter or
    /// click on the selected row): first pick arms the
    /// second, second pick opens the compare screen.
    fn compare_pick(&mut self, view: &UiView) -> bool {
        let Some(row) = view.carried_rows.get(self.cursor) else {
            return false;
        };
        let item = CompareItem::from_row(row, Self::compare_category_name(view, row));
        if self.compare_first.is_none() {
            self.compare_first = Some(item);
            self.cursor = 0;
        } else {
            self.compare_second = Some(item);
            self.state = UiState::Compare;
            self.cursor = 0;
        }
        true
    }

    fn apply_compare_select_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let len = view.carried_rows.len();
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return changed;
        }
        match key_code {
            k if k == KEY_ESCAPE => return self.close_compare(),
            k if k == KEY_ENTER => return self.compare_pick(view),
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q') => self.close_compare(),
            _ => false,
        }
    }

    fn apply_compare_key(&mut self, key_code: i32) -> bool {
        // CDDA compare_item_menu: QUIT closes (scroll keys
        // exist upstream; the bounded screen fits one
        // page, declared).
        match key_code {
            k if k == KEY_ESCAPE => self.close_compare(),
            _ => match char::from_u32(key_code as u32) {
                Some('q') => self.close_compare(),
                _ => false,
            },
        }
    }

    /// Open the repair selector (slice 2b) for the tool
    /// stack `tool_id`: CDDA's `game_menus::inv::repair`.
    /// State is set through `open` (cursor/filter reset);
    /// the tool identity is stored after, since `open`
    /// clears it for every other state.
    pub fn open_repair(&mut self, tool_id: u32, player_pos: Option<[i32; 3]>) {
        self.open(UiState::RepairSelect, player_pos);
        self.repair_tool_id = Some(tool_id);
    }

    pub fn repair_tool_id(&self) -> Option<u32> {
        self.repair_tool_id
    }

    /// Repair selector keys: navigation, Esc/`q` back to
    /// Gameplay (CDDA's selector cancel — "Never mind.").
    /// Enter executes, so the world intercepts it first.
    fn apply_repair_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let len = view.repair_rows.len();
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return changed;
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                self.repair_tool_id = None;
                true
            }
            _ => match char::from_u32(key_code as u32) {
                Some('q') => {
                    self.state = UiState::Gameplay;
                    self.repair_tool_id = None;
                    true
                }
                _ => false,
            },
        }
    }

    /// Open related recipes (`L`, CDDA RELATED_RECIPES):
    /// COMPONENTS = recipes producing the selected
    /// recipe's component items, RESULTS = recipes using
    /// its result as a component (crafting_gui.cpp
    /// peek_related_recipe), computed from the corpus.
    /// Bounded: all corpus recipes (CDDA lists known
    /// recipes; the sim has no learned state, declared),
    /// deduped by recipe, name-sorted per section.
    /// False when nothing is related / no selection.
    pub fn open_related(&mut self, view: &UiView) -> bool {
        let cursor = self.cursor;
        let Some(current_idx) = self.craft_ensure_list(view).get(cursor).copied() else {
            return false;
        };
        let Some(index) = self.craft_index.clone() else {
            return false;
        };
        let current = &index.recipes[current_idx];
        let component_ids: Vec<&str> = current
            .components
            .iter()
            .flat_map(|g| g.iter().map(|(id, _, _)| id.as_str()))
            .collect();
        let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::new();
        seen.insert(current_idx);
        let mut section_rows = |section: &'static str,
                                pred: &dyn Fn(&CraftRecipe) -> bool|
         -> Vec<RelatedRow> {
            let mut hits: Vec<usize> = index
                .recipes
                .iter()
                .enumerate()
                .filter(|(i, r)| !seen.contains(i) && pred(r))
                .map(|(i, _)| i)
                .collect();
            hits.sort_by_key(|&i| index.recipes[i].result_name.to_lowercase());
            hits.into_iter()
                .filter(|i| seen.insert(*i))
                .map(|i| RelatedRow {
                    section,
                    label: index.recipes[i].result_name.clone(),
                    recipe_idx: Some(i),
                })
                .collect()
        };
        let components = section_rows("COMPONENTS", &|r: &CraftRecipe| {
            component_ids.contains(&r.result.as_str())
        });
        let result_id = current.result.clone();
        let results = section_rows("RESULTS", &|r: &CraftRecipe| {
            r.components
                .iter()
                .flat_map(|g| g.iter())
                .any(|(id, _, _)| id == &result_id)
        });
        if components.is_empty() && results.is_empty() {
            return false;
        }
        let mut rows = Vec::new();
        if !components.is_empty() {
            rows.push(RelatedRow {
                section: "COMPONENTS",
                label: "COMPONENTS".to_string(),
                recipe_idx: None,
            });
            rows.extend(components);
        }
        if !results.is_empty() {
            rows.push(RelatedRow {
                section: "RESULTS",
                label: "RESULTS".to_string(),
                recipe_idx: None,
            });
            rows.extend(results);
        }
        self.related_rows = rows;
        self.related_saved_cursor = self.cursor;
        self.state = UiState::RelatedRecipes;
        // Cursor starts on the first recipe row, not a heading.
        self.cursor = self
            .related_rows
            .iter()
            .position(|r| r.recipe_idx.is_some())
            .unwrap_or(0);
        true
    }

    /// Move the related cursor, skipping section headings.
    fn related_move(&mut self, delta: i32) -> bool {
        let len = self.related_rows.len();
        if len == 0 {
            return false;
        }
        let mut next = self.cursor as i32;
        loop {
            next += delta.signum();
            if next < 0 || next >= len as i32 {
                return false;
            }
            if self.related_rows[next as usize].recipe_idx.is_some() {
                break;
            }
        }
        // Page moves land delta rows away, then settle on
        // a recipe row.
        if delta.abs() > 1 {
            let target = (self.cursor as i32 + delta).clamp(0, len as i32 - 1);
            let mut t = target;
            while t >= 0
                && t < len as i32
                && self.related_rows[t as usize].recipe_idx.is_none()
            {
                t += delta.signum();
            }
            if t >= 0 && t < len as i32 {
                next = t;
            }
        }
        if next as usize == self.cursor {
            return false;
        }
        self.cursor = next as usize;
        true
    }

    /// Jump to the related cursor's recipe (Enter / click
    /// on the selected row): CDDA sets the crafting filter
    /// to the recipe name; the sim does that and lands the
    /// cursor on the exact recipe in the filtered list.
    fn related_jump(&mut self, view: &UiView) -> bool {
        let Some(row) = self.related_rows.get(self.cursor) else {
            return false;
        };
        let Some(ri) = row.recipe_idx else {
            return false;
        };
        let Some(name) = self
            .craft_index
            .as_ref()
            .and_then(|i| i.recipes.get(ri))
            .map(|r| r.result_name.clone())
        else {
            return false;
        };
        self.craft_filter = name;
        self.craft_edit = None;
        self.craft_cache = None;
        self.state = UiState::Crafting;
        self.craft_detail_scroll = 0;
        self.craft_list_top = 0;
        let pos = self.craft_ensure_list(view).iter().position(|&x| x == ri);
        self.cursor = pos.unwrap_or(0);
        true
    }

    // ---- Classic-menus slice 3: advanced inventory ----
    //
    // CDDA `advanced_inventory::process_action`
    // (advanced_inv.cpp): source keys change the FOCUSED
    // pane's square (`change_square`), h/l/Tab move focus
    // (LEFT/RIGHT/TOGGLE_TAB), Enter/M/,/m move to the
    // other pane, s sorts, * favorites, e examines, o
    // examines contents, u unloads, p toggles auto-pickup.
    // Execution keys are world-intercepted (rules.rs
    // `execute_adv_action`); everything here is view state.

    pub fn adv_sources(&self) -> [AdvSource; 2] {
        self.adv_sources
    }
    pub fn adv_focus(&self) -> usize {
        self.adv_focus
    }
    pub fn adv_sort(&self) -> AdvSort {
        self.adv_sort
    }
    pub fn set_adv_notice(&mut self, notice: String) {
        self.adv_notice = notice;
    }
    pub fn adv_notice(&self) -> &str {
        &self.adv_notice
    }
    /// The quantity prompt buffer while MOVE_VARIABLE
    /// entry is open.
    pub fn adv_qty_prompt(&self) -> Option<&str> {
        self.adv_qty.as_deref()
    }
    pub fn close_adv_qty(&mut self) {
        self.adv_qty = None;
    }
    pub fn adv_detail_open(&self) -> bool {
        self.adv_detail
    }
    pub fn adv_filter_editing(&self) -> bool {
        self.adv_filter.editing()
    }
    pub fn contents_for(&self) -> Option<u32> {
        self.contents_for
    }
    pub fn open_contents(&mut self, container: u32) {
        self.contents_for = Some(container);
        self.contents_cursor = 0;
    }
    pub fn close_contents(&mut self) {
        self.contents_for = None;
    }
    /// Contents-overlay cursor move (Inventory overlay;
    /// advinv routes through apply_adv_key).
    pub fn contents_move(&mut self, view: &UiView, delta: i32) -> bool {
        let len = view.contents.as_ref().map_or(0, |c| c.rows.len());
        if len == 0 {
            return false;
        }
        let next = (self.contents_cursor as i32 + delta)
            .clamp(0, len as i32 - 1) as usize;
        if next == self.contents_cursor {
            return false;
        }
        self.contents_cursor = next;
        true
    }

    /// One pane's rows in display order: filter applied,
    /// then the sort mode (stable, so equal keys keep
    /// source order). Renderer, click, and execution all
    /// read this order, so the cursor row is the moved row.
    pub fn adv_display_rows(&self, view: &UiView, pane: usize) -> Vec<AdvRow> {
        let mut rows: Vec<AdvRow> = view.adv_panes[pane]
            .rows
            .iter()
            .filter(|r| self.adv_filter.matches(&r.row.name))
            .cloned()
            .collect();
        match self.adv_sort {
            AdvSort::None => {}
            AdvSort::Name => rows.sort_by(|a, b| a.row.name.cmp(&b.row.name)),
            AdvSort::Weight => rows.sort_by_key(|r| {
                std::cmp::Reverse(r.row.weight_g * r.row.count as u64)
            }),
            AdvSort::Volume => rows.sort_by_key(|r| {
                std::cmp::Reverse(r.row.volume_ml * r.row.count as u64)
            }),
            AdvSort::Density => rows.sort_by(|a, b| {
                let d = |r: &AdvRow| {
                    if r.row.volume_ml == 0 {
                        0.0
                    } else {
                        r.row.weight_g as f64 / r.row.volume_ml as f64
                    }
                };
                d(b).partial_cmp(&d(a)).unwrap_or(std::cmp::Ordering::Equal)
            }),
            AdvSort::Category => rows.sort_by(|a, b| {
                a.row
                    .category
                    .cmp(&b.row.category)
                    .then_with(|| a.row.name.cmp(&b.row.name))
            }),
            AdvSort::Damage => {
                rows.sort_by_key(|r| std::cmp::Reverse(r.row.damage))
            }
            AdvSort::Price => rows.sort_by_key(|r| {
                std::cmp::Reverse(r.row.price_cents.unwrap_or(0))
            }),
            AdvSort::Stacks => {
                rows.sort_by_key(|r| std::cmp::Reverse(r.row.count))
            }
        }
        rows
    }

    /// The focused pane's cursor row in display order.
    pub fn adv_selected(&self, view: &UiView) -> Option<AdvRow> {
        let rows = self.adv_display_rows(view, self.adv_focus);
        rows.get(self.adv_cursors[self.adv_focus].min(rows.len().saturating_sub(1)))
            .cloned()
    }

    fn adv_clamp_cursors(&mut self, view: &UiView) {
        for pane in 0..2 {
            let len = self.adv_display_rows(view, pane).len();
            if self.adv_cursors[pane] >= len {
                self.adv_cursors[pane] = len.saturating_sub(1);
            }
        }
    }

    fn adv_move_cursor(&mut self, view: &UiView, delta: i32) -> bool {
        let rows = self.adv_display_rows(view, self.adv_focus);
        if rows.is_empty() {
            return false;
        }
        let cur = self.adv_cursors[self.adv_focus].min(rows.len() - 1);
        let next = if self.adv_category_mode && delta != 0 {
            // CATEGORY_SELECTION: j/k jump between
            // categories (advanced_inv.cpp scroll_category).
            let cat = &rows[cur].row.category;
            if delta > 0 {
                (cur + 1..rows.len())
                    .find(|&i| &rows[i].row.category != cat)
                    .unwrap_or(cur)
            } else {
                (0..cur)
                    .rev()
                    .find(|&i| &rows[i].row.category != cat)
                    .map(|i| {
                        let c = rows[i].row.category.clone();
                        (0..=i)
                            .find(|&j| rows[j].row.category == c)
                            .unwrap_or(i)
                    })
                    .unwrap_or(cur)
            }
        } else {
            (cur as i32 + delta).clamp(0, rows.len() as i32 - 1) as usize
        };
        if next == cur {
            return false;
        }
        self.adv_cursors[self.adv_focus] = next;
        true
    }

    /// Change the focused pane's source (CDDA
    /// `change_square`): selecting the other pane's source
    /// swaps focus instead (CDDA swap_panes), container /
    /// parent walk the parent stack, dragged vehicle
    /// refuses with CDDA's popup text (the sim has no
    /// dragged-vehicle state — declared).
    fn adv_change_source(&mut self, view: &UiView, source: AdvSource) -> bool {
        let focus = self.adv_focus;
        match source {
            AdvSource::DraggedVehicle => {
                self.adv_notice = "You aren't dragging a vehicle.".to_string();
                true
            }
            AdvSource::Container(_) => {
                // `c` enters the cursor item as a container.
                let Some(sel) = self.adv_selected(view) else {
                    self.adv_notice = "That isn't a container.".to_string();
                    return true;
                };
                if sel.row.container_capacity_ml == 0 {
                    self.adv_notice = "That isn't a container.".to_string();
                    return true;
                }
                if self.adv_sources[1 - focus] == AdvSource::Container(sel.item) {
                    self.adv_focus = 1 - focus;
                    return true;
                }
                let prev = self.adv_sources[focus];
                let prev_cursor = self.adv_cursors[focus];
                self.adv_parents[focus].push((prev, prev_cursor));
                self.adv_sources[focus] = AdvSource::Container(sel.item);
                self.adv_cursors[focus] = 0;
                self.adv_notice.clear();
                true
            }
            _ => {
                if self.adv_sources[1 - focus] == source
                    && self.adv_sources[focus] != source
                {
                    // CDDA swap_panes: the square is already
                    // up on the other side.
                    self.adv_focus = 1 - focus;
                    return true;
                }
                self.adv_sources[focus] = source;
                self.adv_parents[focus].clear();
                self.adv_cursors[focus] = 0;
                self.adv_notice.clear();
                true
            }
        }
    }

    fn adv_parent(&mut self) -> bool {
        let focus = self.adv_focus;
        if !matches!(self.adv_sources[focus], AdvSource::Container(_)) {
            self.adv_notice = "You aren't in a container.".to_string();
            return true;
        }
        match self.adv_parents[focus].pop() {
            Some((prev, prev_cursor)) => {
                // CDDA target_item_after_recalc: land back
                // on the container row we entered from.
                self.adv_sources[focus] = prev;
                self.adv_cursors[focus] = prev_cursor;
                self.adv_notice.clear();
            }
            None => {
                self.adv_sources[focus] = AdvSource::Inventory;
                self.adv_cursors[focus] = 0;
            }
        }
        true
    }

    fn apply_adv_key(&mut self, key_code: i32, view: &UiView) -> bool {
        // Contents overlay / detail / quantity prompt /
        // filter entry each capture keys first.
        if self.contents_for.is_some() {
            let len = view.contents.as_ref().map_or(0, |c| c.rows.len());
            match key_code {
                k if k == KEY_ESCAPE => {
                    self.contents_for = None;
                    return true;
                }
                k if k == KEY_DOWN => {
                    if len > 0 && self.contents_cursor + 1 < len {
                        self.contents_cursor += 1;
                        return true;
                    }
                    return false;
                }
                k if k == KEY_UP => {
                    if self.contents_cursor > 0 {
                        self.contents_cursor -= 1;
                        return true;
                    }
                    return false;
                }
                _ => {}
            }
            return match char::from_u32(key_code as u32) {
                Some('q') => {
                    self.contents_for = None;
                    true
                }
                Some('j') if len > 0 && self.contents_cursor + 1 < len => {
                    self.contents_cursor += 1;
                    true
                }
                Some('k') if self.contents_cursor > 0 => {
                    self.contents_cursor -= 1;
                    true
                }
                _ => false,
            };
        }
        if self.adv_detail {
            match key_code {
                k if k == KEY_ESCAPE => {
                    self.adv_detail = false;
                    return true;
                }
                _ => {}
            }
            return match char::from_u32(key_code as u32) {
                Some('q' | 'e') => {
                    self.adv_detail = false;
                    true
                }
                _ => false,
            };
        }
        if self.adv_qty.is_some() {
            // MOVE_VARIABLE quantity entry: digits type,
            // Backspace edits, Esc cancels; Enter confirms
            // (world-intercepted before this handler).
            match key_code {
                k if k == KEY_ESCAPE => {
                    self.adv_qty = None;
                    return true;
                }
                k if k == KEY_BACKSPACE => {
                    if let Some(buf) = &mut self.adv_qty {
                        buf.pop();
                    }
                    return true;
                }
                _ => {}
            }
            if let Some(ch) = char::from_u32(key_code as u32) {
                if ch.is_ascii_digit() {
                    if let Some(buf) = &mut self.adv_qty {
                        if buf.len() < 6 {
                            buf.push(ch);
                        }
                    }
                    return true;
                }
            }
            return false;
        }
        if self.adv_filter.editing() {
            let changed = self.adv_filter.apply_edit_key(key_code);
            if changed {
                self.adv_cursors = [0, 0];
            }
            return changed;
        }
        self.adv_clamp_cursors(view);
        // KEYPAD_1..9 / KEYPAD_0 source squares,
        // KEYPAD_DIVIDE filter, KEYPAD_MULTIPLY favorite
        // (the context's keyboard_code bindings).
        if (KEY_KEYPAD_0..=KEY_KEYPAD_0 + 9).contains(&key_code) {
            let n = key_code - KEY_KEYPAD_0;
            if n == 0 {
                return self.adv_change_source(view, AdvSource::Inventory);
            }
            let dx = (n - 1) % 3 - 1;
            let dy = 1 - (n - 1) / 3;
            return self.adv_change_source(view, AdvSource::Tile(dx, dy));
        }
        if key_code == KEY_KEYPAD_DIVIDE {
            return self.adv_filter.open_edit();
        }
        if key_code == KEY_KEYPAD_MULTIPLY {
            if let Some(sel) = self.adv_selected(view) {
                if !sel.row.item_id.is_empty() {
                    if !self.item_favorites.remove(&sel.row.item_id) {
                        self.item_favorites.insert(sel.row.item_id.clone());
                    }
                    return true;
                }
            }
            return false;
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_TAB => {
                self.adv_focus = 1 - self.adv_focus;
                return true;
            }
            k if k == KEY_UP => return self.adv_move_cursor(view, -1),
            k if k == KEY_DOWN => return self.adv_move_cursor(view, 1),
            k if k == KEY_LEFT => {
                self.adv_focus = 0;
                return true;
            }
            k if k == KEY_RIGHT => {
                self.adv_focus = 1;
                return true;
            }
            k if k == KEY_PAGE_UP => return self.adv_move_cursor(view, -10),
            k if k == KEY_PAGE_DOWN => return self.adv_move_cursor(view, 10),
            k if k == KEY_HOME => {
                self.adv_cursors[self.adv_focus] = 0;
                return true;
            }
            k if k == KEY_END => {
                let len = self.adv_display_rows(view, self.adv_focus).len();
                self.adv_cursors[self.adv_focus] = len.saturating_sub(1);
                return true;
            }
            // Enter / M / , / u / p / o execute world rules
            // and are intercepted before this handler.
            k if k == KEY_ENTER => return false,
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        // Keypad source squares arrive as KEYPAD_1..9 codes
        // (no char form); handled below via key_code.
        match ch {
            'q' | 'Q' | ' ' => {
                // QUIT (Esc/q/Q/Space in the context).
                self.state = UiState::Gameplay;
                true
            }
            'j' => self.adv_move_cursor(view, 1),
            'k' => self.adv_move_cursor(view, -1),
            'h' => {
                self.adv_focus = 0;
                true
            }
            'l' => {
                self.adv_focus = 1;
                true
            }
            '>' => self.adv_move_cursor(view, 10),
            '<' => self.adv_move_cursor(view, -10),
            // ITEMS_* squares: numpad layout digits.
            '7' => self.adv_change_source(view, AdvSource::Tile(-1, -1)),
            '8' => self.adv_change_source(view, AdvSource::Tile(0, -1)),
            '9' => self.adv_change_source(view, AdvSource::Tile(1, -1)),
            '4' => self.adv_change_source(view, AdvSource::Tile(-1, 0)),
            '5' => self.adv_change_source(view, AdvSource::Tile(0, 0)),
            '6' => self.adv_change_source(view, AdvSource::Tile(1, 0)),
            '1' => self.adv_change_source(view, AdvSource::Tile(-1, 1)),
            '2' => self.adv_change_source(view, AdvSource::Tile(0, 1)),
            '3' => self.adv_change_source(view, AdvSource::Tile(1, 1)),
            'i' | 'I' | '0' => {
                self.adv_change_source(view, AdvSource::Inventory)
            }
            'a' | 'A' => self.adv_change_source(view, AdvSource::Around),
            'd' | 'D' => {
                self.adv_change_source(view, AdvSource::DraggedVehicle)
            }
            'w' | 'W' => self.adv_change_source(view, AdvSource::Worn),
            'c' | 'C' => {
                // Placeholder source; adv_change_source
                // resolves the cursor container.
                self.adv_change_source(view, AdvSource::Container(0))
            }
            'x' | 'X' => self.adv_parent(),
            's' | 'S' => {
                self.adv_sort = self.adv_sort.next();
                self.adv_notice.clear();
                true
            }
            't' => {
                self.adv_category_mode = !self.adv_category_mode;
                true
            }
            'v' | 'V' => {
                // TOGGLE_VEH: no vehicle cargo model in the
                // sim (declared) — CDDA's popup text.
                self.adv_notice =
                    "There's no vehicle storage space there.".to_string();
                true
            }
            '*' => match self.adv_selected(view) {
                Some(sel) if !sel.row.item_id.is_empty() => {
                    if !self.item_favorites.remove(&sel.row.item_id) {
                        self.item_favorites.insert(sel.row.item_id.clone());
                    }
                    true
                }
                _ => false,
            },
            'e' | 'E' => {
                if self.adv_selected(view).is_some() {
                    self.adv_detail = true;
                    true
                } else {
                    false
                }
            }
            'm' => {
                // MOVE_VARIABLE_ITEM: quantity prompt.
                if self.adv_selected(view).is_some() {
                    self.adv_qty = Some(String::new());
                    true
                } else {
                    false
                }
            }
            '/' | 'f' | 'F' => self.adv_filter.open_edit(),
            'r' | 'R' => {
                let changed = self.adv_filter.reset();
                if changed {
                    self.adv_cursors = [0, 0];
                }
                changed
            }
            _ => false,
        }
    }

    fn apply_related_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let page = self.classic_page_rows() as i32;
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Crafting;
                self.cursor = self.related_saved_cursor;
                return true;
            }
            k if k == KEY_ENTER => return self.related_jump(view),
            k if k == KEY_UP => return self.related_move(-1),
            k if k == KEY_DOWN => return self.related_move(1),
            k if k == KEY_PAGE_UP => return self.related_move(-page),
            k if k == KEY_PAGE_DOWN => return self.related_move(page),
            k if k == KEY_HOME => {
                let first = self
                    .related_rows
                    .iter()
                    .position(|r| r.recipe_idx.is_some())
                    .unwrap_or(0);
                if self.cursor == first {
                    return false;
                }
                self.cursor = first;
                return true;
            }
            k if k == KEY_END => {
                let last = self
                    .related_rows
                    .iter()
                    .rposition(|r| r.recipe_idx.is_some())
                    .unwrap_or(0);
                if self.cursor == last {
                    return false;
                }
                self.cursor = last;
                return true;
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q') => {
                self.state = UiState::Crafting;
                self.cursor = self.related_saved_cursor;
                true
            }
            Some('j') => self.related_move(1),
            Some('k') => self.related_move(-1),
            _ => false,
        }
    }

    /// Shared list navigation for the slice-1 states:
    /// Up/Down, j/k, PgUp/PgDn, Home/End (HELP_KEYBINDINGS
    /// / LIST_ITEMS register PAGE_UP/PAGE_DOWN/HOME/END;
    /// j/k are the UP/DOWN bindings). Returns Some(true)
    /// when the key was navigation (changed or clamped).
    fn classic_list_nav(&mut self, key_code: i32, len: usize) -> Option<bool> {
        let page = self.classic_page_rows() as i32;
        match key_code {
            k if k == KEY_UP => Some(self.move_cursor(-1, len)),
            k if k == KEY_DOWN => Some(self.move_cursor(1, len)),
            k if k == KEY_PAGE_UP => Some(self.move_cursor(-page, len)),
            k if k == KEY_PAGE_DOWN => Some(self.move_cursor(page, len)),
            k if k == KEY_HOME => Some(self.move_cursor(-(len as i32), len)),
            k if k == KEY_END => Some(self.move_cursor(len as i32, len)),
            _ => match char::from_u32(key_code as u32) {
                Some('j') => Some(self.move_cursor(1, len)),
                Some('k') => Some(self.move_cursor(-1, len)),
                _ => None,
            },
        }
    }

    /// Visible row count of the full-frame classic list
    /// (title + filter + footer rows reserved).
    fn classic_page_rows(&self) -> usize {
        self.layout().rows.saturating_sub(6).max(1)
    }

    /// First visible row index keeping the cursor in the
    /// page (the palette_top pattern, shared by renderer
    /// and click hit-test).
    fn classic_list_top(&self, page: usize) -> usize {
        if self.cursor >= page {
            self.cursor + 1 - page
        } else {
            0
        }
    }

    /// Help keys: FILTER search (`/`/`f`), RESET_FILTER
    /// (`r`), navigation, Esc/`q` close when not editing
    /// (DISPLAY_HELP QUIT is Esc/q; HELP_KEYBINDINGS QUIT
    /// is Esc-only because `q` is search text — while
    /// editing, `q` types, which is exactly that rule).
    /// Close Help back to the state it opened over,
    /// restoring slice-7 tab/cursor/toggles.
    fn close_help(&mut self) {
        self.state = self.help_prev;
        if let Some((cursor, scope, col)) = self.help_manager.take() {
            self.cursor = cursor;
            self.mgr_scope = scope;
            self.mgr_col = col;
        }
        if let Some((cursor, con_tab, show_all, changed)) =
            self.help_slice7.take()
        {
            self.cursor = cursor;
            self.con_tab = con_tab;
            self.zone_show_all = show_all;
            self.zone_changed = changed;
        }
    }

    fn apply_help_key(&mut self, key_code: i32) -> bool {
        if self.help_filter.editing() {
            let changed = self.help_filter.apply_edit_key(key_code);
            if changed {
                self.cursor = 0;
            }
            return changed;
        }
        let len = self.help_rows().len();
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return changed;
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.close_help();
                return true;
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q') => {
                self.close_help();
                true
            }
            Some('/' | 'f' | 'F') => self.help_filter.open_edit(),
            Some('r' | 'R') => {
                let changed = self.help_filter.reset();
                if changed {
                    self.cursor = 0;
                }
                changed
            }
            _ => false,
        }
    }

    /// ListItems keys (LIST_ITEMS / LIST_MONSTERS
    /// contexts): Tab switches tab, `s`/`S` sort (items),
    /// `e`/`E` examine detail, FILTER search, navigation,
    /// Esc/`q` close to the return state. Declared gaps:
    /// COMPARE (`I`/`c`), PRIORITY (`+`/`-`), TRAVEL_TO
    /// (`T`), safemode blacklist (`a`/`r` on monsters),
    /// look/fire from monsters — not bound, not faked.
    fn apply_list_key(&mut self, key_code: i32, view: &UiView) -> bool {
        if self.list_filter.editing() {
            let changed = self.list_filter.apply_edit_key(key_code);
            if changed {
                self.cursor = 0;
            }
            return changed;
        }
        let len = self.list_display_entries(view).len();
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return changed;
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = self.list_prev;
                return true;
            }
            k if k == KEY_TAB => {
                self.list_tab = match self.list_tab {
                    ListTab::Items => ListTab::Monsters,
                    ListTab::Monsters => ListTab::Items,
                };
                self.cursor = 0;
                self.list_detail = false;
                return true;
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q') => {
                self.state = self.list_prev;
                true
            }
            Some('s' | 'S') if self.list_tab == ListTab::Items => {
                self.list_sort = self.list_sort.next();
                self.cursor = 0;
                true
            }
            Some('e' | 'E') => {
                if len == 0 {
                    false
                } else {
                    self.list_detail = !self.list_detail;
                    true
                }
            }
            Some('/' | 'f' | 'F') => self.list_filter.open_edit(),
            Some('r' | 'R') => {
                let changed = self.list_filter.reset();
                if changed {
                    self.cursor = 0;
                }
                changed
            }
            _ => false,
        }
    }

    /// Action-menu keys: navigation, Esc/`q` back a level
    /// (category -> top -> Gameplay). Enter executes —
    /// world-intercepted, a no-op here (selector shape).
    fn apply_actions_key(&mut self, key_code: i32) -> bool {
        let len = self.action_menu_rows().len();
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return changed;
        }
        let back = |ui: &mut Ui| {
            if ui.action_category.is_some() {
                ui.action_category = None;
                ui.cursor = 0;
            } else {
                ui.state = UiState::Gameplay;
            }
            true
        };
        match key_code {
            k if k == KEY_ESCAPE => back(self),
            k if k == KEY_ENTER => false,
            _ => match char::from_u32(key_code as u32) {
                Some('q') => back(self),
                _ => false,
            },
        }
    }

    /// Open the extended description over the current look
    /// cursor (Lane P5): CDDA's constructor picks the
    /// initial tab from the tile — a seen creature first,
    /// then furniture, then a vehicle, else terrain (the
    /// enum's default). The world has already built the
    /// tab texts into `view` for the cursor tile; an empty
    /// text means nothing of that kind is seen there.
    pub fn open_extended_desc(&mut self, view: &UiView) {
        self.state = UiState::ExtendedDesc;
        self.desc_tab = if !view.look_desc.creature.is_empty() {
            DescTab::Creature
        } else if !view.look_desc.furniture.is_empty() {
            DescTab::Furniture
        } else if !view.look_desc.vehicle.is_empty() {
            DescTab::Vehicle
        } else {
            DescTab::Terrain
        };
        self.desc_scroll = 0;
    }

    /// The extended description's selected tab.
    pub fn desc_tab(&self) -> DescTab {
        self.desc_tab
    }

    /// The selector's chosen rows as SOURCE indices (Lane
    /// M1 semantics, Parity P3 addressing): the marked rows
    /// when any visible row is marked, else the cursor row
    /// alone; empty when the list is empty. The world
    /// executes exactly these on Enter. (Replaces the M1-era
    /// `selection(len)`, whose indices were display
    /// positions — meaningless once P3 groups and filters
    /// the display.)
    pub fn selection_sources(&self) -> Vec<usize> {
        let items: Vec<usize> = self
            .sel_rows
            .iter()
            .filter_map(|r| match r {
                SelRow::Item(i) => Some(*i),
                SelRow::Heading { .. } => None,
            })
            .collect();
        if items.is_empty() {
            return Vec::new();
        }
        let marked: Vec<usize> = items
            .iter()
            .copied()
            .filter(|i| self.marked.contains(i))
            .collect();
        if !marked.is_empty() {
            return marked;
        }
        items.get(self.cursor).copied().into_iter().collect()
    }

    /// Whether the stack with SOURCE index `i` is marked
    /// (selector rendering).
    pub fn is_marked(&self, i: usize) -> bool {
        self.marked.contains(&i)
    }

    pub fn marked_count(&self) -> usize {
        self.marked.len()
    }

    /// Slice 5 quantity prompt: the chosen quantity for
    /// stack `src` (1 = the Classic one-unit rule).
    pub fn sel_quantity(&self, src: usize) -> usize {
        self.sel_qty.get(&src).copied().unwrap_or(1)
    }

    /// The selector's chosen (source, quantity) pairs —
    /// `selection_sources` with each stack's quantity,
    /// clamped to the stack's count by the caller (the Ui
    /// does not own counts for every family state).
    pub fn selection_quantities(&self) -> Vec<(usize, usize)> {
        self.selection_sources()
            .into_iter()
            .map(|src| (src, self.sel_quantity(src)))
            .collect()
    }

    /// Adjust the cursor stack's quantity by `delta`
    /// (clamped 1..=count; marking the stack when raised
    /// above 1 so the confirm set includes it). Selector
    /// states only. Returns true when anything changed.
    pub fn adjust_sel_quantity(&mut self, view: &UiView, delta: i32) -> bool {
        if !self.state.is_selector() {
            return false;
        }
        self.sel_ensure(view);
        let Some(src) = self.cursor_source() else {
            return false;
        };
        let count = match self.state {
            UiState::Pickup => view.ground_rows.get(src).map(|r| r.count),
            _ => view.carried_rows.get(src).map(|r| r.count),
        }
        .unwrap_or(1)
        .max(1) as i32;
        let cur = self.sel_quantity(src) as i32;
        let next = (cur + delta).clamp(1, count);
        if next == cur {
            return false;
        }
        if next == 1 {
            self.sel_qty.remove(&src);
        } else {
            self.sel_qty.insert(src, next as usize);
            self.marked.insert(src);
        }
        true
    }

    /// PIC-04 mark-all (CDDA's `,` SELECT_ALL, missing in
    /// the sim until slice 5): mark every visible item row
    /// of the current display model. Both styles — it is a
    /// Classic capability the sim lacked. Returns true
    /// when the mark set changed.
    pub fn mark_all_visible(&mut self, view: &UiView) -> bool {
        if !self.state.is_selector() {
            return false;
        }
        self.sel_ensure(view);
        let mut changed = false;
        for row in &self.sel_rows {
            if let SelRow::Item(src) = row {
                changed |= self.marked.insert(*src);
            }
        }
        changed
    }

    /// Toggle a Modern selector section collapsed/expanded
    /// (the inventory heading-button shape, slice 5 for
    /// Pickup / Drop / DropAdjacent / VerbSelect). Inert
    /// in Classic and during an active search filter.
    pub fn toggle_selector_section(&mut self, category: &str) -> bool {
        if !matches!(
            self.state,
            UiState::Pickup | UiState::Drop | UiState::DropAdjacent | UiState::VerbSelect
        ) || !self.modern_selectors()
        {
            return false;
        }
        if !self.sel_effective_filter().is_empty() {
            return false;
        }
        self.inv_cursor_restore = self.cursor_source();
        let key = format!("{}:{}", self.state.name(), category.to_ascii_lowercase());
        if !self.sel_collapsed.remove(&key) {
            self.sel_collapsed.insert(key);
        }
        self.sel_cache_key = None;
        true
    }

    pub fn selector_section_collapsed(&self, category: &str) -> bool {
        self.sel_collapsed.contains(&format!(
            "{}:{}",
            self.state.name(),
            category.to_ascii_lowercase()
        ))
    }

    /// Mark/unmark/toggle the stack with SOURCE index `idx`.
    /// Returns true when the mark actually changed (a frame
    /// must publish).
    fn set_mark(&mut self, idx: usize, value: Option<bool>) -> bool {
        let next = value.unwrap_or(!self.marked.contains(&idx));
        if next == self.marked.contains(&idx) {
            return false;
        }
        if next {
            self.marked.insert(idx);
        } else {
            self.marked.remove(&idx);
        }
        true
    }

    /// The source index under the cursor (selector states).
    pub fn cursor_source(&self) -> Option<usize> {
        self.sel_rows
            .iter()
            .filter_map(|r| match r {
                SelRow::Item(i) => Some(*i),
                SelRow::Heading { .. } => None,
            })
            .nth(self.cursor)
    }

    /// Whether item kind `item_id` is a session favorite
    /// (slice 2).
    pub fn item_is_favorite(&self, item_id: &str) -> bool {
        self.item_favorites.contains(item_id)
    }

    /// Toggle the cursor stack's favorite (`*`, CDDA
    /// INVENTORY TOGGLE_FAVORITE — inventory_selector
    /// registers it for its columns, so Drop/DropAdjacent
    /// share it; Pickup/VerbSelect are bounded out,
    /// declared). The cursor follows its stack to the
    /// pinned position. No turn.
    fn inv_toggle_favorite(&mut self, view: &UiView) -> bool {
        if !matches!(
            self.state,
            UiState::Inventory | UiState::Drop | UiState::DropAdjacent
        ) {
            return false;
        }
        self.sel_ensure(view);
        let Some(src) = self.cursor_source() else {
            return false;
        };
        let Some(row) = view.carried_rows.get(src) else {
            return false;
        };
        if row.item_id.is_empty() {
            return false;
        }
        let id = row.item_id.clone();
        if !self.item_favorites.remove(&id) {
            self.item_favorites.insert(id);
        }
        self.inv_cursor_restore = Some(src);
        self.sel_cache_key = None;
        self.sel_ensure(view);
        true
    }

    /// The effective selector filter: the edit buffer while
    /// filter entry is open (the list filters live on it,
    /// crafting-style), else the committed filter.
    fn sel_effective_filter(&self) -> &str {
        self.sel_edit.as_deref().unwrap_or(&self.sel_filter)
    }

    /// Slice 2: the effective search text (edit buffer
    /// while typing, else the committed filter) — the
    /// Modern search box renders exactly this.
    pub fn sel_filter_text(&self) -> &str {
        self.sel_effective_filter()
    }

    /// Slice 2: whether search/filter entry is open.
    pub fn sel_editing(&self) -> bool {
        self.sel_edit.is_some()
    }

    /// Slice 2: the Modern inventory's active tab index
    /// (into `INVENTORY_TABS`).
    pub fn inventory_tab(&self) -> usize {
        self.inv_tab
    }

    /// Slice 2: select a Modern inventory tab. The display
    /// model rebuilds on the next `sel_ensure` (the tab is
    /// in its cache key); the cursor resets to the first
    /// row of the new tab, as a tab switch re-presents the
    /// list. No turn, no world change — view state only.
    pub fn set_inventory_tab(&mut self, tab: usize) {
        if tab < INVENTORY_TABS.len() && tab != self.inv_tab {
            self.inv_tab = tab;
            self.cursor = 0;
            self.sel_top = 0;
            self.sel_cache_key = None;
        }
    }

    /// Whether the Modern inventory section for `category`
    /// is collapsed (session state; the search override is
    /// a display-model concern — see `SelRow::Heading`).
    pub fn inventory_section_collapsed(&self, category: &str) -> bool {
        self.inv_collapsed
            .contains(&category.to_ascii_lowercase())
    }

    /// Toggle a Modern inventory category section
    /// collapsed/expanded (Joey, 2026-12-08: the clickable
    /// [-]/[+] heading button). Modern Inventory only —
    /// Classic's display model never collapses — and inert
    /// while a `/` filter is active, because search
    /// overrides collapse (matches always show; collapse
    /// resumes when the filter clears, so a toggle then
    /// would flip state the user cannot see). No turn, no
    /// world change — view state only. Returns true when
    /// the state changed; the display model rebuilds on
    /// the next `sel_ensure`.
    pub fn toggle_inventory_section(&mut self, category: &str) -> bool {
        if self.state != UiState::Inventory
            || self.effective_menu_style(MenuId::Inventory) != MenuStyle::Modern
        {
            return false;
        }
        if !self.sel_effective_filter().is_empty() {
            return false;
        }
        self.inv_cursor_restore = self.cursor_source();
        let key = category.to_ascii_lowercase();
        if !self.inv_collapsed.remove(&key) {
            self.inv_collapsed.insert(key);
        }
        self.sel_cache_key = None;
        true
    }

    /// Match count before collapse hides rows (see
    /// `sel_match_count`). Call `sel_ensure` first.
    pub fn sel_match_count(&self) -> usize {
        self.sel_match_count
    }

    /// Slice 2: the selector display model (headings +
    /// item source indices) for renderers outside the grid
    /// (the Blitz inventory document). Call `sel_ensure`
    /// first, as the grid render does.
    pub fn sel_display_rows(&self) -> &[SelRow] {
        &self.sel_rows
    }

    /// (Re)build the inventory-family display model
    /// (`sel_rows`) when its key changed: the state's source
    /// rows (carried for Inventory/Drop/DropAdjacent, the
    /// player's-tile stacks for Pickup), filtered by the
    /// active filter (case-insensitive name substring), then
    /// grouped by category — groups in the category table's
    /// sort_rank order, source order within a group (CDDA's
    /// inventory_selector grouping). Called by every entry
    /// point that reads the model (keys, click, wheel,
    /// render, world confirm); a no-op outside the family
    /// and when the key is unchanged.
    pub fn sel_ensure(&mut self, view: &UiView) {
        if !self.state.is_selector_family() {
            return;
        }
        let src: &[UiItemRow] = match self.state {
            UiState::Pickup => &view.ground_rows,
            // Lane M2: the verb selector's rows are the
            // world's eligibility-filtered set, not the
            // whole carried list.
            UiState::VerbSelect => &view.verb_rows,
            _ => &view.carried_rows,
        };
        // Fingerprint the source rows (names, counts,
        // categories, measures) so a world change rebuilds.
        let mut fp: u64 = 0xcbf29ce484222325;
        for r in src {
            for b in r.name.bytes().chain([0]) {
                fp = (fp ^ b as u64).wrapping_mul(0x100000001b3);
            }
            fp = (fp ^ r.count as u64).wrapping_mul(0x100000001b3);
            for b in r.category.bytes().chain([0]) {
                fp = (fp ^ b as u64).wrapping_mul(0x100000001b3);
            }
            fp = (fp ^ r.weight_g).wrapping_mul(0x100000001b3);
            fp = (fp ^ r.volume_ml).wrapping_mul(0x100000001b3);
        }
        let verb_disc = if self.state == UiState::VerbSelect {
            self.verb.disc()
        } else {
            0
        };
        // Slice 2: the Modern inventory tab filters the
        // display model itself (so cursor, Enter, verbs and
        // both renderers agree). Classic and every other
        // selector carry tab 0 (All) in the key and never
        // filter by it.
        let modern_inv = self.state == UiState::Inventory
            && self.effective_menu_style(MenuId::Inventory) == MenuStyle::Modern;
        let tab = if modern_inv { self.inv_tab } else { 0 };
        // Collapsible sections filter the display model
        // itself, like the tab — but only in Modern
        // Inventory with no active `/` filter: search
        // overrides collapse (a hidden match defeats
        // search), and collapse resumes when it clears.
        // The fingerprint is 0 whenever collapse cannot
        // apply, so Classic/filtered models never rebuild
        // for a toggle they do not show.
        // Slice 5: Modern selectors collapse too (their own
        // session set, keyed by state+category).
        let modern_sel = matches!(
            self.state,
            UiState::Pickup | UiState::Drop | UiState::DropAdjacent | UiState::VerbSelect
        ) && self.modern_selectors();
        let collapse_active =
            (modern_inv || modern_sel) && self.sel_effective_filter().is_empty();
        let collapsed_fp: u64 = if collapse_active {
            let mut cats: Vec<&String> = if modern_inv {
                self.inv_collapsed.iter().collect()
            } else {
                self.sel_collapsed.iter().collect()
            };
            cats.sort();
            let mut h: u64 = 0xcbf29ce484222325;
            for cat in cats {
                for b in cat.bytes().chain([0]) {
                    h = (h ^ b as u64).wrapping_mul(0x100000001b3);
                }
            }
            h
        } else {
            0
        };
        // Slice 2 favorites pin (Classic selector family
        // only; Modern presentation not approved yet —
        // interim): fingerprint so a toggle rebuilds.
        let pin_active = !modern_inv && !modern_sel;
        let fav_fp: u64 = if pin_active {
            let mut ids: Vec<&String> = self.item_favorites.iter().collect();
            ids.sort();
            let mut h: u64 = 0xcbf29ce484222325;
            for id in ids {
                for b in id.bytes().chain([0]) {
                    h = (h ^ b as u64).wrapping_mul(0x100000001b3);
                }
            }
            h
        } else {
            0
        };
        let key = (
            self.state,
            verb_disc,
            self.sel_effective_filter().to_string(),
            fp,
            tab,
            collapsed_fp,
            fav_fp,
        );
        if self.sel_cache_key.as_ref() == Some(&key) {
            return;
        }
        self.sel_cache_key = Some(key);
        let filter = self.sel_effective_filter().to_lowercase();
        let mut idx: Vec<usize> = (0..src.len())
            .filter(|&i| filter.is_empty() || src[i].name.to_lowercase().contains(&filter))
            .filter(|&i| {
                tab == 0 || inventory_tab_for_category(&src[i].category) == tab
            })
            .collect();
        let rank_of = |cat: &str| {
            // The empty category is the ungrouped lead group
            // (Lane M2: the Wield selector's "Nothing" row):
            // it sorts before every real category and draws
            // no heading.
            if cat.is_empty() {
                return i32::MIN;
            }
            view.item_categories
                .iter()
                .find(|(id, _, _)| id == cat)
                .map(|c| c.2)
                .unwrap_or(i32::MAX)
        };
        // Stable sort by category rank: source order survives
        // within a group. Slice 2: favorites pin first
        // within their category group in Classic (bounded
        // form of CDDA inventory_column::sort_compare,
        // which puts favorites first in the column;
        // inventory_ui.cpp). Modern order is unchanged
        // until its presentation is approved (interim).
        if pin_active && !self.item_favorites.is_empty() {
            idx.sort_by_key(|&i| {
                (
                    rank_of(&src[i].category),
                    !self.item_favorites.contains(&src[i].item_id),
                )
            });
        } else {
            idx.sort_by_key(|&i| rank_of(&src[i].category));
        }
        // Matches before collapse hides rows — the search
        // box's count, stable across collapse/expand.
        self.sel_match_count = idx.len();
        let mut section_counts: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::new();
        for &i in &idx {
            *section_counts.entry(src[i].category.as_str()).or_insert(0) += 1;
        }
        let is_collapsed = |cat: &str| {
            collapse_active
                && if modern_inv {
                    self.inv_collapsed.contains(&cat.to_ascii_lowercase())
                } else {
                    self.selector_section_collapsed(cat)
                }
        };
        let mut rows: Vec<SelRow> = Vec::new();
        let mut current: Option<&str> = None;
        for i in idx {
            let cat = src[i].category.as_str();
            if current != Some(cat) {
                if !cat.is_empty() {
                    let name = view
                        .item_categories
                        .iter()
                        .find(|(id, _, _)| id == cat)
                        .map(|c| c.1.clone())
                        .unwrap_or_else(|| cat.to_string());
                    rows.push(SelRow::Heading {
                        name,
                        category: cat.to_string(),
                        collapsed: is_collapsed(cat),
                        count: section_counts.get(cat).copied().unwrap_or(0),
                    });
                }
                current = Some(cat);
            }
            if !is_collapsed(cat) {
                rows.push(SelRow::Item(i));
            }
        }
        self.sel_rows = rows;
        // A section toggle captured the cursor item: follow
        // it if it is still visible. If its own section
        // collapsed it is absent, the numeric cursor
        // stands, and the clamp below lands it on the next
        // visible row (or the last one, at the list's end)
        // — never on a hidden row, which is not in the
        // model at all.
        if let Some(src_idx) = self.inv_cursor_restore.take() {
            let mut ordinal = 0usize;
            for row in &self.sel_rows {
                if let SelRow::Item(i) = row {
                    if *i == src_idx {
                        self.cursor = ordinal;
                        break;
                    }
                    ordinal += 1;
                }
            }
        }
        let items = self.sel_item_count();
        if items == 0 {
            self.cursor = 0;
        } else if self.cursor >= items {
            self.cursor = items - 1;
        }
        if self.sel_top > self.cursor {
            self.sel_top = self.cursor;
        }
    }

    /// Item-row count of the current display model (the
    /// cursor's range; headings excluded; slice 2: also
    /// the Modern search box's match count).
    pub fn sel_item_count(&self) -> usize {
        self.sel_rows
            .iter()
            .filter(|r| matches!(r, SelRow::Item(_)))
            .count()
    }

    /// Parity P3: the inventory-family window rect in grid
    /// cells — (top, left, bottom, right), borders inclusive.
    /// CDDA's inventory_selector windows are sized from the
    /// terminal; the P0 harness measured them on the 142×45
    /// grid (inventory rows 10..34 cols 10..130; pickup rows
    /// 10..34 full width; multidrop rows 8..36 full width),
    /// so the rects are those fractions of the grid and hit
    /// the goldens exactly at 142×45.
    fn sel_window(&self, layout: &Layout) -> (usize, usize, usize, usize) {
        let (rows, cols) = (layout.rows, layout.cols);
        match self.state {
            // Lane M2: the verb selector and the item-action
            // menu's underlying inventory use the inventory
            // window (CDDA's verb selectors are the same
            // inventory_selector window).
            UiState::Inventory | UiState::VerbSelect | UiState::ItemAction => {
                (rows * 10 / 45, cols * 10 / 142, rows * 34 / 45, cols * 130 / 142)
            }
            UiState::Pickup => (rows * 10 / 45, 0, rows * 34 / 45, cols - 1),
            // Drop / DropAdjacent (multidrop geometry).
            _ => (rows * 8 / 45, 0, rows * 36 / 45, cols - 1),
        }
    }

    /// The list area of the current family window in grid
    /// rows: (first list row, last list row). The six rows
    /// above the list carry the title, hint/subtitle lines,
    /// the three-line capacity header, the divider, and the
    /// section-heading row (see the renderers); the bottom
    /// border row carries the footer.
    fn sel_list_area(&self, win: (usize, usize, usize, usize)) -> (usize, usize) {
        (win.0 + 6, win.2.saturating_sub(1))
    }

    /// Keep the cursor's display line inside the visible
    /// page (renderer + click share the scroll state).
    fn sel_fit(&mut self, page: usize) {
        if page == 0 || self.sel_rows.is_empty() {
            return;
        }
        let mut cursor_line = 0usize;
        let mut ordinal = 0usize;
        for (line, row) in self.sel_rows.iter().enumerate() {
            if matches!(row, SelRow::Item(_)) {
                if ordinal == self.cursor {
                    cursor_line = line;
                    break;
                }
                ordinal += 1;
            }
        }
        if cursor_line < self.sel_top {
            self.sel_top = cursor_line;
        }
        if cursor_line >= self.sel_top + page {
            self.sel_top = cursor_line + 1 - page;
        }
        let max_top = self.sel_rows.len().saturating_sub(page);
        if self.sel_top > max_top {
            self.sel_top = max_top;
        }
    }

    /// Parity P3 click hit-test for the inventory family:
    /// the SAME display lines the renderer draws (window
    /// rect + list area + scroll offset). A click on an item
    /// line selects it; headings and the header/footer rows
    /// select nothing. Clicking only ever selects.
    fn apply_sel_click(&mut self, x: i32, y: i32) -> bool {
        let layout = self.layout();
        let win = self.sel_window(&layout);
        let col = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
        let row = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
        if col < win.1 || col > win.3 || row < win.0 || row > win.2 {
            return false;
        }
        let (lt, lb) = self.sel_list_area(win);
        if row < lt || row > lb {
            return false;
        }
        let line_idx = self.sel_top + (row - lt);
        match self.sel_rows.get(line_idx) {
            // Modern Inventory heading click toggles the
            // section (the grid mirror of the Blitz [-]/[+]
            // button). Classic and the other selectors keep
            // headings as furniture that selects nothing.
            Some(SelRow::Heading { category, .. })
                if self.state == UiState::Inventory
                    && self.effective_menu_style(MenuId::Inventory)
                        == MenuStyle::Modern =>
            {
                let category = category.clone();
                self.toggle_inventory_section(&category)
            }
            // Slice 5: Modern selector headings toggle too.
            Some(SelRow::Heading { category, .. })
                if self.state.is_selector() || self.state == UiState::VerbSelect =>
            {
                if !self.modern_selectors() {
                    return false;
                }
                let category = category.clone();
                self.toggle_selector_section(&category)
            }
            Some(SelRow::Item(src)) => {
                let src = *src;
                let ordinal = self.sel_rows[..=line_idx]
                    .iter()
                    .filter(|r| matches!(r, SelRow::Item(_)))
                    .count()
                    - 1;
                // Slice 5 mouse-first: clicking a Modern
                // selector row selects AND toggles its mark
                // (mockup 06's checkboxes). Classic clicks
                // only select, as before.
                if self.state.is_selector() && self.modern_selectors() {
                    self.cursor = ordinal;
                    self.set_mark(src, None);
                    return true;
                }
                if ordinal == self.cursor {
                    false
                } else {
                    self.cursor = ordinal;
                    true
                }
            }
            _ => false,
        }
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

    /// Drop the cached crafting list (slice 3: after a
    /// craft executes, the next publish rebuilds against
    /// the new inventory even if the fingerprint happens
    /// to collide).
    pub fn invalidate_craft_cache(&mut self) {
        self.craft_cache = None;
    }

    fn list_len(&self, _view: &UiView) -> usize {
        match self.state {
            // Parity P3: the inventory family's cursor range
            // is the display model's item rows (callers run
            // `sel_ensure` first).
            UiState::Inventory | UiState::Pickup | UiState::Drop | UiState::DropAdjacent => {
                self.sel_item_count()
            }
            // Lane M2: the verb selector shares the display
            // model; the item-action menu and wait picker
            // cursor over their world-built entry lists.
            UiState::VerbSelect => self.sel_item_count(),
            UiState::ItemAction => _view.action_entries.len(),
            UiState::WaitMenu => _view.wait_entries.len(),
            UiState::Crafting => self.craft_list_len(),
            UiState::Help => self.help_rows().len(),
            UiState::CompareSelect => _view.carried_rows.len(),
            UiState::RelatedRecipes => self.related_rows.len(),
            UiState::RepairSelect => _view.repair_rows.len(),
            UiState::AdvancedInventory => {
                self.adv_display_rows(_view, self.adv_focus).len()
            }
            UiState::ListItems => self.list_display_entries(_view).len(),
            UiState::ActionMenu => self.action_menu_rows().len(),
            UiState::Missions => self.mission_rows(_view).len(),
            UiState::Factions => {
                if self.faction_tab == 2 {
                    _view.factions.len()
                } else {
                    0
                }
            }
            UiState::Bionics => self.bionic_display_rows(_view).len(),
            UiState::Mutations => self.mutation_display_rows(_view).len(),
            UiState::BodyStatus => _view.part_rows.len(),
            UiState::SortArmor => self.sort_display_rows(_view).len(),
            UiState::Construction => self.construction_display_rows(_view).len(),
            UiState::Zones => self.zone_display_rows(_view).len(),
            UiState::AutoPickup
            | UiState::Safemode
            | UiState::AutoNotes
            | UiState::Distraction
            | UiState::Colors => self.mgr_len(_view),
            UiState::Palette => self.palette_entries().len(),
            UiState::ContextMenu => self.context_entries.len(),
            UiState::MainMenu => MENU_TABS.len(),
            _ => 0,
        }
    }

    /// The message-log dialog's width in cells (Lane P6):
    /// messages.cpp sizes the dialog to the width between
    /// the side panels — the terrain rect's right edge is
    /// the sidebar's first column, so the dialog spans
    /// `sidebar_col` cells from column 0. (CDDA's is 3 cells
    /// wider at 142 cols; that delta is the sidebar width
    /// itself, P2's S-table territory.)
    fn log_width(&self) -> usize {
        self.layout().sidebar_col.max(20)
    }

    /// The message-log dialog's visible line count: full
    /// height minus the two border rows (the footer prints
    /// ON the bottom border, as in messages.cpp).
    fn log_page_rows(&self) -> usize {
        self.layout().rows.saturating_sub(2).max(1)
    }

    /// CDDA's message filter predicate (dialog::do_filter):
    /// split the filter at its first ':' — a parseable
    /// message-type prefix restricts the class (an
    /// unparseable one still leaves the text after the
    /// colon as the filter text); the text matches as a
    /// case-insensitive substring of the counted line.
    fn log_filter_match(m: &UiMessage, filter: &str) -> bool {
        if filter.is_empty() {
            return true;
        }
        let mut text_part = filter;
        if let Some(colon) = filter.find(':') {
            if let Some(class) = MsgClass::from_filter_name(&filter[..colon]) {
                if m.class != class {
                    return false;
                }
            }
            text_part = &filter[colon + 1..];
        }
        if text_part.is_empty() {
            return true;
        }
        m.with_count()
            .to_lowercase()
            .contains(&text_part.to_lowercase())
    }

    /// The dialog's display lines under the active filter:
    /// each message folded at the message column width,
    /// with CDDA's timestamp column and same-time bracket
    /// grouping (messages.cpp's print loop: ┌ opens a group
    /// of equal timestamps, │ continues it, └ closes it).
    /// DEVIATION (named): the timestamp is the game
    /// time-of-day ("8:01:03AM", calendar's canonical
    /// stamp, the same one CDDA's own sidebar uses) where
    /// the dialog prints a clipped relative duration
    /// ("12 seconds") — the parity gate pins a coloned
    /// timestamp on the message row.
    fn log_display_lines(&self, view: &UiView) -> Vec<LogLine> {
        let msg_width = self.log_width().saturating_sub(14).max(8);
        // Fold every filtered message, keeping its stamp
        // alongside for the grouping pass.
        let mut flat: Vec<(String, Vec<(char, [u8; 4])>)> = Vec::new();
        for m in view
            .messages
            .iter()
            .filter(|m| Self::log_filter_match(m, &self.log_filter))
        {
            let color = m.class.color();
            let cells: Vec<(char, [u8; 4])> =
                m.with_count().chars().map(|c| (c, color)).collect();
            for part in fold_cells(&cells, msg_width) {
                flat.push((m.time.clone(), part));
            }
        }
        // Grouping (messages.cpp's print loop, new_bottom):
        // a maximal run of equal stamps prints its time on
        // the run's LAST line; the lines above carry the
        // bracket spine — a corner on the first line, │
        // between.
        let mut lines: Vec<LogLine> = flat
            .iter()
            .map(|(_, cells)| LogLine {
                time: None,
                bracket: ' ',
                cells: cells.clone(),
            })
            .collect();
        let mut a = 0;
        while a < flat.len() {
            let mut b = a + 1;
            while b < flat.len() && flat[b].0 == flat[a].0 {
                b += 1;
            }
            lines[b - 1].time = Some(flat[a].0.clone());
            if b - a > 1 {
                lines[a].bracket = '┌';
                for line in lines.iter_mut().take(b - 1).skip(a + 1) {
                    line.bracket = '│';
                }
            }
            a = b;
        }
        lines
    }

    /// Scroll the MessageLog by `delta` lines (positive =
    /// toward OLDER lines, the scroll-up direction). Clamps
    /// at both ends; returns true when the offset moved.
    fn scroll_log(&mut self, view: &UiView, delta: i32) -> bool {
        let page = self.log_page_rows();
        let max_up = self.log_display_lines(view).len().saturating_sub(page);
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
        // Classic-menus slice 1 states: own key sets,
        // Classic in both styles (interim Modern rule).
        if self.state == UiState::Help {
            return self.apply_help_key(key_code);
        }
        if self.state == UiState::ListItems {
            return self.apply_list_key(key_code, view);
        }
        if self.state == UiState::ActionMenu {
            return self.apply_actions_key(key_code);
        }
        // Classic-menus slice 2 states: own key sets,
        // Classic in both styles (interim Modern rule).
        if self.state == UiState::CompareSelect {
            return self.apply_compare_select_key(key_code, view);
        }
        if self.state == UiState::Compare {
            return self.apply_compare_key(key_code);
        }
        if self.state == UiState::RelatedRecipes {
            return self.apply_related_key(key_code, view);
        }
        if self.state == UiState::RepairSelect {
            return self.apply_repair_key(key_code, view);
        }
        if self.state == UiState::AdvancedInventory {
            return self.apply_adv_key(key_code, view);
        }
        if self.state == UiState::Overmap {
            // World-mutating keys are intercepted in
            // rules.rs before this; a bare Ui applies the
            // view half and drops the action.
            return self.apply_overmap_key(key_code, view).0;
        }
        if self.state == UiState::Missions {
            return self.apply_missions_key(key_code, view).0;
        }
        if self.state == UiState::Factions {
            return self.apply_factions_key(key_code, view);
        }
        if self.state == UiState::Diary {
            return self.apply_diary_key(key_code, view).0;
        }
        if self.state == UiState::Scores {
            return self.apply_scores_key(key_code, view);
        }
        // Slice 6 states: world-mutating keys dispatch
        // centrally in rules.rs; a bare Ui applies the
        // view half and drops the action (overmap shape).
        if self.state == UiState::Bionics {
            return self.apply_bionics_key(key_code, view).0;
        }
        if self.state == UiState::Mutations {
            return self.apply_mutations_key(key_code, view).0;
        }
        if self.state == UiState::Medical {
            return self.apply_medical_key(key_code, view);
        }
        if self.state == UiState::BodyStatus {
            return self.apply_body_key(key_code, view);
        }
        if self.state == UiState::SortArmor {
            return self.apply_sort_armor_key(key_code, view).0;
        }
        // Crafting has its own key set too (Parity P4: tabs,
        // subtabs, filter entry, favourites — CDDA's CRAFTING
        // keybindings context), handled wholesale below.
        if self.state == UiState::Crafting {
            return self.apply_craft_key(key_code, view);
        }
        if self.state == UiState::Character {
            return self.apply_character_key(key_code);
        }
        // Command palette (slice 5): letters type the query,
        // arrows move, Enter executes (world-intercepted),
        // Esc returns to the state it opened over.
        if self.state.is_manager() {
            // World-mutating keys dispatch centrally in
            // rules.rs; a bare Ui applies the view half.
            return self.apply_manager_key(key_code, view).0;
        }
        if self.state == UiState::Palette {
            return self.apply_palette_key(key_code);
        }
        // The main menu likewise (Lane P6): tab navigation,
        // not the generic list cursor.
        if self.state == UiState::MainMenu {
            return self.apply_menu_key(key_code, view);
        }
        // The Options screen likewise (slice 1): its own
        // key set — radios + per-menu overrides, Esc back
        // to the MainMenu Settings tab.
        if self.state == UiState::Options {
            return self.apply_options_key(key_code);
        }
        // Look around likewise (Lane P5): CDDA's LOOK
        // context — cursor movement, fast scroll, and the
        // extended-description opener.
        if self.state == UiState::LookAround {
            return self.apply_look_key(key_code, view, look_bounds);
        }
        // The extended description likewise (Lane P5): tab
        // keys + text scroll, closing back into LookAround.
        if self.state == UiState::ExtendedDesc {
            return self.apply_desc_key(key_code, view);
        }
        // The Modern transfer screen (FO4 rework) has its
        // own key set — panels, category cycle, sort,
        // quantity prompt. Enter/R execute (world).
        if self.is_transfer() {
            return self.apply_transfer_key(key_code, view);
        }
        // The item-action menu likewise (Lane M2): cursor +
        // Esc back to Inventory; Enter and the entry hotkeys
        // execute, so the world intercepts them first.
        if self.state == UiState::ItemAction {
            return self.apply_action_key(key_code, view);
        }
        // Targeting likewise (Lane M2): the look cursor's
        // movement keys; Enter confirms (world-intercepted),
        // Esc cancels.
        if self.state == UiState::Targeting {
            return self.apply_target_key(key_code, look_bounds);
        }
        // Parity P3: the inventory family shares one display
        // model — build it before any key reads it, and route
        // filter-entry keystrokes to the edit handler (while
        // the input is open, printable keys edit the filter,
        // including `q` and the movement letters).
        if self.state.is_selector_family() {
            self.sel_ensure(view);
            if self.sel_edit.is_some() {
                return self.apply_sel_edit_key(key_code);
            }
        }
        // Slice 2: Modern Inventory category tabs (mockup
        // 01, capability INV-05). Tab cycles the tab
        // (CDDA NEXT_TAB); `;` cycled too until Joey's
        // 2026-12-09 keyboard rule (CDDA `;` is look /
        // view-category-mode, not tab cycle) — removed.
        // the display model rebuilds through the cache key.
        // Modern-only: Classic's key set is untouched (`;`
        // and Tab stay unhandled there, as before).
        if self.state == UiState::Inventory
            && self.effective_menu_style(MenuId::Inventory) == MenuStyle::Modern
            && key_code == KEY_TAB
        {
            let next = (self.inv_tab + 1) % INVENTORY_TABS.len();
            self.set_inventory_tab(next);
            self.sel_ensure(view);
            return true;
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
                return self.move_cursor(-1, len);
            }
            k if k == KEY_DOWN => {
                return self.move_cursor(1, len);
            }
            k if k == KEY_LEFT => {
                // Selector states (Lane M1): CDDA's PICKUP
                // context binds Left = unmark the selected
                // item, Right = mark it — the arrows mark,
                // they do not move the cursor there.
                return if self.state.is_selector() {
                    match self.cursor_source() {
                        Some(src) => self.set_mark(src, Some(false)),
                        None => false,
                    }
                } else {
                    self.move_cursor(-1, len)
                };
            }
            k if k == KEY_RIGHT => {
                return if self.state.is_selector() {
                    match self.cursor_source() {
                        Some(src) => self.set_mark(src, Some(true)),
                        None => false,
                    }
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
            ' ' if self.state.is_selector() => match self.cursor_source() {
                Some(src) => self.set_mark(src, None),
                None => false,
            },
            // Parity P3: `/` opens the inventory family's
            // filter entry (CDDA's inventory_selector FILTER
            // binding; the footer advertises it).
            '/' if self.state.is_selector_family() => {
                self.sel_edit = Some(self.sel_filter.clone());
                true
            }
            // Slice 5: `,` is CDDA's SELECT_ALL in the
            // PICKUP context (PIC-04, sim-missing until now)
            // — mark every visible stack, both styles.
            ',' if self.state.is_selector() => self.mark_all_visible(view),
            // Slice 5 quantity prompt keys: `+`/`=` raise and
            // `-` lowers the cursor stack's chosen quantity
            // (mockup 06's `[ 3 / 12 ]`). Selector states
            // only; Classic's grid does not display it, the
            // Modern prompt does.
            '+' | '=' if self.state.is_selector() => {
                self.adjust_sel_quantity(view, 1)
            }
            '-' if self.state.is_selector() => {
                self.adjust_sel_quantity(view, -1)
            }
            // Slice 2: `*` toggles the cursor item's
            // favorite (CDDA INVENTORY TOGGLE_FAVORITE).
            // Both styles via the shared handler; the
            // marker/pin are Classic-only (interim).
            '*' if matches!(
                self.state,
                UiState::Inventory | UiState::Drop | UiState::DropAdjacent
            ) =>
            {
                self.inv_toggle_favorite(view)
            }
            // Parity P3: an invlet letter selects its row
            // (CDDA's persistent item hotkeys). The movement
            // aliases are excluded inside `sel_goto_invlet`
            // and fall through to the movement arms below.
            c if self.state.is_selector_family() && self.sel_goto_invlet(c) => true,
            // Cursor keys follow the world keymap settlement
            // (S6): `s`/`d` are smash/drop in MapInput, so the
            // UI drops those movement aliases too — vi-keys
            // (plus `w`/`a`) everywhere. (LookAround's cursor
            // keys live in `apply_look_key` — Lane P5.)
            'j' | 'l' => self.move_cursor(1, len),
            'k' | 'w' | 'h' => self.move_cursor(-1, len),
            _ => false,
        }
    }

    /// Look-around keys (Lane P5): CDDA's LOOK context
    /// (0.I-1 game::look_around) — directions move the
    /// cursor (scaled by FAST_SCROLL_OFFSET = 5 while fast
    /// scroll is on), `f` toggles fast scroll (map K8),
    /// `e` opens the extended description for the cursor
    /// tile, Esc/`q` (QUIT) and Enter (CONFIRM) leave look
    /// mode. Returns true when anything visible changed.
    fn apply_look_key(
        &mut self,
        key_code: i32,
        view: &UiView,
        look_bounds: ([i32; 3], [i32; 3]),
    ) -> bool {
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_ENTER => {
                // CDDA's CONFIRM ends look_around, handing
                // the position to the caller; the sim has no
                // such caller, so it simply closes.
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_UP => return self.move_look_step(0, -1, look_bounds),
            k if k == KEY_DOWN => return self.move_look_step(0, 1, look_bounds),
            k if k == KEY_LEFT => return self.move_look_step(-1, 0, look_bounds),
            k if k == KEY_RIGHT => return self.move_look_step(1, 0, look_bounds),
            k if keypad_dir(k).is_some() => {
                let (dx, dy) = keypad_dir(k).unwrap();
                return self.move_look_step(dx, dy, look_bounds);
            }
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
            'e' => {
                self.open_extended_desc(view);
                true
            }
            'f' => {
                self.look_fast_scroll = !self.look_fast_scroll;
                true
            }
            // Movement keys (Joey, slice-6 follow-up): the
            // gameplay vi set + diagonals, arrows/numpad
            // above, and WASD completed — `w`/`a` were
            // already here, `s`/`d` are free in Look (in
            // Gameplay they stay smash/drop).
            // `s`/`d` south/east removed 2026-12-09: WASD
            // is not CDDA movement (vi/arrows/numpad are).
            // `w`/`a` aliases predate the menu slices.
            'h' | 'a' => self.move_look_step(-1, 0, look_bounds),
            'l' => self.move_look_step(1, 0, look_bounds),
            'k' | 'w' => self.move_look_step(0, -1, look_bounds),
            'j' => self.move_look_step(0, 1, look_bounds),
            'y' => self.move_look_step(-1, -1, look_bounds),
            'u' => self.move_look_step(1, -1, look_bounds),
            'b' => self.move_look_step(-1, 1, look_bounds),
            'n' => self.move_look_step(1, 1, look_bounds),
            _ => false,
        }
    }

    /// Item-action menu keys (Lane M2): cursor movement
    /// over the entry list, Esc/`q` back to Inventory.
    /// Enter and the entries' hotkey chars EXECUTE the verb
    /// — world rules, intercepted by the world before this
    /// handler runs (rules.rs `confirm_action_menu`) — so
    /// they are no-ops here.
    fn apply_action_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let len = view.action_entries.len();
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Inventory;
                return true;
            }
            k if k == KEY_UP => return self.move_action_cursor(-1, len),
            k if k == KEY_DOWN => return self.move_action_cursor(1, len),
            k if k == KEY_PAGE_UP => return self.move_action_cursor(-10, len),
            k if k == KEY_PAGE_DOWN => return self.move_action_cursor(10, len),
            k if k == KEY_ENTER => return false,
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        match ch {
            'q' => {
                self.state = UiState::Inventory;
                true
            }
            'j' | 'l' => self.move_action_cursor(1, len),
            'k' | 'h' => self.move_action_cursor(-1, len),
            _ => false,
        }
    }

    /// Command-palette keys (slice 5): typing edits the
    /// query live (cursor resets to the best match),
    /// Up/Down move, Backspace deletes, Esc/`q`-as-text is
    /// typing (only Esc closes — `q` is a query letter),
    /// Enter executes and is world-intercepted (a no-op
    /// here, the selector-Enter shape).
    fn apply_palette_key(&mut self, key_code: i32) -> bool {
        let len = self.palette_entries().len();
        match key_code {
            k if k == KEY_ESCAPE => {
                self.close_palette();
                return true;
            }
            k if k == KEY_ENTER => return false,
            k if k == KEY_UP => {
                if self.palette_cursor > 0 {
                    self.palette_cursor -= 1;
                    return true;
                }
                return false;
            }
            k if k == KEY_DOWN => {
                if self.palette_cursor + 1 < len {
                    self.palette_cursor += 1;
                    return true;
                }
                return false;
            }
            k if k == KEY_BACKSPACE => {
                if self.palette_query.pop().is_some() {
                    self.palette_cursor = 0;
                    return true;
                }
                return false;
            }
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        if ch.is_control() {
            return false;
        }
        self.palette_query.push(ch);
        self.palette_cursor = 0;
        true
    }

    /// The palette window rect in grid cells (mockup 04:
    /// a centred panel over the world).
    fn palette_window(&self, layout: &Layout) -> (usize, usize, usize, usize) {
        let w = (layout.cols * 55 / 100).clamp(40, layout.cols.saturating_sub(4).max(40));
        let h = (layout.rows * 55 / 100).clamp(12, layout.rows.saturating_sub(4).max(12));
        let left = layout.cols.saturating_sub(w) / 2;
        let top = layout.rows.saturating_sub(h) / 2;
        (top, left, top + h - 1, left + w - 1)
    }

    /// First visible palette entry index (cursor kept in
    /// the window; shared by renderer and click).
    fn palette_top(&self) -> usize {
        let layout = self.layout();
        let (top, _l, bottom, _r) = self.palette_window(&layout);
        let page = bottom.saturating_sub(top + 4).max(1);
        if self.palette_cursor >= page {
            self.palette_cursor + 1 - page
        } else {
            0
        }
    }

    /// Move the item-action menu's cursor (its own cursor —
    /// the inventory cursor underneath is preserved).
    fn move_action_cursor(&mut self, delta: i32, len: usize) -> bool {
        if len == 0 {
            return false;
        }
        let next = (self.action_cursor as i32 + delta).clamp(0, len as i32 - 1) as usize;
        if next == self.action_cursor {
            return false;
        }
        self.action_cursor = next;
        true
    }

    /// Targeting cursor keys (Lane M2 + slice 9): CDDA
    /// TARGET directions are vi + arrows + numpad +
    /// main-row digits (keybindings LEFT/RIGHT/...;
    /// `5` is AIM, `0` CENTER — world-intercepted), and
    /// QUIT is Esc/`q`/`Q`/Space. `a` is AIMED_SHOT and
    /// `w` is unbound here (the WASD aliases are gone
    /// from Targeting; Look keeps its own set). Every
    /// executing TARGET key (aim family, cycle, toggles,
    /// `o`/`s`/`F`, FIRE `f`/Enter) is world-intercepted
    /// in rules.rs before this handler.
    fn apply_target_key(&mut self, key_code: i32, look_bounds: ([i32; 3], [i32; 3])) -> bool {
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_ENTER => return false,
            k if k == KEY_UP => return self.move_look(0, -1, look_bounds),
            k if k == KEY_DOWN => return self.move_look(0, 1, look_bounds),
            k if k == KEY_LEFT => return self.move_look(-1, 0, look_bounds),
            k if k == KEY_RIGHT => return self.move_look(1, 0, look_bounds),
            k if keypad_dir(k).is_some() => {
                let (dx, dy) = keypad_dir(k).unwrap();
                return self.move_look(dx, dy, look_bounds);
            }
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        match ch {
            'q' | 'Q' | ' ' => {
                self.state = UiState::Gameplay;
                true
            }
            // CDDA TARGET directions: vi keys and the
            // numpad-layout digits (`5` AIM and `0`
            // CENTER are world-intercepted).
            'h' | '4' => self.move_look(-1, 0, look_bounds),
            'l' | '6' => self.move_look(1, 0, look_bounds),
            'k' | '8' => self.move_look(0, -1, look_bounds),
            'j' | '2' => self.move_look(0, 1, look_bounds),
            'y' | '7' => self.move_look(-1, -1, look_bounds),
            'u' | '9' => self.move_look(1, -1, look_bounds),
            'b' | '1' => self.move_look(-1, 1, look_bounds),
            'n' | '3' => self.move_look(1, 1, look_bounds),
            _ => false,
        }
    }

    /// One look-cursor step, scaled by fast scroll (CDDA
    /// multiplies the direction vector by the offset on
    /// each axis).
    fn move_look_step(&mut self, dx: i32, dy: i32, bounds: ([i32; 3], [i32; 3])) -> bool {
        /// FAST_SCROLL_OFFSET, the option's default (0.I-1
        /// options.cpp).
        const FAST_SCROLL_OFFSET: i32 = 5;
        let step = if self.look_fast_scroll {
            FAST_SCROLL_OFFSET
        } else {
            1
        };
        self.move_look(dx * step, dy * step, bounds)
    }

    /// The extended description's visible line count: the
    /// full grid minus the tab-bar row.
    fn desc_page_rows(&self) -> usize {
        self.layout().rows.saturating_sub(1).max(1)
    }

    /// The extended description's display lines for the
    /// selected tab: the tab's text folded at the page
    /// width, `--` entries becoming full-width rules (the
    /// ImGui separators in CDDA's text list); an empty tab
    /// text shows CDDA's own fallback sentence.
    fn desc_display_lines(&self, view: &UiView) -> Vec<String> {
        let width = self.layout().cols.max(8);
        let raw = self.desc_tab.lines(&view.look_desc);
        if raw.is_empty() {
            return vec![self.desc_tab.empty_text().to_string()];
        }
        let mut out = Vec::new();
        for line in raw {
            if line == "--" {
                out.push("─".repeat(width));
            } else if line.is_empty() {
                out.push(String::new());
            } else {
                let cells: Vec<(char, [u8; 4])> =
                    line.chars().map(|c| (c, COL_FG)).collect();
                for part in fold_cells(&cells, width) {
                    out.push(part.iter().map(|(c, _)| c).collect());
                }
            }
        }
        out
    }

    /// Scroll the extended description by `delta` display
    /// lines (positive = down). Top-anchored (the M1
    /// scrollable-text pattern, as the menu text panes);
    /// clamps at both ends; returns true when it moved.
    fn scroll_desc(&mut self, view: &UiView, delta: i32) -> bool {
        let max = self
            .desc_display_lines(view)
            .len()
            .saturating_sub(self.desc_page_rows());
        let next = (self.desc_scroll as i32 + delta).clamp(0, max as i32) as usize;
        if next == self.desc_scroll {
            return false;
        }
        self.desc_scroll = next;
        true
    }

    /// Extended-description keys (Lane P5): CDDA's
    /// EXTENDED_DESCRIPTION context — `c`/`f`/`t`/`v` jump
    /// to a tab, Tab cycles (NEXT_TAB), Esc/`q` (QUIT) and
    /// Enter (CONFIRM) close back into LookAround. Text
    /// scroll follows the M1 scrollable-text pattern
    /// (arrows/vi-keys/PgUp/PgDn/`g`/`G`, wheel in
    /// `apply_wheel`); CDDA's window scrolls by wheel, the
    /// keys are the sim's text convention.
    fn apply_desc_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let page = self.desc_page_rows() as i32;
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::LookAround;
                return true;
            }
            k if k == KEY_ENTER => {
                self.state = UiState::LookAround;
                return true;
            }
            k if k == KEY_TAB => {
                self.desc_tab = self.desc_tab.next();
                self.desc_scroll = 0;
                return true;
            }
            k if k == KEY_UP => return self.scroll_desc(view, -1),
            k if k == KEY_DOWN => return self.scroll_desc(view, 1),
            k if k == KEY_PAGE_UP => return self.scroll_desc(view, -page),
            k if k == KEY_PAGE_DOWN => return self.scroll_desc(view, page),
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        match ch {
            'q' => {
                self.state = UiState::LookAround;
                true
            }
            'c' | 'f' | 't' | 'v' => {
                let tab = DescTab::ALL
                    .iter()
                    .copied()
                    .find(|t| t.key() == ch)
                    .expect("tab key");
                if tab == self.desc_tab {
                    false
                } else {
                    self.desc_tab = tab;
                    self.desc_scroll = 0;
                    true
                }
            }
            'k' | 'w' => self.scroll_desc(view, -1),
            'j' => self.scroll_desc(view, 1),
            'g' => {
                if self.desc_scroll == 0 {
                    false
                } else {
                    self.desc_scroll = 0;
                    true
                }
            }
            'G' => {
                let max = self
                    .desc_display_lines(view)
                    .len()
                    .saturating_sub(self.desc_page_rows());
                if self.desc_scroll == max {
                    false
                } else {
                    self.desc_scroll = max;
                    true
                }
            }
            _ => false,
        }
    }

    /// Inventory-family filter-entry keys (Parity P3):
    /// while the `/` input is open, printable keys edit the
    /// filter text (the list filters live on the buffer),
    /// Enter commits it, Esc cancels back to the committed
    /// filter (string_input_popup semantics, as the log's
    /// filter). Returns true when anything visible changed.
    fn apply_sel_edit_key(&mut self, key_code: i32) -> bool {
        match key_code {
            k if k == KEY_ENTER => {
                self.sel_filter = self.sel_edit.take().unwrap_or_default();
                self.sel_cache_key = None;
                self.cursor = 0;
                self.sel_top = 0;
                true
            }
            k if k == KEY_ESCAPE => {
                self.sel_edit = None;
                self.sel_cache_key = None;
                true
            }
            k if k == KEY_BACKSPACE => {
                if let Some(edit) = &mut self.sel_edit {
                    edit.pop();
                }
                true
            }
            k if (32..127).contains(&k) => {
                if let (Some(edit), Some(ch)) =
                    (&mut self.sel_edit, char::from_u32(k as u32))
                {
                    edit.push(ch);
                }
                true
            }
            _ => false,
        }
    }

    /// Parity P3: move the cursor to the row whose invlet is
    /// `ch`. Returns false when no row carries that letter,
    /// when the cursor is already there, and for the
    /// movement-alias letters (j/k/w/h/l) — those keep their
    /// cursor meaning in the generic key path (a documented
    /// carve-out: with the S6 alias set live, an invlet on
    /// those letters could never be typed anyway).
    fn sel_goto_invlet(&mut self, ch: char) -> bool {
        if matches!(ch, 'j' | 'k' | 'w' | 'h' | 'l') {
            return false;
        }
        let mut ordinal = 0usize;
        for row in &self.sel_rows {
            if matches!(row, SelRow::Item(_)) {
                if invlet_char(ordinal) == Some(ch) {
                    if ordinal == self.cursor {
                        return false;
                    }
                    self.cursor = ordinal;
                    return true;
                }
                ordinal += 1;
            }
        }
        false
    }

    /// MessageLog keys (Lane M1 scroll set + Lane P6
    /// filter): arrows / vi-keys scroll by a line, PgUp/PgDn
    /// by a page, Home/End jump to the oldest/newest end,
    /// Esc/`q` back out (messages.cpp's dialog registers UP /
    /// DOWN / PAGE_UP / PAGE_DOWN / QUIT in its MESSAGE_LOG
    /// context). `f`, `F`, or `/` opens the filter input
    /// (FILTER), `r`/`R` clears an active filter
    /// (RESET_FILTER); while the input is open, printable
    /// keys edit the filter text, Enter applies it, Esc
    /// cancels (string_input_popup semantics). Returns true
    /// when anything visible changed.
    fn apply_log_key(&mut self, key_code: i32, view: &UiView) -> bool {
        if self.log_filter_edit.is_some() {
            match key_code {
                k if k == KEY_ENTER => {
                    self.log_filter = self.log_filter_edit.take().unwrap_or_default();
                    self.scroll_up = 0;
                    return true;
                }
                k if k == KEY_ESCAPE => {
                    self.log_filter_edit = None;
                    return true;
                }
                k if k == KEY_BACKSPACE => {
                    if let Some(edit) = &mut self.log_filter_edit {
                        edit.pop();
                    }
                    return true;
                }
                k if (32..127).contains(&k) => {
                    if let (Some(edit), Some(ch)) =
                        (&mut self.log_filter_edit, char::from_u32(k as u32))
                    {
                        edit.push(ch);
                    }
                    return true;
                }
                _ => return false,
            }
        }
        let page = self.log_page_rows() as i32;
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
            'f' | 'F' | '/' => {
                self.log_filter_edit = Some(self.log_filter.clone());
                true
            }
            'r' | 'R' => {
                if self.log_filter.is_empty() {
                    false
                } else {
                    self.log_filter.clear();
                    self.scroll_up = 0;
                    true
                }
            }
            'k' | 'w' => self.scroll_log(view, 1),
            'j' => self.scroll_log(view, -1),
            'g' => {
                // Jump to the oldest end (vi convention).
                let max_up = self
                    .log_display_lines(view)
                    .len()
                    .saturating_sub(self.log_page_rows());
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
    /// - Inventory family (`render_inventory` /
    ///   `render_selector`, Parity P3): dispatched to
    ///   `apply_sel_click` — the inset window's list area,
    ///   the same display lines (headings included) and
    ///   scroll offset the renderer uses.
    /// - Crafting (`render_crafting`, Parity P4): dispatched
    ///   to `apply_craft_click` — category tab boxes (label
    ///   row 1), the subtab row (row 3), and list rows from
    ///   `CRAFT_LIST_TOP` in the columns left of the detail
    ///   pane; a click on the detail pane selects nothing.
    /// - MainMenu (`render_menu`, Lane P6): tabs and
    ///   sub-menu rows hit-test against `menu_geom` /
    ///   `menu_sub_box` in `apply_menu_click`.
    /// - MessageLog: no clickable rows (its `list_len` is
    ///   0) — a click changes nothing; the log's mouse
    ///   parity is the wheel (`apply_wheel`).
    /// - ExtendedDesc (Lane P5): the tab bar is clickable
    ///   (CDDA's tab items are), the text is not.
    /// Clicking only ever SELECTS (moves the list cursor);
    /// the menus have no activation semantics, so a click
    /// never confirms anything.
    pub fn apply_click(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        if self.state.is_classic_interim() {
            return self.apply_classic_click(x, y, view);
        }
        // Crafting (Parity P4) has tab/subtab/list geometry
        // of its own, and its tabs must answer even when the
        // current list is empty (e.g. the FAVORITE tab) — so
        // it is dispatched before the empty-list early-out.
        if self.state == UiState::Crafting {
            return self.apply_craft_click(x, y, view);
        }
        if self.state == UiState::Character {
            return self.apply_character_click(x, y, view);
        }
        // Transfer screen (FO4 rework): row clicks transfer
        // (via the pending-request the world executes),
        // category arrows cycle, footer TAKE ALL, prompt
        // buttons adjust/confirm/cancel.
        if self.is_transfer() {
            return self.apply_transfer_click(x, y, view);
        }
        // Contextual dropdown (slice 9): a click on an entry
        // executes it (pending request the world runs); a
        // click anywhere else closes, no turn.
        if self.state == UiState::ContextMenu {
            let layout = self.layout();
            let (x0, y0, w, h) = self.context_window(&layout);
            let cx = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
            let cy = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
            if cx >= x0 && cx < x0 + w && cy >= y0 + 2 && cy < y0 + 2 + self.context_entries.len()
            {
                let idx = cy - (y0 + 2);
                self.cursor = idx;
                self.context_click = Some(idx);
                return true;
            }
            if cx >= x0 && cx < x0 + w && cy >= y0 && cy < y0 + h {
                return false; // header/footer: keep open
            }
            self.state = UiState::Gameplay;
            return true;
        }
        // Command palette (slice 5): a click selects the
        // entry row (execution is Enter / the Blitz row
        // click, world-intercepted).
        if self.state == UiState::Palette {
            let layout = self.layout();
            let (top, left, _bottom, right) = self.palette_window(&layout);
            let col = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
            let row = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
            if col < left || col > right || row < top + 3 {
                return false;
            }
            let idx = self.palette_top() + (row - (top + 3));
            if idx < self.palette_entries().len() && idx != self.palette_cursor {
                self.palette_cursor = idx;
                return true;
            }
            return false;
        }
        // Item-action menu (slice 5): a click selects the
        // verb entry (the menu's own cursor).
        if self.state == UiState::ItemAction {
            let layout = self.layout();
            let win = self.sel_window(&layout);
            let row = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
            let y0 = win.0 + 1;
            if row <= y0 {
                return false;
            }
            let idx = row - y0 - 1;
            if idx < view.action_entries.len() && idx != self.action_cursor {
                self.action_cursor = idx;
                return true;
            }
            return false;
        }
        // Extended description (Lane P5): a click on the
        // tab bar selects that tab (the renderer's spans).
        if self.state == UiState::ExtendedDesc {
            let layout = self.layout();
            let modern = self.modern_remaining();
            let tab_row = if modern { 1 } else { 0 };
            if y < (tab_row * layout.cell_h as usize) as i32
                || y >= ((tab_row + 1) * layout.cell_h as usize) as i32
                || x < 0
            {
                return false;
            }
            let col = (x as usize) / layout.cell_w.max(1) as usize;
            let spans = if modern { desc_tab_spans_modern() } else { desc_tab_spans() };
            for (tab, start, end) in spans {
                if col >= start && col < end {
                    if tab == self.desc_tab {
                        return false;
                    }
                    self.desc_tab = tab;
                    self.desc_scroll = 0;
                    return true;
                }
            }
            return false;
        }
        if self.state == UiState::MainMenu {
            return self.apply_menu_click(x, y, view);
        }
        // Slice 6 Modern grid clicks: footer buttons on
        // look/targeting, wait rows execute, log search/
        // clear/scroll. Classic clicks unchanged (look/
        // targeting/log have no clickable rows there;
        // wait selects via the generic path below).
        if self.modern_remaining() {
            let layout = self.layout();
            let cx = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
            let cy = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
            match self.state {
                UiState::LookAround | UiState::Targeting => {
                    let sb = layout.sidebar_col;
                    if cx < sb + 2 {
                        return false;
                    }
                    let rel = cx - (sb + 2);
                    if self.state == UiState::Targeting {
                        if cy == layout.rows.saturating_sub(3) {
                            self.remaining_click = Some(RemainingClick::ConfirmTarget);
                            return true;
                        }
                        if cy == layout.rows.saturating_sub(2) && self.target_throw.is_none() {
                            // "[Switch ammo] [Mode: ...]"
                            self.remaining_click = Some(if rel < 14 {
                                RemainingClick::SwitchAmmo
                            } else {
                                RemainingClick::SwitchMode
                            });
                            return true;
                        }
                        if cy == layout.rows.saturating_sub(2) {
                            self.state = UiState::Gameplay;
                            return true;
                        }
                        return false;
                    }
                    if cy == layout.rows.saturating_sub(4) {
                        self.remaining_click = Some(RemainingClick::BlindThrow);
                        return true;
                    }
                    if cy == layout.rows.saturating_sub(3) {
                        self.open_extended_desc(view);
                        return true;
                    }
                    if cy == layout.rows.saturating_sub(2) {
                        // "[Fast scroll: off] [Close]"
                        let fs_len = "[Fast scroll: off] ".len();
                        if rel < fs_len {
                            self.look_fast_scroll = !self.look_fast_scroll;
                        } else {
                            self.state = UiState::Gameplay;
                        }
                        return true;
                    }
                    return false;
                }
                UiState::WaitMenu => {
                    let entries = &view.wait_entries;
                    let title_len = if self.wait_sleep { 28 } else { 27 };
                    let w = entries
                        .iter()
                        .map(|e| 4 + e.label.chars().count())
                        .max()
                        .unwrap_or(0)
                        .max(title_len + 4)
                        + 2;
                    let h = entries.len() + 4;
                    let x0 = layout.cols.saturating_sub(w) / 2;
                    let y0 = layout.rows.saturating_sub(h) / 2;
                    if cx >= x0 && cx < x0 + w && cy >= y0 + 2 && cy < y0 + 2 + entries.len() {
                        let idx = cy - (y0 + 2);
                        self.cursor = idx;
                        self.remaining_click = Some(RemainingClick::WaitEntry(idx));
                        return true;
                    }
                    return false;
                }
                UiState::MessageLog => {
                    if cy == 2 {
                        // Search row; [Clear] at its end.
                        let shown = self
                            .log_filter_edit
                            .clone()
                            .unwrap_or_else(|| self.log_filter.clone());
                        let clear_at = 2 + format!(
                            "Search: {shown}   ({} matches)   ",
                            self.log_match_count(view)
                        )
                        .chars()
                        .count();
                        if cx >= clear_at {
                            if self.log_filter.is_empty() && self.log_filter_edit.is_none() {
                                return false;
                            }
                            self.log_filter.clear();
                            self.log_filter_edit = None;
                            self.scroll_up = 0;
                            return true;
                        }
                        self.log_filter_edit = Some(self.log_filter.clone());
                        return true;
                    }
                    if cy == layout.rows.saturating_sub(2) {
                        // "[Scroll up] [Scroll down]"
                        return if cx < 14 {
                            self.scroll_log(view, 1)
                        } else {
                            self.scroll_log(view, -1)
                        };
                    }
                    return false;
                }
                _ => {}
            }
        }
        // The Options screen (slice 1): a click on a
        // radio row selects that style; a click on an
        // override row cycles it forward.
        if self.state == UiState::Options {
            return self.apply_options_click(x, y);
        }
        // Parity P3: the inventory family's inset windows.
        if self.state.is_selector_family() {
            self.sel_ensure(view);
            // Modern Inventory headings stay clickable with
            // every section collapsed (zero visible items);
            // elsewhere an empty list selects nothing.
            let modern_inv = (self.state == UiState::Inventory
                && self.effective_menu_style(MenuId::Inventory) == MenuStyle::Modern)
                || (self.modern_selectors()
                    && (self.state.is_selector()
                        || self.state == UiState::VerbSelect));
            if self.sel_item_count() == 0 && !modern_inv {
                return false;
            }
            // Modern inventory: a click on the detail pane
            // selects nothing (the pane is read-only; the
            // list is the left two-thirds).
            if self.state == UiState::Inventory
                && self.effective_menu_style(MenuId::Inventory) == MenuStyle::Modern
            {
                let layout = self.layout();
                let col = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
                if col >= self.modern_detail_col(&layout) {
                    return false;
                }
            }
            return self.apply_sel_click(x, y);
        }
        let len = self.list_len(view);
        if len == 0 {
            return false;
        }
        let layout = self.layout();
        // (first row, first column, first column NOT in the list)
        let (top_row, left_col, right_col) = match self.state {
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
        // The Options screen (slice 1): the wheel moves
        // the cursor between the radios and override rows.
        if self.state == UiState::Options {
            return self.options_move(delta);
        }
        // Crafting (Parity P4): wheel over the detail pane
        // scrolls the detail text; over the list it moves
        // the cursor, like the other list states.
        if self.state == UiState::Crafting {
            let layout = self.layout();
            let detail_col = if self.craft_modern() {
                self.craft_modern_detail_col(&layout)
            } else {
                CRAFT_DETAIL_COL
            };
            let over_detail =
                x >= (detail_col * layout.cell_w as usize) as i32 && y >= 0;
            if over_detail {
                return self.craft_scroll_detail(delta, view);
            }
            let len = if self.craft_in_batch() {
                50
            } else {
                self.craft_ensure_list(view).len()
            };
            if len == 0 {
                return false;
            }
            let moved = self.move_cursor(delta, len);
            if moved {
                self.craft_detail_scroll = 0;
            }
            return moved;
        }
        // Extended description (Lane P5): the wheel
        // scrolls the tab text (CDDA's window scrolls by
        // wheel; +1 = selection DOWN moves toward the
        // text's end, the log's convention).
        if self.state == UiState::ExtendedDesc {
            return self.scroll_desc(view, delta);
        }
        // LookAround's wheel belongs to the world cursor.
        if self.state == UiState::LookAround {
            return false;
        }
        // Overmap wheel = zoom (mouse only; z/Z are the
        // CDDA keys). +1 = down = zoom out.
        if self.state == UiState::Overmap {
            if self.overmap_capturing() {
                return false;
            }
            let before = self.overmap_zoom;
            if delta > 0 {
                self.overmap_zoom = self.overmap_zoom.saturating_sub(1);
            } else {
                self.overmap_zoom = (self.overmap_zoom + 1).min(2);
            }
            return self.overmap_zoom != before;
        }
        // Medical wheel: move within the focused column.
        if self.state == UiState::Medical {
            return self.medical_move(view, delta.signum());
        }
        // Diary wheel: move within the focused pane.
        if self.state == UiState::Diary {
            if self.diary_capturing() {
                return false;
            }
            return self.diary_move(delta, view);
        }
        // Transfer screen: the wheel moves the focused
        // panel's cursor.
        if self.is_transfer() {
            return self.move_transfer_cursor(view, delta);
        }
        // Parity P3: the inventory family's cursor range is
        // its display model's item rows.
        if self.state.is_selector_family() {
            self.sel_ensure(view);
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
        // - Inventory: none — but NOT because the window is
        //   full-screen (the 2026-11-25 audit's claim, which
        //   Parity P3's grid rendering supersedes: the P0
        //   harness measured the real window inset at rows
        //   10..34, cols 10..130 over the still-drawn map).
        //   The terrain rect's protocol meaning is "this
        //   region is transparent AND clicks there are world
        //   picks": the engine masks the rect to alpha 0 and
        //   routes its clicks to picking. The inventory
        //   window is OPAQUE over the map, so it must not
        //   carry the rect — the world shows around the
        //   window through the frame's own alpha (the grid
        //   outside the window is COL_CLEAR, and the UI pass
        //   alpha-blends), and window clicks must reach the
        //   UI, not the picker.
        // - Crafting: none. crafting_gui builds its windows
        //   across FULL_SCREEN_WIDTH..TERMX x TERMY
        //   (crafting_gui.cpp) — a full-screen takeover.
        // - MainMenu: none. main_menu is the entry screen;
        //   there is no game/map behind it (main_menu.cpp).
        // - MessageLog (Lane M1): none. Messages::dialog
        //   (messages.cpp dialog::init) is TERMY tall and
        //   spans the width BETWEEN the side panels — a
        //   near-full-screen takeover of the map area, not a
        //   sidebar overlay. Lane P6 renders it at that
        //   dialog width (up to the sidebar's first column);
        //   the frame still carries no terrain rect.
        // - Examine is not a state (Lane P5, decision
        //   D3=A): game::examine prompts over the drawn map
        //   (choose_adjacent_highlight) and resolves to
        //   message-log feedback — the sim models it as a
        //   MapInput action in rules.rs, so examine frames
        //   are Gameplay frames (terrain rect, as here).
        // - ExtendedDesc (Lane P5): none. The extended
        //   description window is a full-screen text page
        //   (ui_extended_description.cpp: bounds span the
        //   whole terminal, no border) — an opaque takeover,
        //   drawn over everything.
        // - Pickup / Drop / DropAdjacent (Lane M1): none,
        //   for the Inventory reason above — Parity P3 made
        //   the windows inset in the grid (pickup rows
        //   10..34, multidrop rows 8..36 on the 142×45 grid)
        //   but they are opaque over the map, so no terrain
        //   rect: the mask would erase the window's overlap
        //   with the terrain area and the router would send
        //   its clicks to the world picker.
        // - VerbSelect / ItemAction (Lane M2): none, for the
        //   Inventory reason above — the verb selector is
        //   the same opaque inset window, and the item-action
        //   menu renders over it. The wait picker (WaitMenu)
        //   is likewise an opaque popup over the drawn game.
        // - Targeting (Lane M2): terrain rect AND cursor.
        //   CDDA's targeting is the look machinery aimed at
        //   a throw/shot (ranged.cpp draws the target line
        //   over the still-drawn map with the look cursor),
        //   so the engine must mask the terrain rect and
        //   highlight the cursor tile exactly as in
        //   LookAround.
        let terrain = match self.state {
            UiState::Gameplay | UiState::LookAround | UiState::Targeting => {
                Some(self.layout().terrain)
            }
            _ => None,
        };
        // Look cursor (2026-11-30): CDDA draws the look
        // cursor ON the terrain (game::draw_look_around_cursor),
        // so while in LookAround the notification carries the
        // cursor tile for the engine's highlight; every other
        // state carries none. Lane M2: Targeting aims with
        // the same cursor, so it carries it too.
        let look_cursor = match self.state {
            UiState::LookAround | UiState::Targeting => Some(self.look_cursor),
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
            UiState::Character => self.render_character(view, &layout),
            UiState::LookAround => self.render_look(view, &layout),
            UiState::MainMenu => self.render_menu(view, &layout),
            UiState::Options => self.render_options(view, &layout),
            UiState::MessageLog => self.render_messages(view, &layout),
            UiState::ExtendedDesc => self.render_extended_desc(view, &layout),
            UiState::Pickup | UiState::Drop | UiState::DropAdjacent => {
                self.render_selector(view, &layout)
            }
            UiState::VerbSelect => self.render_verb_selector(view, &layout),
            UiState::ItemAction => self.render_action_menu(view, &layout),
            UiState::Targeting => self.render_look(view, &layout),
            UiState::WaitMenu => self.render_wait_menu(view, &layout),
            UiState::Help => self.render_help(view, &layout),
            UiState::CompareSelect => self.render_compare_select(view, &layout),
            UiState::Compare => self.render_compare(view, &layout),
            UiState::RelatedRecipes => self.render_related(view, &layout),
            UiState::RepairSelect => self.render_repair(view, &layout),
            UiState::AdvancedInventory => self.render_adv(view, &layout),
            UiState::Overmap => self.render_overmap(view, &layout),
            UiState::Missions => self.render_missions(view, &layout),
            UiState::Factions => self.render_factions(view, &layout),
            UiState::Diary => self.render_diary(view, &layout),
            UiState::Scores => self.render_scores(view, &layout),
            UiState::Bionics => self.render_bionics(view, &layout),
            UiState::Mutations => self.render_mutations(view, &layout),
            UiState::Medical => self.render_medical(view, &layout),
            UiState::BodyStatus => self.render_body_status(view, &layout),
            UiState::SortArmor => self.render_sort_armor(view, &layout),
            UiState::Construction => self.render_construction(view, &layout),
            UiState::Zones => self.render_zones(view, &layout),
            UiState::AutoPickup
            | UiState::Safemode
            | UiState::AutoNotes
            | UiState::Distraction
            | UiState::Colors => self.render_manager(view, &layout),
            UiState::ListItems => self.render_list_items(view, &layout),
            UiState::ActionMenu => self.render_actions_menu(view, &layout),
            UiState::Palette => self.render_palette(view, &layout),
            UiState::ContextMenu => self.render_context_menu(view, &layout),
        }
        // Slice 3 examine-contents overlay sits over
        // Inventory / AdvancedInventory.
        if self.contents_for.is_some() {
            self.render_contents_overlay(view, &layout);
        }
        // Slice 8 colors: custom/theme overrides remap
        // the Classic grid's mapped UI colors (declared
        // mapping in apply_color_remap; default = no-op).
        self.apply_color_remap();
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
        g.text(ca, 2, &format!("Stam: {}%", view.character.vitals.stamina_percent), COL_FG, COL_BG);
        g.text(cb, 2, &format!("Speed: {}", view.speed), COL_FG, COL_BG);
        let move_line = if view.in_vehicle {
            format!("Move: {}", view.move_balance)
        } else {
            format!("Move: {}(W)", view.move_balance)
        };
        g.text(cc, 2, &move_line, COL_FG, COL_BG);
        g.text(ca, 3, &format!("Str: {}", s.strength), COL_FG, COL_BG);
        g.text(cb, 3, &format!("Dex: {}", s.dexterity), COL_FG, COL_BG);
        g.text(cc, 3, &format!("Power: {}/{}", view.character.power.0, view.character.power.1), COL_FG, COL_BG);
        g.text(ca, 4, &format!("Int: {}", s.intelligence), COL_FG, COL_BG);
        g.text(cb, 4, &format!("Per: {}", s.perception), COL_FG, COL_BG);
        g.text(cc, 4, if view.character.vitals.safe_mode { "Safe: On" } else { "Safe: Off" }, COL_FG, COL_BG);

        // -- Vitals cluster (S3; slice 4 adds the state) ----
        // Real `PlayerVitals` state (Joey: "Anything the
        // sim does not have should be added"); metabolism
        // ticking is a named follow-up. Activity: the sim
        // has no activity system, so "None" is true by
        // construction. Weary Malus derives from weariness
        // state (0 at baseline).
        let v = view.character.vitals;
        g.text(ca, 5, &format!("Focus: {}", v.focus), COL_FG, COL_BG);
        g.text(cb2, 5, &format!("Mood: {}", v.mood), COL_FG, COL_BG);
        g.text(ca, 6, &format!("Weariness: {}", v.weariness), COL_FG, COL_BG);
        g.text(x + 26, 6, "Activity: None", COL_FG, COL_BG);
        g.text(ca, 7, &format!("Pain: {}", v.pain), COL_FG, COL_BG);
        g.text(cb2, 7, &format!("Thirst: {}", v.thirst), COL_FG, COL_BG);
        g.text(ca, 8, &format!("Rest: {}", v.rest), COL_FG, COL_BG);
        g.text(cb2, 8, &format!("Hunger: {}", v.hunger), COL_FG, COL_BG);
        g.text(ca, 9, &format!("Weary Malus: {}", v.weariness), COL_FG, COL_BG);

        // -- Wield line (S6, Lane M2) ------------------------
        // CDDA's sidebar shows the wielded item; the line
        // renders only when something is wielded (empty
        // hands draw nothing — the row stays blank, as in
        // CDDA, whose weapon line is empty-handed blank).
        if let Some(name) = &view.wielded_name {
            g.text(ca, 10, &format!("Wielding: {name}"), COL_FG, COL_BG);
        }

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
        // Moon phase from the calendar (slice 4; declared
        // epoch in `World::moon_phase`).
        g.text(ca, 14, &format!("Moon: {}", view.character.moon_phase), COL_FG, COL_BG);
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
            for (i, m) in view.messages[start..].iter().enumerate() {
                // Sidebar tail: bare text with the repeat
                // suffix, one dim colour (sidebar colour-by-type
                // stays a declared divergence — P2 S7).
                g.text(x, ly + i, &m.with_count(), COL_DIM, COL_BG);
            }
        }
    }

    /// Parity P3 shared base for the inventory family: the
    /// gameplay frame first (sidebar + clear terrain — the
    /// window is an inset over the still-drawn game, per the
    /// P0 goldens), then the window's fill + border. Returns
    /// the window rect (top, left, bottom, right).
    fn sel_base(&mut self, view: &UiView, layout: &Layout) -> (usize, usize, usize, usize) {
        self.render_gameplay(view, layout);
        let win = self.sel_window(layout);
        let (t, l, b, r) = win;
        let g = &mut self.grid;
        if r > l && b > t {
            g.fill_bg(l, t, r - l + 1, b - t + 1, COL_BG);
            g.border(l, t, r - l + 1, b - t + 1, COL_FG, COL_BG);
        }
        win
    }

    /// Parity P3 shared header for the inventory family: the
    /// capacity block, right-aligned in CDDA's three lines,
    /// computed from real item data — carried weight vs the
    /// P2 capacity (upstream's 13 kg + Str × 4 kg formula),
    /// carried volume, and the longest carried item. Two
    /// honest residues: volume CAPACITY is not printed (the
    /// sim has no worn-container model to derive one from —
    /// CDDA's comes from worn pockets; declared in
    /// parity-diff as I3-cap), and the holster fields print
    /// CDDA's own no-holster values (0.00 / 0 of 0).
    fn sel_header(&mut self, view: &UiView, win: (usize, usize, usize, usize)) {
        let (t, _l, _b, r) = win;
        let longest_mm = view
            .carried_rows
            .iter()
            .map(|x| x.length_mm)
            .max()
            .unwrap_or(0);
        let longest_in = (longest_mm as f64 / 25.4).round() as i64;
        // Slice 3: real volume accounting (used/capacity
        // from container pockets, world.rs declared model)
        // replaces the pre-slice fake "Free Volume: 0.00".
        let lines = [
            format!(
                "Longest Length (in.): {}   Weight (lbs): {:.1}/{:.1}",
                longest_in,
                lbs(view.carried_weight_g),
                lbs(view.weight_capacity_g)
            ),
            format!(
                "Free Volume (L): {:.2}   Volume (L): {:.2}/{:.2}",
                litres(view.volume_capacity_ml.saturating_sub(view.volume_used_ml)),
                litres(view.volume_used_ml),
                litres(view.volume_capacity_ml)
            ),
            "Free Holster Volume (L): 0.00   Used Holsters: 0/ 0".to_string(),
        ];
        let g = &mut self.grid;
        for (i, line) in lines.iter().enumerate() {
            let x = r.saturating_sub(1 + line.chars().count());
            g.text(x, t + 1 + i, line, COL_FG, COL_BG);
        }
        // Divider under the header block.
        if r > win.1 + 2 {
            let div: String = std::iter::repeat_n('─', r - win.1 - 3).collect();
            g.text(win.1 + 2, t + 4, &div, COL_DIM, COL_BG);
        }
    }

    /// Parity P3 shared footer for the inventory family,
    /// printed ON the window's bottom border row as CDDA
    /// does: the filter hint left (with the active filter /
    /// the in-progress edit echoed), the right-side hint
    /// per state.
    fn sel_footer(
        &mut self,
        win: (usize, usize, usize, usize),
        right_text: &str,
    ) {
        let (_t, l, b, r) = win;
        let left = if let Some(edit) = &self.sel_edit {
            format!("< Filter: {edit} >")
        } else if !self.sel_filter.is_empty() {
            format!("< [/] Filter: {} >", self.sel_filter)
        } else {
            "< [/] Filter >".to_string()
        };
        let g = &mut self.grid;
        g.text(l + 1, b, &left, COL_DIM, COL_BG);
        let rx = r.saturating_sub(1 + right_text.chars().count());
        g.text(rx, b, right_text, COL_DIM, COL_BG);
    }

    /// Parity P3 shared row drawing for the inventory
    /// family: the display lines (`sel_rows`) inside the
    /// window's list area, scrolled by `sel_top` (fitted to
    /// the cursor first). Category headings in pink; item
    /// rows as `{marker} {invlet} {mark} {name} × {n}` (the
    /// mark box only in the selector states — the plain
    /// inventory has none), with the stack's weight/volume
    /// right-aligned (map P2/Dp1). The cursor row highlights
    /// across the window interior.
    fn sel_rows_draw(
        &mut self,
        view: &UiView,
        win: (usize, usize, usize, usize),
        empty_text: &str,
    ) {
        let (lt, lb) = self.sel_list_area(win);
        let page = lb.saturating_sub(lt) + 1;
        self.sel_fit(page);
        let src: &[UiItemRow] = match self.state {
            UiState::Pickup => &view.ground_rows,
            // VerbSelect rows index verb_rows (the Classic
            // draw read carried_rows here — wrong stacks
            // under the eligibility headings; slice 2 fix
            // found by the drop-worn gate).
            UiState::VerbSelect => &view.verb_rows,
            _ => &view.carried_rows,
        };
        let selector = self.state.is_selector();
        // Resolve the visible lines into owned draw commands
        // first (the grid borrow below is exclusive).
        enum Draw {
            Heading(String),
            Item {
                ordinal: usize,
                src: usize,
                marked: bool,
            },
        }
        let mut draws: Vec<(usize, Draw)> = Vec::new();
        let mut ordinal = 0usize;
        for (line_idx, row) in self.sel_rows.iter().enumerate() {
            match row {
                SelRow::Heading { name, .. } => {
                    if line_idx >= self.sel_top && line_idx < self.sel_top + page {
                        draws.push((lt + line_idx - self.sel_top, Draw::Heading(name.clone())));
                    }
                }
                SelRow::Item(src_i) => {
                    if line_idx >= self.sel_top && line_idx < self.sel_top + page {
                        draws.push((
                            lt + line_idx - self.sel_top,
                            Draw::Item {
                                ordinal,
                                src: *src_i,
                                marked: self.is_marked(*src_i),
                            },
                        ));
                    }
                    ordinal += 1;
                }
            }
        }
        let item_count = self.sel_item_count();
        let favorites = self.item_favorites.clone();
        let drop_state = matches!(self.state, UiState::Drop | UiState::DropAdjacent);
        let g = &mut self.grid;
        if item_count == 0 {
            g.text(win.1 + 2, lt, empty_text, COL_DIM, COL_BG);
            return;
        }
        for (y, draw) in draws {
            match draw {
                Draw::Heading(name) => {
                    g.text(win.1 + 2, y, &name, COL_PINK, COL_BG);
                }
                Draw::Item {
                    ordinal,
                    src: si,
                    marked,
                } => {
                    let Some(row) = src.get(si) else { continue };
                    let selected = ordinal == self.cursor;
                    let bg = if selected { COL_HILITE_BG } else { COL_BG };
                    if selected && win.3 > win.1 + 1 {
                        g.fill_bg(win.1 + 1, y, win.3 - win.1 - 1, 1, COL_HILITE_BG);
                    }
                    let marker = if selected { ">" } else { " " };
                    let letter = invlet_char(ordinal)
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| " ".to_string());
                    let mut line = format!("{marker} {letter} ");
                    if selector {
                        line.push_str(if marked { "- [x] " } else { "- [ ] " });
                    }
                    // Slice 2: favorite marker (CDDA prints
                    // favorites starred/white; bounded "* "
                    // prefix) and, in the multidrop selector,
                    // the worn marker (DRO-06: worn rows are
                    // droppable directly — dropping unwears).
                    if favorites.contains(&row.item_id) {
                        line.push_str("* ");
                    }
                    // Slice 2b: CDDA's condition indicator
                    // before a damaged item's name (Classic
                    // selector family only — Modern rows
                    // draw elsewhere and stay unchanged
                    // until the mockup is approved).
                    if row.damage > 0 {
                        line.push_str(crate::defs::DefRegistry::damage_indicator(
                            row.damage,
                        ));
                        line.push(' ');
                    }
                    line.push_str(&row.name);
                    if row.count > 1 {
                        line.push_str(&format!(" × {}", row.count));
                    }
                    if drop_state && row.worn {
                        line.push_str(" (worn)");
                    }
                    let fg = if selected { COL_ACCENT } else { COL_FG };
                    g.text(win.1 + 2, y, &line, fg, bg);
                    // Stack weight / volume, right-aligned
                    // (CDDA's per-row columns).
                    let wv = format!(
                        "{:.1} lbs  {:.2} L",
                        lbs(row.weight_g * row.count as u64),
                        litres(row.volume_ml * row.count as u64)
                    );
                    let x = win.3.saturating_sub(1 + wv.chars().count());
                    g.text(x, y, &wv, COL_DIM, bg);
                }
            }
        }
    }

    /// Inventory (Parity P3, parity map §2.2): CDDA's inset
    /// window over the still-drawn sidebar (rows 10..34,
    /// cols 10..130 at 142×45 — the P0 golden), items
    /// grouped by category under pink headings, the capacity
    /// header from real item data, the worn pane at the
    /// right, and the filter/categories footer on the bottom
    /// border. The worn pane lists the worn set under its
    /// heading (Lane M2 — before the worn model existed it
    /// rendered the heading only, map I2; for an empty worn
    /// set the heading over nothing is still exactly CDDA's
    /// pane). Invlets are
    /// assigned in display order and select when typed; the
    /// "Item hotkeys assigned" line counts them. `;`
    /// category cycling is not implemented (declared, I6).
    /// The Modern inventory's detail-pane divider column
    /// (menu redesign): the window's left two-thirds are
    /// the list, the right third is the detail pane. Shared
    /// by the renderer and the click hit-test so the two
    /// cannot drift.
    fn modern_detail_col(&self, layout: &Layout) -> usize {
        let win = self.sel_window(layout);
        win.1 + (win.3 - win.1) * 2 / 3
    }

    /// Modern inventory (menu redesign, slice 2): the same
    /// display model as Classic (`sel_rows`: category
    /// headings + invlet rows, cursor indexes ITEM rows
    /// only, live `/` filter on the same edit buffer) in a
    /// two-pane layout — list left, detail pane right —
    /// over the same inset window. The detail pane shows
    /// only real fields from the cursor row (name, count,
    /// category, per-unit and total weight/volume/length,
    /// wielded/worn status from the view): `UiItemRow`
    /// carries no description, so none is shown. The worn
    /// pane moves into the detail pane (same content as
    /// Classic's, same heading). Turn semantics, keys and
    /// the Enter→ItemAction path are Classic's, untouched:
    /// this function only lays out the same state.
    fn render_inventory_modern(&mut self, view: &UiView, layout: &Layout) {
        self.sel_ensure(view);
        let win = self.sel_base(view, layout);
        let (t, l, b, r) = win;
        // Blank the window interior first: `sel_base` only
        // repaints the background, so the gameplay sidebar's
        // characters would otherwise show through wherever
        // the Modern layout writes nothing (the detail pane
        // lines are short). Classic does not need this —
        // its long right-aligned header lines and full-width
        // rows overwrite the same cells.
        if r > l + 1 && b > t + 1 {
            let blank: String = std::iter::repeat_n(' ', r - l - 1).collect();
            for y in (t + 1)..b {
                self.grid.text(l + 1, y, &blank, COL_FG, COL_BG);
            }
        }
        let dx = self.modern_detail_col(layout);
        let list_right = dx.saturating_sub(1);
        // Resolve the cursor row and the worn/category data
        // into owned values first (the grid borrow below is
        // exclusive).
        let cursor_row: Option<UiItemRow> = self.cursor_source().and_then(|src| {
            view.carried_rows.get(src).cloned()
        });
        let vol_ml: u64 = view
            .carried_rows
            .iter()
            .map(|x| x.volume_ml * x.count as u64)
            .sum();
        let longest_mm = view.carried_rows.iter().map(|x| x.length_mm).max().unwrap_or(0);
        // Slice 2: search box carries the live match count
        // (mockup 01), and the category tab row sits under
        // it — the Blitz document is the primary Modern
        // renderer; this grid fallback mirrors its content
        // so the equivalence gate can drive it headless.
        // Matches count before collapse hides rows.
        let matches = self.sel_match_count();
        let match_word = if matches == 1 { "match" } else { "matches" };
        let filter_line = match &self.sel_edit {
            Some(edit) => format!("Search [/]: {edit}   {matches} {match_word}"),
            None if !self.sel_filter.is_empty() => {
                format!("Search [/]: {}   {matches} {match_word}", self.sel_filter)
            }
            None => format!("Search [/]: (type to filter)   {matches} {match_word}"),
        };
        let tabs_line = INVENTORY_TABS
            .iter()
            .enumerate()
            .map(|(i, name)| {
                if i == self.inv_tab {
                    format!("[{name}]")
                } else {
                    format!(" {name} ")
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let capacity = format!(
            "Weight (lbs): {:.1}/{:.1}   Volume (L): {:.2}   Longest (in.): {}",
            lbs(view.carried_weight_g),
            lbs(view.weight_capacity_g),
            litres(vol_ml),
            (longest_mm as f64 / 25.4).round() as i64
        );
        {
            let g = &mut self.grid;
            g.text_bold(l + 2, t + 1, "Inventory (Modern)", COL_ACCENT, COL_BG);
            g.text(l + 2, t + 2, &capacity, COL_FG, COL_BG);
            g.text(l + 2, t + 3, &filter_line, COL_DIM, COL_BG);
            g.text(l + 2, t + 4, &tabs_line, COL_ACCENT, COL_BG);
            if r > l + 2 {
                let div: String = std::iter::repeat_n('─', r - l - 3).collect();
                g.text(l + 2, t + 5, &div, COL_DIM, COL_BG);
            }
            // Detail-pane divider.
            for y in (t + 1)..b {
                g.put(dx, y, '│', COL_DIM, COL_BG);
            }
        }
        // -- List (same rows, same order, narrower) -------
        let (lt, lb) = self.sel_list_area(win);
        let page = lb.saturating_sub(lt) + 1;
        self.sel_fit(page);
        let item_count = self.sel_item_count();
        if item_count == 0 && matches == 0 {
            self.grid
                .text(l + 2, lt, "(nothing carried)", COL_DIM, COL_BG);
        } else {
            // Resolve visible lines into owned draw commands
            // first (the grid borrow below is exclusive).
            enum Draw {
                Heading(String),
                Item { ordinal: usize, src: usize },
            }
            let mut draws: Vec<(usize, Draw)> = Vec::new();
            let mut ordinal = 0usize;
            for (line_idx, row) in self.sel_rows.iter().enumerate() {
                match row {
                    SelRow::Heading {
                        name,
                        collapsed,
                        count,
                        ..
                    } => {
                        if line_idx >= self.sel_top && line_idx < self.sel_top + page {
                            // Grid mirror of the Blitz
                            // heading button: [-] expanded,
                            // [+] Name (count) collapsed.
                            let label = if *collapsed {
                                format!("[+] {name} ({count})")
                            } else {
                                format!("[-] {name}")
                            };
                            draws.push((lt + line_idx - self.sel_top, Draw::Heading(label)));
                        }
                    }
                    SelRow::Item(src_i) => {
                        if line_idx >= self.sel_top && line_idx < self.sel_top + page {
                            draws.push((
                                lt + line_idx - self.sel_top,
                                Draw::Item { ordinal, src: *src_i },
                            ));
                        }
                        ordinal += 1;
                    }
                }
            }
            let g = &mut self.grid;
            for (y, draw) in draws {
                match draw {
                    Draw::Heading(name) => {
                        g.text(l + 2, y, &name, COL_PINK, COL_BG);
                    }
                    Draw::Item { ordinal, src: si } => {
                        let Some(row) = view.carried_rows.get(si) else { continue };
                        let selected = ordinal == self.cursor;
                        let bg = if selected { COL_HILITE_BG } else { COL_BG };
                        if selected && list_right > l + 1 {
                            g.fill_bg(l + 1, y, list_right - l - 1, 1, COL_HILITE_BG);
                        }
                        let marker = if selected { ">" } else { " " };
                        // No invlet letters in Modern
                        // (Joey, 2026-12-08: mouse
                        // navigation, click to select) —
                        // the grid fallback mirrors the
                        // Blitz rows. Classic keeps its
                        // invlets; the invlet key jump
                        // still works invisibly.
                        let mut line = format!("{marker} {}", row.name);
                        if row.count > 1 {
                            line.push_str(&format!(" × {}", row.count));
                        }
                        let wv = format!(
                            "{:.1} lbs  {:.2} L",
                            lbs(row.weight_g * row.count as u64),
                            litres(row.volume_ml * row.count as u64)
                        );
                        // Name field ends where the columns
                        // begin; truncate rather than bleed
                        // into the detail pane.
                        let name_w = list_right
                            .saturating_sub(l + 2)
                            .saturating_sub(wv.chars().count() + 1)
                            .max(4);
                        let line: String = line.chars().take(name_w).collect();
                        let fg = if selected { COL_ACCENT } else { COL_FG };
                        g.text(l + 2, y, &line, fg, bg);
                        let x = list_right.saturating_sub(1 + wv.chars().count());
                        g.text(x, y, &wv, COL_DIM, bg);
                    }
                }
            }
        }
        // -- Detail pane -----------------------------------
        let dx_text = dx + 2;
        let detail_w = r.saturating_sub(dx_text + 1).max(8);
        let mut dy = t + 1;
        let put_line = |g: &mut CellGrid, y: usize, s: &str, fg: [u8; 4]| {
            let s: String = s.chars().take(detail_w).collect();
            g.text(dx_text, y, &s, fg, COL_BG);
        };
        {
            let g = &mut self.grid;
            match &cursor_row {
                Some(row) => {
                    put_line(g, dy, &row.name, COL_ACCENT);
                    dy += 1;
                    // Slice 2: the def's prose description
                    // (plumbed into UiItemRow), word-wrapped
                    // to the pane. Absent description says
                    // so — never invented text.
                    put_line(g, dy, "Description:", COL_PINK);
                    dy += 1;
                    if row.description.is_empty() {
                        put_line(g, dy, "(none in defs)", COL_DIM);
                        dy += 1;
                    } else {
                        let mut line = String::new();
                        for word in row.description.split_whitespace() {
                            if !line.is_empty()
                                && line.chars().count() + 1 + word.chars().count()
                                    > detail_w
                            {
                                put_line(g, dy, &line, COL_FG);
                                dy += 1;
                                line = String::new();
                                if dy >= b - 6 {
                                    break;
                                }
                            }
                            if !line.is_empty() {
                                line.push(' ');
                            }
                            line.push_str(word);
                        }
                        if !line.is_empty() && dy < b - 6 {
                            put_line(g, dy, &line, COL_FG);
                            dy += 1;
                        }
                    }
                    let cat = view
                        .item_categories
                        .iter()
                        .find(|(id, _, _)| id == &row.category)
                        .map(|c| c.1.clone())
                        .unwrap_or_else(|| row.category.clone());
                    put_line(g, dy, &format!("Category: {cat}"), COL_FG);
                    dy += 1;
                    put_line(g, dy, &format!("Count: {}", row.count), COL_FG);
                    dy += 1;
                    put_line(
                        g,
                        dy,
                        &format!(
                            "Weight: {:.2} lbs each, {:.2} lbs total",
                            lbs(row.weight_g),
                            lbs(row.weight_g * row.count as u64)
                        ),
                        COL_FG,
                    );
                    dy += 1;
                    put_line(
                        g,
                        dy,
                        &format!(
                            "Volume: {:.2} L each, {:.2} L total",
                            litres(row.volume_ml),
                            litres(row.volume_ml * row.count as u64)
                        ),
                        COL_FG,
                    );
                    dy += 1;
                    if row.length_mm > 0 {
                        put_line(
                            g,
                            dy,
                            &format!("Length: {:.1} in", row.length_mm as f64 / 25.4),
                            COL_FG,
                        );
                        dy += 1;
                    }
                    if view.wielded_name.as_deref() == Some(row.name.as_str()) {
                        put_line(g, dy, "Wielded: yes", COL_FG);
                        dy += 1;
                    }
                    if view.worn_names.iter().any(|n| n == &row.name) {
                        put_line(g, dy, "Worn: yes", COL_FG);
                        dy += 1;
                    }
                    // Slice 5: applicable-verb buttons (the
                    // Blitz detail pane's buttons, mirrored):
                    // exactly item_action_entries for the
                    // cursor item, nothing inapplicable.
                    dy += 1;
                    for entry in &view.action_entries {
                        if dy >= b {
                            break;
                        }
                        let mut label = entry.verb.menu_label().to_string();
                        if let Some(first) = label.get_mut(0..1) {
                            first.make_ascii_uppercase();
                        }
                        put_line(g, dy, &format!("[{label}]"), COL_ACCENT);
                        dy += 1;
                    }
                }
                None => {
                    put_line(g, dy, "(nothing carried)", COL_DIM);
                    dy += 1;
                }
            }
            // Worn pane (same content as Classic's).
            dy += 1;
            if dy < b {
                put_line(g, dy, "Items worn", COL_PINK);
                dy += 1;
                if view.worn_names.is_empty() {
                    if dy < b {
                        put_line(g, dy, "(none worn)", COL_DIM);
                    }
                } else {
                    for name in &view.worn_names {
                        if dy >= b {
                            break;
                        }
                        put_line(g, dy, name, COL_FG);
                        dy += 1;
                    }
                }
            }
        }
        self.sel_footer(
            win,
            "j/k move  / search  Enter: actions  Esc: back  Right-click: actions",
        );
    }

    fn render_inventory(&mut self, view: &UiView, layout: &Layout) {
        if self.effective_menu_style(MenuId::Inventory) == MenuStyle::Modern {
            return self.render_inventory_modern(view, layout);
        }
        self.sel_ensure(view);
        let win = self.sel_base(view, layout);
        let (t, l, _b, r) = win;
        let assigned = self.sel_item_count().min(52);
        {
            let g = &mut self.grid;
            g.text_bold(l + 2, t + 1, "Inventory", COL_ACCENT, COL_BG);
            g.text(
                l + 2,
                t + 2,
                &format!("Item hotkeys assigned: {assigned}/72"),
                COL_DIM,
                COL_BG,
            );
            // The worn pane (right side): the heading plus
            // the worn set's names (Lane M2 — the pane was
            // heading-only before the worn model existed,
            // map I2). Its column starts where CDDA's worn
            // column does relative to the window (the
            // capture's pane sits in the right third).
            let worn_x = l + (r - l) * 2 / 3;
            g.text(worn_x, t + 5, "Items worn", COL_PINK, COL_BG);
            for (i, name) in view.worn_names.iter().enumerate() {
                let y = t + 6 + i;
                if y >= _b {
                    break;
                }
                g.text(worn_x, y, name, COL_FG, COL_BG);
            }
        }
        self.sel_header(view, win);
        self.sel_rows_draw(view, win, "(nothing carried)");
        self.sel_footer(win, "< [;] categories >");
    }

    /// Verb selector (Lane M2a): CDDA's per-verb inventory
    /// selectors (`game_menus::inv::*`) — the inventory
    /// window over the still-drawn sidebar, the verb's own
    /// title, the shared capacity header, and the eligible
    /// stacks grouped/filtered by the shared display model.
    /// Single-choice: no mark boxes (the confirm acts on
    /// the cursor row).
    fn render_verb_selector(&mut self, view: &UiView, layout: &Layout) {
        if self.modern_selectors() {
            return self.render_selector_modern(view, layout);
        }
        self.sel_ensure(view);
        let win = self.sel_base(view, layout);
        let (t, l, _b, _r) = win;
        {
            let g = &mut self.grid;
            g.text_bold(l + 2, t + 1, self.verb.title(), COL_ACCENT, COL_BG);
        }
        self.sel_header(view, win);
        self.sel_rows_draw(view, win, "(nothing here)");
        self.sel_footer(win, "< [;] categories >");
    }

    /// Item-action menu (Lane M2a): CDDA's
    /// `inventory_item_menu` — a small bordered uilist over
    /// the inventory window's right side (upstream places
    /// it at the info pane's edge), one "{hotkey} {verb}"
    /// entry per verb the item supports, the menu cursor
    /// highlighted. The inventory stays drawn beneath.
    fn render_action_menu(&mut self, view: &UiView, layout: &Layout) {
        if self.modern_selectors() {
            return self.render_action_modern(view, layout);
        }
        self.render_inventory(view, layout);
        let entries = &view.action_entries;
        if entries.is_empty() {
            return;
        }
        // Slice 2b Classic detail: CDDA's
        // inventory_item_menu draws the item info pane
        // beside the verb list; the bounded form appends
        // the condition/property lines under the verbs in
        // the same box (Classic only — the Modern action
        // renderer above is unchanged).
        let detail: Vec<String> = self
            .action_source
            .and_then(|src| view.carried_rows.get(src))
            .map(|row| {
                let mut lines = vec![row.name.clone()];
                lines.extend(row.props.iter().cloned());
                lines
            })
            .unwrap_or_default();
        let win = self.sel_window(layout);
        let (t, _l, b, r) = win;
        let w = entries
            .iter()
            .map(|e| 4 + e.verb.menu_label().chars().count())
            .chain(detail.iter().map(|l| l.chars().count() + 2))
            .max()
            .unwrap_or(10)
            + 2;
        let h = (entries.len() + detail.len() + 3).min(b.saturating_sub(t));
        let (x0, y0) = (r + 1 - w.min(r), t + 1);
        let g = &mut self.grid;
        g.fill_bg(x0, y0, w, h, COL_BG);
        g.border(x0, y0, w, h, COL_FG, COL_BG);
        for (i, e) in entries.iter().enumerate() {
            let y = y0 + 1 + i;
            let selected = i == self.action_cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(x0 + 1, y, w - 2, 1, COL_HILITE_BG);
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(
                x0 + 2,
                y,
                &format!("{} {}", e.key, e.verb.menu_label()),
                fg,
                bg,
            );
        }
        for (i, line) in detail.iter().enumerate() {
            let y = y0 + 2 + entries.len() + i;
            if y >= y0 + h.saturating_sub(1) {
                break;
            }
            let fg = if i == 0 { COL_ACCENT } else { COL_DIM };
            g.text(x0 + 2, y, line, fg, COL_BG);
        }
    }

    /// Wait / sleep picker (Lane M2): CDDA's `wait` popup —
    /// a centred bordered uilist titled "Wait for how
    /// long?" (the sleep picker: "Sleep for how long?"),
    /// entries "{hotkey} {caption}" with the cursor
    /// highlighted. The gameplay sidebar stays drawn
    /// beneath (the popup is an overlay, like CDDA's).
    fn render_wait_menu(&mut self, view: &UiView, layout: &Layout) {
        self.render_gameplay(view, layout);
        let entries = &view.wait_entries;
        let modern = self.modern_remaining();
        let title = match (self.wait_sleep, modern) {
            (true, true) => "Sleep for how long? (Modern)",
            (true, false) => "Sleep for how long?",
            (false, true) => "Wait for how long? (Modern)",
            (false, false) => "Wait for how long?",
        };
        let w = entries
            .iter()
            .map(|e| 4 + e.label.chars().count())
            .max()
            .unwrap_or(0)
            .max(title.chars().count() + 4)
            + 2;
        let h = entries.len() + if modern { 4 } else { 3 };
        let x0 = layout.cols.saturating_sub(w) / 2;
        let y0 = layout.rows.saturating_sub(h) / 2;
        let g = &mut self.grid;
        g.fill_bg(x0, y0, w, h, COL_BG);
        g.border(x0, y0, w, h, COL_FG, COL_BG);
        g.text_bold(x0 + 2, y0 + 1, title, COL_ACCENT, COL_BG);
        for (i, e) in entries.iter().enumerate() {
            let y = y0 + 2 + i;
            let selected = i == self.cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(x0 + 1, y, w - 2, 1, COL_HILITE_BG);
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            if modern {
                // Mouse-first: no hotkey letters (Joey
                // 2026-12-08); click executes, keys work.
                g.text(x0 + 2, y, &e.label, fg, bg);
            } else {
                g.text(x0 + 2, y, &format!("{} {}", e.key, e.label), fg, bg);
            }
        }
        if modern && layout.rows >= 1 {
            g.text(x0 + 2, y0 + h - 1, "Click a duration   Esc: cancel", COL_DIM, COL_BG);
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
    /// tab boxes are its header). Enter crafts the selected
    /// recipe (slice 3: Joey reversed the D2=A display-only
    /// decision — "it should show the crafting button. We
    /// should add that to the sim"; execution is the world's
    /// `confirm_craft`, one path for Classic Enter and the
    /// Modern button). The fields the sim cannot support
    /// (skill levels, failure chances) are absent rather
    /// than faked, and the footer says so.
    fn render_crafting(&mut self, view: &UiView, layout: &Layout) {
        if self.craft_modern() {
            return self.render_crafting_modern(view, layout);
        }
        // Resolve everything the drawing needs into owned
        // values first (the grid borrow below is exclusive).
        let list = self.craft_ensure_list(view).to_vec();
        let len = if self.craft_in_batch() { 50 } else { list.len() };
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
        let selected = match self.craft_batch_recipe {
            Some(ri) => Some(ri),
            None => list.get(self.cursor).copied(),
        };
        let tab_spans = self.craft_tab_spans(layout);
        let sub_spans = self.craft_sub_spans(layout);
        let detail_w = layout.cols.saturating_sub(CRAFT_DETAIL_COL + 1).max(8);
        let batch_recipe = self.craft_batch_recipe;
        let (rows_data, detail_lines, verdict) = match (&self.craft_index, selected) {
            (Some(index), Some(_)) => {
                // Batch mode (slice 2): CDDA's 50 lines
                // "%2dx %s" of the sized recipe, each
                // line's availability at its batch size.
                let rows_data: Vec<(String, bool)> = match batch_recipe {
                    Some(ri) => {
                        let r = &index.recipes[ri];
                        (top..(top + page).min(50))
                            .map(|i| {
                                (
                                    format!(
                                        "{:2}x {}",
                                        i + 1,
                                        craft_trim_name(&r.result_name)
                                    ),
                                    craft_requirements_batch(r, view, i + 1).can_craft,
                                )
                            })
                            .collect()
                    }
                    None => list[top..]
                        .iter()
                        .take(page)
                        .map(|&ri| {
                            let r = &index.recipes[ri];
                            (craft_trim_name(&r.result_name), craft_can_craft(r, view))
                        })
                        .collect(),
                };
                let detail = selected.map(|ri| self.craft_detail_lines(ri, view, detail_w));
                let verdict = selected.map(|ri| {
                    let req = craft_requirements_batch(
                        &index.recipes[ri],
                        view,
                        self.craft_batch_size(),
                    );
                    (
                        req.verdict.clone(),
                        if req.can_craft { COL_GREEN } else { COL_RED },
                    )
                });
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
            g.text(x, 4, &text, col, COL_BG);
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
            } else if batch_recipe.is_some() {
                "Enter: craft batch  b: exit batch  j/k: batch size  Esc: close"
            } else {
                "Enter: craft  f: filter  r: reset filter  *: favourite  Tab: category  Left/Right: subcategory  j/k: select"
            };
            g.text(2, layout.rows - 3, keys, COL_DIM, COL_BG);
            g.text(
                2,
                layout.rows - 2,
                "Failure chances are not simulated.",
                COL_DIM,
                COL_BG,
            );
        }
    }


    /// Modern crafting grid fallback (slice 3): the Blitz
    /// document is the primary Modern renderer; this grid
    /// mirrors its content (title, search + match count,
    /// category/subcategory tabs, can-craft checkbox,
    /// collapsible section headings, detail pane with the
    /// Craft affordance) so the equivalence gate can drive
    /// it headless. Same display model (`craft_display`),
    /// same cursor, same Enter execution path. Classic is
    /// untouched above.
    fn craft_modern_detail_col(&self, layout: &Layout) -> usize {
        (layout.cols * 52 / 100).max(30).min(layout.cols.saturating_sub(20).max(31))
    }

    /// Tab/subtab label spans for the Modern grid rows:
    /// (index, first col, end col), selected bracketed.
    fn craft_modern_spans(labels: &[String], selected: usize) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        let mut x = 2usize;
        for (i, label) in labels.iter().enumerate() {
            let w = label.chars().count() + 2;
            out.push((i, x, x + w));
            let _ = selected;
            x += w + 1;
        }
        out
    }

    fn render_crafting_modern(&mut self, view: &UiView, layout: &Layout) {
        let display = self.craft_display(view);
        let detail_col = self.craft_modern_detail_col(layout);
        let list_top = 7usize;
        let list_bottom = layout.rows.saturating_sub(4);
        let page = list_bottom.saturating_sub(list_top) + 1;
        // Fit the display-row window around the cursor row.
        let mut cursor_line = 0usize;
        for (i, row) in display.rows.iter().enumerate() {
            if let CraftDisplayRow::Recipe(r) = row {
                if r.ordinal == display.cursor {
                    cursor_line = i;
                    break;
                }
            }
        }
        if cursor_line < self.craft_list_top {
            self.craft_list_top = cursor_line;
        }
        if page > 0 && cursor_line >= self.craft_list_top + page {
            self.craft_list_top = cursor_line + 1 - page;
        }
        let max_top = display.rows.len().saturating_sub(page.max(1));
        if self.craft_list_top > max_top {
            self.craft_list_top = max_top;
        }
        let top = self.craft_list_top;
        let tab_labels: Vec<String> = display.tabs.iter().map(|t| t.label.clone()).collect();
        let sub_labels: Vec<String> = display
            .tabs
            .get(display.tab)
            .map(|t| t.subs.iter().map(|(_, l)| l.clone()).collect())
            .unwrap_or_default();
        let match_word = if display.match_count == 1 { "match" } else { "matches" };
        let search_line = if display.editing {
            format!("Search [/]: {}_   {} {match_word}", display.filter, display.match_count)
        } else if display.filter.is_empty() {
            format!("Search [/]: (type to filter)   {} {match_word}", display.match_count)
        } else {
            format!("Search [/]: {}   {} {match_word}", display.filter, display.match_count)
        };
        let checkbox = format!(
            "[{}] Can craft now only",
            if display.can_craft_only { "x" } else { " " }
        );
        let fav_box = match &display.selected {
            Some(d) => format!("[{}] Favorite", if d.favorite { "*" } else { " " }),
            None => "[ ] Favorite".to_string(),
        };
        // Detail lines from the structured detail view.
        let detail_w = layout.cols.saturating_sub(detail_col + 2).max(8);
        let mut detail_lines: Vec<(String, [u8; 4], bool)> = Vec::new();
        if let Some(d) = &display.selected {
            detail_lines.push((d.name.clone(), COL_ACCENT, true));
            let vcol = if d.can_craft { COL_GREEN } else { COL_RED };
            detail_lines.push((d.verdict.to_string(), vcol, false));
            if d.can_craft {
                detail_lines.push((format!("[Enter] Craft {}", d.name), COL_GREEN, true));
            } else {
                detail_lines.push((
                    format!("Craft: unavailable — {}", d.verdict),
                    COL_DIM,
                    false,
                ));
            }
            let push = |lines: &mut Vec<(String, [u8; 4], bool)>, s: String| {
                craft_wrap(lines, &s, detail_w, COL_FG, false);
            };
            push(
                &mut detail_lines,
                match &d.skill_used {
                    Some(skill) => format!("Primary skill: {skill}"),
                    None => "Primary skill: none".to_string(),
                },
            );
            if let Some(diff) = d.difficulty {
                push(&mut detail_lines, format!("Difficulty: {diff}"));
            }
            if let Some(t) = &d.time_text {
                push(&mut detail_lines, format!("Time to complete: {t}"));
            }
            push(
                &mut detail_lines,
                format!("Craftable in the dark?  {}", d.dark_text),
            );
            push(&mut detail_lines, format!("Nearby: {}", d.nearby));
            if !d.skills.is_empty() {
                detail_lines.push(("Skills required:".to_string(), COL_FG, true));
                for sk in &d.skills {
                    craft_wrap(
                        &mut detail_lines,
                        &format!("> {}", sk.text),
                        detail_w,
                        if sk.ok { COL_FG } else { COL_DIM },
                        false,
                    );
                }
            }
            if !d.tools.is_empty() {
                detail_lines.push(("Tools required:".to_string(), COL_FG, true));
                for t in &d.tools {
                    craft_wrap(
                        &mut detail_lines,
                        &format!("> {}", t.text),
                        detail_w,
                        if t.ok { COL_FG } else { COL_DIM },
                        false,
                    );
                }
            }
            if !d.components.is_empty() {
                detail_lines.push(("Components required:".to_string(), COL_FG, true));
                for c in &d.components {
                    craft_wrap(
                        &mut detail_lines,
                        &format!("> {}", c.text),
                        detail_w,
                        if c.ok { COL_FG } else { COL_DIM },
                        false,
                    );
                }
            }
            detail_lines.push((String::new(), COL_FG, false));
            detail_lines.push(("Recipe Result".to_string(), COL_ACCENT, true));
            push(&mut detail_lines, format!("Result: {}", d.name));
            if !d.description.is_empty() {
                for para in d.description.split('\n') {
                    if !para.trim().is_empty() {
                        craft_wrap(&mut detail_lines, para, detail_w, COL_FG, false);
                    }
                }
            }
            if !d.materials.is_empty() {
                push(
                    &mut detail_lines,
                    format!("Material: {}", d.materials.join(", ")),
                );
            }
            if let Some(v) = &d.volume_text {
                push(&mut detail_lines, format!("Volume: {v}"));
            }
            if let Some(w) = &d.weight_text {
                push(&mut detail_lines, format!("Weight: {w}"));
            }
            if let Some(l) = &d.length_text {
                push(&mut detail_lines, format!("Length: {l}"));
            }
            if let Some(c) = &d.category {
                push(&mut detail_lines, format!("Category: {c}"));
            }
            if let Some(price) = &d.price_text {
                push(&mut detail_lines, format!("Price: {price}"));
            }
            detail_lines.push((
                "Failure chance and learned state are not simulated.".to_string(),
                COL_DIM,
                false,
            ));
        }
        let detail_len = detail_lines.len();
        let max_scroll = detail_len.saturating_sub(page.max(1));
        if self.craft_detail_scroll > max_scroll {
            self.craft_detail_scroll = max_scroll;
        }
        let dscroll = self.craft_detail_scroll;

        let g = &mut self.grid;
        g.clear(COL_BG);
        if layout.cols >= 4 && layout.rows >= 8 {
            g.border(0, 0, layout.cols, layout.rows, COL_FG, COL_BG);
        }
        g.text_bold(2, 1, "Crafting (Modern)", COL_ACCENT, COL_BG);
        g.text(2, 2, &search_line, COL_DIM, COL_BG);
        for (i, x0, _) in Self::craft_modern_spans(&tab_labels, display.tab) {
            let label = &tab_labels[i];
            if i == display.tab {
                g.text_bold(x0, 3, &format!("[{label}]"), COL_ACCENT, COL_HILITE_BG);
            } else {
                g.text(x0, 3, &format!(" {label} "), COL_FG, COL_BG);
            }
        }
        for (i, x0, _) in Self::craft_modern_spans(&sub_labels, display.sub) {
            let label = &sub_labels[i];
            if i == display.sub {
                g.text_bold(x0, 4, &format!("[{label}]"), COL_ACCENT, COL_HILITE_BG);
            } else {
                g.text(x0, 4, &format!(" {label} "), COL_FG, COL_BG);
            }
        }
        g.text(2, 5, &checkbox, COL_FG, COL_BG);
        g.text(2 + checkbox.chars().count() + 2, 5, &fav_box, COL_FG, COL_BG);
        if let Some(d) = &display.selected {
            let vcol = if d.can_craft { COL_GREEN } else { COL_RED };
            let x = layout.cols.saturating_sub(2 + d.verdict.chars().count());
            g.text(x, 5, &d.verdict, vcol, COL_BG);
        }
        if layout.cols > 4 {
            let div: String = std::iter::repeat_n('─', layout.cols - 4).collect();
            g.text(2, 6, &div, COL_DIM, COL_BG);
        }
        for y in list_top..=list_bottom.min(layout.rows.saturating_sub(1)) {
            g.put(detail_col, y, '│', COL_DIM, COL_BG);
        }
        if let Some(msg) = &display.empty_message {
            g.text(2, list_top, msg, COL_DIM, COL_BG);
        }
        for (vi, row) in display.rows.iter().skip(top).take(page).enumerate() {
            let y = list_top + vi;
            match row {
                CraftDisplayRow::Heading {
                    label,
                    collapsed,
                    count,
                    ..
                } => {
                    let text = if *collapsed {
                        format!("[+] {label} ({count})")
                    } else {
                        format!("[-] {label}")
                    };
                    g.text(2, y, &text, COL_PINK, COL_BG);
                }
                CraftDisplayRow::Recipe(r) => {
                    let selected = r.ordinal == display.cursor;
                    let bg = if selected { COL_HILITE_BG } else { COL_BG };
                    if selected && detail_col > 3 {
                        g.fill_bg(1, y, detail_col - 2, 1, COL_HILITE_BG);
                    }
                    let marker = if selected { ">" } else { " " };
                    let star = if r.favorite { "★ " } else { "" };
                    let line = format!("{marker} {star}{}", r.name);
                    let name_w = detail_col.saturating_sub(4 + r.verdict.chars().count()).max(4);
                    let line: String = line.chars().take(name_w).collect();
                    let fg = if selected {
                        COL_ACCENT
                    } else if r.can_craft {
                        COL_FG
                    } else {
                        COL_DIM
                    };
                    g.text(2, y, &line, fg, bg);
                    let x = detail_col.saturating_sub(1 + r.verdict.chars().count());
                    g.text(x, y, &r.verdict, if r.can_craft { COL_GREEN } else { COL_DIM }, bg);
                }
            }
        }
        for (vi, (text, fg, bold)) in detail_lines.iter().skip(dscroll).take(page).enumerate() {
            let y = list_top + vi;
            if *bold {
                g.text_bold(detail_col + 2, y, text, *fg, COL_BG);
            } else {
                g.text(detail_col + 2, y, text, *fg, COL_BG);
            }
        }
        if layout.rows >= 6 {
            let keys = if display.editing {
                "Enter: apply filter    Esc: cancel"
            } else {
                "j/k move  / search  * favorite  Tab: category  Left/Right: subcategory  Enter: craft  Esc: back"
            };
            g.text(2, layout.rows - 3, keys, COL_DIM, COL_BG);
            g.text(
                2,
                layout.rows - 2,
                "Failure chances are not simulated.",
                COL_DIM,
                COL_BG,
            );
        }
        // The requirements menu (Joey 2026-12-08): a modal
        // panel over the crafting screen listing exactly
        // what is missing, grouped Skills / Materials /
        // Tools (/ Light), from the same verdict structure
        // the wire carries. Esc / Close / click dismisses.
        if display.requirements_open {
            if let Some(d) = &display.selected {
                let v = &d.verdict_view;
                let mut lines: Vec<(String, [u8; 4], bool)> = Vec::new();
                lines.push(("Requirements not met".to_string(), COL_ACCENT, true));
                lines.push((v.recipe_name.clone(), COL_FG, true));
                lines.push((v.verdict.clone(), COL_RED, false));
                for kind in [
                    CraftMissingKind::Skill,
                    CraftMissingKind::Material,
                    CraftMissingKind::Tool,
                    CraftMissingKind::Light,
                ] {
                    let entries: Vec<&CraftMissingEntry> =
                        v.missing.iter().filter(|m| m.kind == kind).collect();
                    if entries.is_empty() {
                        continue;
                    }
                    lines.push((kind.group_label().to_string(), COL_ACCENT, true));
                    for e in entries {
                        lines.push((format!("✗ {}", e.text), COL_RED, false));
                    }
                }
                lines.push((String::new(), COL_FG, false));
                lines.push(("[ Close ]   Esc: back".to_string(), COL_FG, true));
                let w = (layout.cols * 3 / 5).clamp(36, layout.cols.saturating_sub(4).max(36));
                let h = (lines.len() + 2).min(layout.rows.saturating_sub(2).max(3));
                let x0 = layout.cols.saturating_sub(w) / 2;
                let y0 = layout.rows.saturating_sub(h) / 2;
                let g = &mut self.grid;
                g.fill_bg(x0, y0, w, h, COL_BG);
                g.border(x0, y0, w, h, COL_ACCENT, COL_BG);
                for (i, (text, fg, bold)) in lines.iter().take(h.saturating_sub(2)).enumerate() {
                    let clipped: String = text.chars().take(w.saturating_sub(4)).collect();
                    if *bold {
                        g.text_bold(x0 + 2, y0 + 1 + i, &clipped, *fg, COL_BG);
                    } else {
                        g.text(x0 + 2, y0 + 1 + i, &clipped, *fg, COL_BG);
                    }
                }
            }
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
        // The visible list (Modern collapse / can-craft
        // applied) once built; the base list before that.
        match &self.craft_cache {
            Some((_, list, _, _)) => list.len(),
            None => self.craft_base_list().len(),
        }
    }

    /// Whether Crafting renders Modern (slice 3).
    fn craft_modern(&self) -> bool {
        self.effective_menu_style(MenuId::Crafting) == MenuStyle::Modern
    }

    /// The Modern section a recipe groups under: collapse
    /// key + heading label. Sections are (category,
    /// subcategory) pairs; the label is the subcategory
    /// alone inside a category tab, `CAT / SUB` when the
    /// list spans categories (search / favourites), and
    /// the subcategory alone for the wildcard category
    /// (its recipes are the nested/favourite variants —
    /// "NESTED", not "* / NESTED").
    fn craft_section_of(&self, r: &CraftRecipe) -> (String, String) {
        let cat = r.category.clone().unwrap_or_default();
        let sub = r.subcategory.clone().unwrap_or_default();
        let key = format!("sec:{cat}:{sub}");
        let spans = !self.craft_effective_filter().is_empty() || self.craft_is_favorite_tab();
        let label = if cat == "CC_*" || !spans {
            craft_sub_label(&cat, &sub)
        } else {
            format!("{} / {}", craft_cat_label(&cat), craft_sub_label(&cat, &sub))
        };
        (key, label)
    }

    /// Section sort order: category tab order, then
    /// subcategory order within the tab; unknown last.
    fn craft_section_order(&self, r: &CraftRecipe) -> (usize, usize) {
        let Some(index) = &self.craft_index else {
            return (usize::MAX, usize::MAX);
        };
        let cat = r.category.as_deref().unwrap_or("");
        let sub = r.subcategory.as_deref().unwrap_or("");
        let ti = index.tabs.iter().position(|t| t.id == cat).unwrap_or(usize::MAX);
        let si = index
            .tabs
            .get(ti)
            .and_then(|t| t.subs.iter().position(|(id, _)| id == sub))
            .unwrap_or(usize::MAX);
        (ti, si)
    }

    /// Fingerprint of the Modern display state that shapes
    /// the list (style, can-craft checkbox, collapsed
    /// sections when collapse can apply). 0 in Classic, so
    /// Classic's cache key is exactly its pre-slice-3 key
    /// plus a constant.
    fn craft_modern_fp(&self) -> u64 {
        if !self.craft_modern() {
            return 0;
        }
        let mut h: u64 = 0xcbf29ce484222325;
        let mix = |h: &mut u64, v: u64| {
            *h = (*h ^ v).wrapping_mul(0x100000001b3);
        };
        mix(&mut h, 1);
        mix(&mut h, self.craft_can_craft_only as u64);
        // Search overrides collapse: while a filter is
        // active the collapsed set cannot shape the list,
        // so it stays out of the fingerprint.
        if self.craft_effective_filter().is_empty() {
            let mut keys: Vec<&String> = self.craft_collapsed.iter().collect();
            keys.sort();
            for k in keys {
                for b in k.bytes().chain([0]) {
                    mix(&mut h, b as u64);
                }
            }
        }
        h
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
    /// fingerprint, inventory fingerprint, Modern-display
    /// fingerprint): rebuilt only when one of those
    /// changes, so a render pass costs the visible window,
    /// not a corpus scan. Also clamps the shared cursor
    /// into the list.
    ///
    /// Slice 3 Modern shaping, applied to the same base
    /// list Classic walks: the can-craft checkbox filters
    /// to requirement-met recipes, the list groups under
    /// (category, subcategory) sections in tab order
    /// (stable within a section, so the craftable-first
    /// tier survives inside each), and collapsed sections'
    /// recipes leave the visible list — unless a search
    /// filter is active, which overrides collapse (a
    /// hidden match defeats search). Classic's list is
    /// byte-for-byte its pre-slice-3 list.
    fn craft_ensure_list(&mut self, view: &UiView) -> &[usize] {
        let key = (
            self.craft_tab,
            self.craft_sub,
            self.craft_effective_filter(),
            self.craft_fav_fp(),
            craft_view_fp(view),
            self.craft_modern_fp(),
            self.craft_batch_recipe,
            self.craft_batch_size(),
        );
        let stale = self
            .craft_cache
            .as_ref()
            .map(|(k, _, _, _)| *k != key)
            .unwrap_or(true);
        if stale {
            let modern = self.craft_modern();
            let mut list = self.craft_base_list();
            if let Some(index) = self.craft_index.clone() {
                list.sort_by_key(|&ri| !craft_can_craft(&index.recipes[ri], view));
                if modern && self.craft_can_craft_only {
                    list.retain(|&ri| craft_can_craft(&index.recipes[ri], view));
                }
                if modern {
                    // Stable group-by-section.
                    let orders: Vec<(usize, usize)> = list
                        .iter()
                        .map(|&ri| self.craft_section_order(&index.recipes[ri]))
                        .collect();
                    let mut paired: Vec<((usize, usize), usize)> =
                        orders.into_iter().zip(list).collect();
                    paired.sort_by_key(|(o, _)| *o);
                    list = paired.into_iter().map(|(_, ri)| ri).collect();
                }
            }
            let match_count = list.len();
            // Display rows + collapse (Modern only; Classic
            // rows are built too so the cache shape is one
            // shape, but Classic never reads them).
            let collapse_active =
                modern && self.craft_effective_filter().is_empty();
            let mut rows: Vec<CraftDisplayRow> = Vec::new();
            let mut visible: Vec<usize> = Vec::new();
            if let Some(index) = self.craft_index.clone() {
                // Section counts before collapse.
                let mut counts: HashMap<String, usize> = HashMap::new();
                for &ri in &list {
                    let (k, _) = self.craft_section_of(&index.recipes[ri]);
                    *counts.entry(k).or_default() += 1;
                }
                let mut current: Option<String> = None;
                for &ri in &list {
                    let r = &index.recipes[ri];
                    let (k, label) = self.craft_section_of(r);
                    if current.as_deref() != Some(k.as_str()) {
                        let collapsed =
                            collapse_active && self.craft_collapsed.contains(&k);
                        rows.push(CraftDisplayRow::Heading {
                            count: counts.get(&k).copied().unwrap_or(0),
                            key: k.clone(),
                            label,
                            collapsed,
                        });
                        current = Some(k.clone());
                    }
                    let collapsed =
                        collapse_active && self.craft_collapsed.contains(&k);
                    if collapsed {
                        continue;
                    }
                    // Slice 2: the batch recipe's row
                    // verdict is batch-scaled, matching
                    // detail/execution (no Modern batch
                    // widget — interim, declared).
                    let req = if self.craft_batch_recipe == Some(ri) {
                        craft_requirements_batch(r, view, self.craft_batch_size())
                    } else {
                        craft_requirements(r, view)
                    };
                    rows.push(CraftDisplayRow::Recipe(CraftRowView {
                        ordinal: visible.len(),
                        recipe_id: r.id.clone(),
                        name: r.result_name.clone(),
                        skill_used: r.skill_used.clone(),
                        difficulty: r.difficulty,
                        time_text: r.time_seconds.map(fmt_craft_duration),
                        can_craft: req.can_craft,
                        verdict: req.verdict,
                        favorite: self.craft_favorites.contains(&r.id),
                    }));
                    visible.push(ri);
                }
            }
            if modern {
                list = visible;
            }
            // A toggle captured the cursor recipe: follow it
            // if still visible; if its section collapsed (or
            // the can-craft filter hid it) the numeric
            // cursor stands and the clamp below lands it on
            // the next visible row, never a hidden one.
            if let Some(ri) = self.craft_cursor_restore.take() {
                if let Some(pos) = list.iter().position(|&x| x == ri) {
                    self.cursor = pos;
                }
            }
            // Batch mode: the cursor is the batch size
            // (0..50), not a list ordinal — never clamp it
            // against the recipe list underneath.
            if self.craft_batch_recipe.is_none() {
                let len = list.len();
                if len == 0 {
                    self.cursor = 0;
                } else if self.cursor >= len {
                    self.cursor = len - 1;
                }
            }
            self.craft_cache = Some((key, list, rows, match_count));
        }
        &self.craft_cache.as_ref().unwrap().1
    }

    /// The selected recipe (index into the crafting
    /// corpus), if the visible list has one. The execution
    /// path's selection read.
    pub fn craft_selected_recipe(&mut self, view: &UiView) -> Option<CraftRecipe> {
        // Batch mode: the sized recipe, whatever the
        // batch cursor (size) is.
        if let Some(ri) = self.craft_batch_recipe {
            return self
                .craft_index
                .as_ref()
                .and_then(|index| index.recipes.get(ri).cloned());
        }
        let cursor = self.cursor;
        let ri = self.craft_ensure_list(view).get(cursor).copied()?;
        self.craft_index
            .as_ref()
            .and_then(|index| index.recipes.get(ri).cloned())
    }

    /// Batch size (slice 2): cursor+1 in batch mode
    /// (CDDA `batch_size = line + 1`, capped at the 50
    /// batch lines), else 1. The execution path
    /// (`confirm_craft`) reads exactly this.
    pub fn craft_batch_size(&self) -> usize {
        if self.craft_batch_recipe.is_some() {
            (self.cursor + 1).min(50)
        } else {
            1
        }
    }

    /// Whether batch mode is up (slice 2).
    pub fn craft_in_batch(&self) -> bool {
        self.craft_batch_recipe.is_some()
    }

    /// Toggle batch mode (`b`, CDDA CYCLE_BATCH): entering
    /// sizes the cursor recipe (cursor resets to batch 1,
    /// CDDA's recalc line=0); leaving restores the recipe
    /// list with the cursor back on that recipe (CDDA
    /// keepline). No turn either way.
    fn craft_toggle_batch(&mut self, view: &UiView) -> bool {
        if let Some(ri) = self.craft_batch_recipe.take() {
            self.craft_cursor_restore = Some(ri);
            self.craft_cache = None;
            self.craft_detail_scroll = 0;
            let _ = self.craft_ensure_list(view);
            return true;
        }
        let cursor = self.cursor;
        let Some(ri) = self.craft_ensure_list(view).get(cursor).copied() else {
            return false;
        };
        self.craft_batch_recipe = Some(ri);
        self.cursor = 0;
        self.craft_list_top = 0;
        self.craft_detail_scroll = 0;
        self.craft_cache = None;
        true
    }

    /// Whether filter entry is open (slice 3: Enter
    /// commits the filter while editing, crafts otherwise
    /// — the world intercept keys off this).
    pub fn craft_editing(&self) -> bool {
        self.craft_edit.is_some()
    }

    /// Whether the Modern requirements menu is open over
    /// the crafting menu.
    pub fn craft_requirements_open(&self) -> bool {
        self.craft_requirements_open
    }

    /// Open the Modern requirements menu (an attempt with
    /// unmet requirements — the world calls this from
    /// `confirm_craft`'s refusal path, Modern only).
    /// Returns true when it opened.
    pub fn open_craft_requirements(&mut self) -> bool {
        if self.state != UiState::Crafting || !self.craft_modern() {
            return false;
        }
        if self.craft_requirements_open {
            return false;
        }
        self.craft_requirements_open = true;
        true
    }

    /// Dismiss the requirements menu back to crafting
    /// (Esc / Enter / q / Close / click-outside). The
    /// cursor never moved while it was open.
    pub fn close_craft_requirements(&mut self) -> bool {
        if !self.craft_requirements_open {
            return false;
        }
        self.craft_requirements_open = false;
        true
    }

    /// The cursor recipe's requirements verdict — the
    /// structure the wire publishes before its UiFrame
    /// while Crafting is open (Joey: "just send over the
    /// wire requirements met or not"). None when no recipe
    /// is selected (empty list).
    pub fn craft_verdict_view(&mut self, view: &UiView) -> Option<CraftVerdictView> {
        if self.state != UiState::Crafting {
            return None;
        }
        let r = self.craft_selected_recipe(view)?;
        let req = craft_requirements_batch(&r, view, self.craft_batch_size());
        Some(CraftVerdictView {
            recipe_id: r.id.clone(),
            recipe_name: r.result_name.clone(),
            met: req.can_craft,
            verdict: req.verdict.clone(),
            missing: req.missing_entries.clone(),
            requirements_open: self.craft_requirements_open,
        })
    }

    /// The effective filter text (edit buffer while
    /// typing, else the committed filter).
    pub fn craft_filter_text(&self) -> String {
        self.craft_effective_filter()
    }

    /// The Modern can-craft checkbox state.
    pub fn craft_can_craft_only(&self) -> bool {
        self.craft_can_craft_only
    }

    /// Toggle the Modern can-craft checkbox. Modern
    /// Crafting only; view state, no turn. The cursor
    /// recipe is captured so it is followed if it stays
    /// visible.
    pub fn toggle_craft_can_craft_only(&mut self, view: &UiView) -> bool {
        if self.craft_in_batch() {
            return false;
        }
        if self.state != UiState::Crafting || !self.craft_modern() {
            return false;
        }
        let cursor = self.cursor;
        self.craft_cursor_restore =
            self.craft_ensure_list(view).get(cursor).copied();
        self.craft_can_craft_only = !self.craft_can_craft_only;
        self.craft_cache = None;
        true
    }

    /// Whether a Modern crafting section is collapsed.
    pub fn craft_section_collapsed(&self, key: &str) -> bool {
        self.craft_collapsed.contains(key)
    }

    /// Toggle a Modern crafting section collapsed/expanded
    /// (the clickable [-]/[+] heading). Modern Crafting
    /// only, inert while a search filter overrides
    /// collapse. View state, no turn.
    pub fn toggle_craft_section(&mut self, key: &str, view: &UiView) -> bool {
        if self.craft_in_batch() {
            return false;
        }
        if self.state != UiState::Crafting || !self.craft_modern() {
            return false;
        }
        if !self.craft_effective_filter().is_empty() {
            return false;
        }
        let cursor = self.cursor;
        self.craft_cursor_restore =
            self.craft_ensure_list(view).get(cursor).copied();
        if !self.craft_collapsed.remove(key) {
            self.craft_collapsed.insert(key.to_string());
        }
        self.craft_cache = None;
        true
    }

    /// Select a category tab by index (the Modern tab
    /// click; the same assignment Classic's grid tab click
    /// makes). No turn.
    pub fn select_craft_tab(&mut self, tab: usize) -> bool {
        if self.craft_in_batch() {
            return false;
        }
        let n = self.craft_index.as_ref().map_or(0, |i| i.tabs.len());
        if tab >= n || tab == self.craft_tab {
            return false;
        }
        self.craft_tab = tab;
        self.craft_sub = 0;
        self.cursor = 0;
        self.craft_detail_scroll = 0;
        self.craft_list_top = 0;
        self.craft_cache = None;
        true
    }

    /// Select a subcategory tab by index (the Modern
    /// subtab click; Classic's grid subtab click shape).
    /// No turn.
    pub fn select_craft_sub(&mut self, sub: usize) -> bool {
        if self.craft_in_batch() {
            return false;
        }
        let n = self
            .craft_index
            .as_ref()
            .and_then(|i| i.tabs.get(self.craft_tab))
            .map_or(0, |t| t.subs.len());
        if sub >= n || sub == self.craft_sub {
            return false;
        }
        self.craft_sub = sub;
        self.cursor = 0;
        self.craft_detail_scroll = 0;
        self.craft_list_top = 0;
        self.craft_cache = None;
        true
    }

    /// Select a visible-list row by ordinal (the Modern
    /// row click: mouse-first selection). No turn.
    pub fn select_craft_row(&mut self, ordinal: usize, view: &UiView) -> bool {
        if self.craft_in_batch() {
            return false;
        }
        let len = self.craft_ensure_list(view).len();
        if ordinal >= len || ordinal == self.cursor {
            return false;
        }
        self.cursor = ordinal;
        self.craft_detail_scroll = 0;
        true
    }

    /// The Modern crafting display model (slice 3): tabs,
    /// search, grouped rows, detail — one build for the
    /// Blitz document and the grid fallback.
    pub fn craft_display(&mut self, view: &UiView) -> CraftDisplay {
        let _ = self.craft_ensure_list(view);
        let (rows, match_count) = match &self.craft_cache {
            Some((_, _, rows, mc)) => (rows.clone(), *mc),
            None => (Vec::new(), 0),
        };
        let tabs = self
            .craft_index
            .as_ref()
            .map(|i| i.tabs.clone())
            .unwrap_or_default();
        let batch = self.craft_batch_size();
        let selected = self.craft_selected_recipe(view).map(|r| {
            let req = craft_requirements_batch(&r, view, batch);
            let dark_text = if r.flags.iter().any(|f| f == "BLIND_EASY") {
                "Easy"
            } else if r.flags.iter().any(|f| f == "BLIND_HARD") {
                "Hard"
            } else {
                "Impossible"
            };
            CraftDetailView {
                recipe_id: r.id.clone(),
                name: r.result_name.clone(),
                description: r.description.clone(),
                skill_used: r.skill_used.clone(),
                difficulty: r.difficulty,
                // Batch-scaled (linear, declared in
                // craft_requirements_batch): existing
                // Modern fields stay truthful while `b`
                // sizes a batch; no batch label/widget is
                // added to Modern (interim).
                time_text: r
                    .time_seconds
                    .map(|t| fmt_craft_duration(t * batch as i64)),
                dark_text,
                nearby: view.craft_have.get(&r.result).copied().unwrap_or(0),
                verdict: req.verdict.clone(),
                can_craft: req.can_craft,
                favorite: self.craft_favorites.contains(&r.id),
                skills: req.skills.clone(),
                components: req.components.clone(),
                tools: req.tools.clone(),
                missing: req.missing.clone(),
                verdict_view: CraftVerdictView {
                    recipe_id: r.id.clone(),
                    recipe_name: r.result_name.clone(),
                    met: req.can_craft,
                    verdict: req.verdict.clone(),
                    missing: req.missing_entries.clone(),
                    requirements_open: self.craft_requirements_open,
                },
                materials: r.materials.clone(),
                volume_text: r.volume_ml.map(fmt_craft_volume),
                weight_text: r.weight_g.map(fmt_craft_weight),
                length_text: r.length_mm.map(fmt_craft_length),
                category: r.item_category.clone(),
                price_text: r.price_cents.map(|p| {
                    let sign = if p < 0 { "-" } else { "" };
                    format!("{sign}${}.{:02}", p.abs() / 100, p.abs() % 100)
                }),
            }
        });
        let empty_message = if match_count > 0 {
            None
        } else if self.craft_index.is_none() {
            Some("(recipe data not loaded)".to_string())
        } else if self.craft_can_craft_only && self.craft_modern() {
            Some("no craftable recipes here — uncheck 'Can craft now only'".to_string())
        } else if !self.craft_effective_filter().is_empty() {
            Some("no recipes match the filter".to_string())
        } else if self.craft_is_favorite_tab() {
            Some("no favourite recipes — * marks the selected recipe".to_string())
        } else {
            Some("(no recipes)".to_string())
        };
        CraftDisplay {
            tabs,
            tab: self.craft_tab,
            sub: self.craft_sub,
            filter: self.craft_effective_filter(),
            editing: self.craft_edit.is_some(),
            match_count,
            can_craft_only: self.craft_can_craft_only,
            rows,
            cursor: self.cursor,
            selected,
            requirements_open: self.craft_requirements_open,
            empty_message,
        }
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
        let selected = match self.craft_batch_recipe {
            Some(ri) => Some(ri),
            None => {
                let cursor = self.cursor;
                self.craft_ensure_list(view).get(cursor).copied()
            }
        };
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
        let selected = match self.craft_batch_recipe {
            Some(ri) => Some(ri),
            None => {
                let cursor = self.cursor;
                self.craft_ensure_list(view).get(cursor).copied()
            }
        };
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
    /// `*` toggles a favourite, Enter crafts (intercepted
    /// by the world — `confirm_craft` — before this handler
    /// sees it, except while filter entry is active, where
    /// Enter commits the filter). While filter entry is active
    /// every printable key edits the buffer instead.
    fn apply_craft_key(&mut self, key_code: i32, view: &UiView) -> bool {
        // The requirements menu is modal: Esc / Enter / q
        // dismisses it back to crafting (cursor intact);
        // every other key is swallowed so the cursor and
        // filter cannot move underneath it.
        if self.craft_requirements_open {
            let dismiss = key_code == KEY_ESCAPE
                || key_code == KEY_ENTER
                || char::from_u32(key_code as u32) == Some('q');
            if dismiss {
                self.craft_requirements_open = false;
            }
            return true;
        }
        let len = if self.craft_in_batch() {
            50
        } else {
            self.craft_ensure_list(view).len()
        };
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
                // CDDA QUIT leaves crafting entirely, batch
                // mode included (crafting_gui.cpp).
                self.craft_batch_recipe = None;
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_TAB => {
                if self.craft_in_batch() {
                    // Declared bounded deviation: CDDA
                    // cycles the tab underneath the batch
                    // list; the sim keeps batch sizing modal
                    // (b/Esc/f leave it).
                    return false;
                }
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
            k if k == KEY_LEFT => {
                return !self.craft_in_batch() && self.craft_step_sub(-1)
            }
            k if k == KEY_RIGHT => {
                return !self.craft_in_batch() && self.craft_step_sub(1)
            }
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
            // Enter crafts — the world intercepts it
            // (`confirm_craft`, slice 3) before this handler;
            // a bare Ui treats it as a no-op.
            k if k == KEY_ENTER => return false,
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        match ch {
            'q' => {
                self.craft_batch_recipe = None;
                self.state = UiState::Gameplay;
                true
            }
            // CDDA LEFT/RIGHT in batch mode: inert
            // (crafting_gui.cpp `if( batch ) continue`).
            'h' if !self.craft_in_batch() => self.craft_step_sub(-1),
            'l' if !self.craft_in_batch() => self.craft_step_sub(1),
            'k' => self.craft_move(-1, len),
            'j' => self.craft_move(1, len),
            // CYCLE_BATCH (`b`): toggle batch sizing.
            'b' => self.craft_toggle_batch(view),
            // RELATED_RECIPES (`L`): inert in batch mode
            // (bounded; b exits batch first).
            'L' if !self.craft_in_batch() => self.open_related(view),
            'f' | '/' => {
                // CDDA FILTER exits batch selection first.
                if self.craft_in_batch() {
                    self.craft_toggle_batch(view);
                }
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
        if self.craft_modern() {
            return self.apply_craft_click_modern(x, y, view);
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
            let len = if self.craft_in_batch() {
                50
            } else {
                self.craft_ensure_list(view).len()
            };
            let idx = self.craft_list_top + (cy - CRAFT_LIST_TOP);
            if idx < len && idx != self.cursor {
                self.cursor = idx;
                self.craft_detail_scroll = 0;
                return true;
            }
        }
        false
    }

    /// Modern crafting grid click hit-test (slice 3),
    /// sharing geometry with `render_crafting_modern`:
    /// search row opens filter entry, tab/subtab rows
    /// select, the checkbox row toggles can-craft /
    /// favourite, heading lines toggle collapse, recipe
    /// lines select. Clicking never crafts — Enter (and
    /// the Blitz Craft button, which sends Enter) is the
    /// execution path.
    fn apply_craft_click_modern(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        // Requirements menu open: any grid click dismisses
        // it (Close and click-outside are the same gesture
        // in the grid fallback; the Blitz document keeps
        // panel clicks inert and only Close/backdrop
        // dismiss — named simplification).
        if self.craft_requirements_open {
            self.craft_requirements_open = false;
            return true;
        }
        let layout = self.layout();
        let cx = x as usize / layout.cell_w.max(1) as usize;
        let cy = y as usize / layout.cell_h.max(1) as usize;
        let display = self.craft_display(view);
        match cy {
            2 => {
                if self.craft_edit.is_none() {
                    self.craft_edit = Some(self.craft_filter.clone());
                    return true;
                }
                false
            }
            3 => {
                let labels: Vec<String> =
                    display.tabs.iter().map(|t| t.label.clone()).collect();
                for (i, x0, x1) in Self::craft_modern_spans(&labels, display.tab) {
                    if cx >= x0 && cx < x1 {
                        return self.select_craft_tab(i);
                    }
                }
                false
            }
            4 => {
                let labels: Vec<String> = display
                    .tabs
                    .get(display.tab)
                    .map(|t| t.subs.iter().map(|(_, l)| l.clone()).collect())
                    .unwrap_or_default();
                for (i, x0, x1) in Self::craft_modern_spans(&labels, display.sub) {
                    if cx >= x0 && cx < x1 {
                        return self.select_craft_sub(i);
                    }
                }
                false
            }
            5 => {
                let checkbox_w = "[ ] Can craft now only".chars().count();
                if cx >= 2 && cx < 2 + checkbox_w {
                    return self.toggle_craft_can_craft_only(view);
                }
                let fav_x = 2 + checkbox_w + 2;
                if cx >= fav_x && cx < fav_x + "[ ] Favorite".chars().count() {
                    return self.craft_toggle_favorite(view);
                }
                false
            }
            _ => {
                let list_top = 7usize;
                let list_bottom = layout.rows.saturating_sub(4);
                if cy < list_top || cy > list_bottom {
                    return false;
                }
                if cx >= self.craft_modern_detail_col(&layout) {
                    return false;
                }
                let line = self.craft_list_top + (cy - list_top);
                match display.rows.get(line) {
                    Some(CraftDisplayRow::Heading { key, .. }) => {
                        let key = key.clone();
                        self.toggle_craft_section(&key, view)
                    }
                    Some(CraftDisplayRow::Recipe(r)) => {
                        let ordinal = r.ordinal;
                        self.select_craft_row(ordinal, view)
                    }
                    None => false,
                }
            }
        }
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
        // Batch mode (slice 2): size + linear batch time
        // (no batch_time_factors in defs — declared in
        // craft_requirements_batch; CDDA prints "Batch
        // time savings" here when the recipe has factors).
        let batch = if self.craft_batch_recipe == Some(recipe_idx) {
            self.craft_batch_size()
        } else {
            1
        };
        if self.craft_batch_recipe == Some(recipe_idx) {
            line(&mut out, format!("Batch: x{batch}"), COL_FG);
            if let Some(t) = r.time_seconds {
                line(
                    &mut out,
                    format!(
                        "Batch time to complete: {}",
                        fmt_craft_duration(t * batch as i64)
                    ),
                    COL_FG,
                );
            }
        }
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
        // The skill model (Joey 2026-12-08): the player's
        // level against the requirement, have-vs-need.
        for sk in &craft_requirements(r, view).skills {
            line(
                &mut out,
                format!("Your skill: {}", sk.text),
                if sk.ok { COL_FG } else { COL_DIM },
            );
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
        // Requirement lines from the one evaluation
        // (slice 3): same texts the Modern pane shows,
        // cumulative-allocation have-counts.
        let req = craft_requirements_batch(r, view, batch);
        if !req.tools.is_empty() {
            out.push(("Tools required:".to_string(), COL_FG, true));
            for t in &req.tools {
                line(
                    &mut out,
                    format!("> {}", t.text),
                    if t.ok { COL_FG } else { COL_DIM },
                );
            }
        }
        if !req.components.is_empty() {
            out.push(("Components required:".to_string(), COL_FG, true));
            for c in &req.components {
                line(
                    &mut out,
                    format!("> {}", c.text),
                    if c.ok { COL_FG } else { COL_DIM },
                );
            }
        }
        out.push((String::new(), COL_FG, false));
        out.push(("Recipe Result".to_string(), COL_ACCENT, true));
        line(
            &mut out,
            if batch > 1 {
                format!("Result: {} x{batch}", r.result_name)
            } else {
                format!("Result: {}", r.result_name)
            },
            COL_FG,
        );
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

    /// MessageLog (Lane M1 scroll model, Lane P6 parity
    /// render): CDDA's history dialog (messages.cpp) — full
    /// height, spanning the width between the side panels
    /// (here: up to the sidebar's first column; the rest of
    /// the row stays clear, showing the sidebar beneath in
    /// CDDA and nothing in the sim's full-frame publish).
    /// Untitled border; each message carries its game
    /// time-of-day stamp in a light-blue column, folded
    /// text coloured by message class, and ┌│└ brackets
    /// grouping messages that share a timestamp. The
    /// footer prints ON the bottom border row, exactly as
    /// upstream: the filter affordance, or `< filter >`
    /// while a filter is set. Newest at the bottom
    /// (LOG_FLOW new_bottom); `scroll_up` pages toward the
    /// oldest lines.
    fn render_messages(&mut self, view: &UiView, layout: &Layout) {
        if self.modern_remaining() {
            return self.render_messages_modern(view, layout);
        }
        let width = self.log_width();
        let rows = layout.rows;
        let page = self.log_page_rows();
        let lines = self.log_display_lines(view);
        let total = lines.len();
        let max_up = total.saturating_sub(page);
        let up = self.scroll_up.min(max_up);
        let end = total - up;
        let start = end.saturating_sub(page);
        let g = &mut self.grid;
        g.clear(COL_BG);
        if width >= 2 && rows >= 2 {
            g.border(0, 0, width, rows, COL_DIM, COL_BG);
        }
        if total == 0 {
            g.text(2, 1, "(no messages yet)", COL_DIM, COL_BG);
        }
        for (i, line) in lines[start..end].iter().enumerate() {
            let y = 1 + i;
            if y + 1 >= rows {
                break;
            }
            if let Some(time) = &line.time {
                // Right-aligned, its right edge at column
                // 12 (the 11-wide stamp field at 1..12,
                // messages.cpp's right_print geometry).
                let tx = 12usize.saturating_sub(time.chars().count());
                g.text(tx, y, time, COL_LIGHT_BLUE, COL_BG);
            }
            if line.bracket != ' ' {
                g.put(11, y, line.bracket, COL_DIM, COL_BG);
            }
            draw_cells(g, 13, y, &line.cells, COL_BG);
        }
        // Footer on the bottom border row (show()'s print):
        // left-aligned at column 1 in the border colour; a
        // set filter prints its text in the filter colour.
        if rows >= 1 && width >= 4 && self.log_filter_edit.is_none() {
            if self.log_filter.is_empty() {
                g.text(
                    1,
                    rows - 1,
                    "< Press f, F, or / to filter, r or R to reset >",
                    COL_DIM,
                    COL_BG,
                );
            } else {
                g.text(
                    1,
                    rows - 1,
                    &format!("< {} >", self.log_filter),
                    COL_DIM,
                    COL_BG,
                );
                g.text(3, rows - 1, &self.log_filter.clone(), COL_LIGHT_GREEN, COL_BG);
            }
        }
        // Filter help window (while the input is open): a
        // bordered box spanning the dialog's full width,
        // bottom-anchored over the dialog's last rows, the
        // help text inside and the input line on its bottom
        // border row ("< " at column 1, " >" at the right).
        if let Some(edit) = &self.log_filter_edit {
            if width > 8 && rows > 8 {
                let folded = fold_cells(&filter_help_cells(), width - 2);
                let hh = folded.len() + 2;
                let hy = rows - hh;
                g.border(0, hy, width, hh, COL_DIM, COL_BG);
                for r in 0..folded.len() {
                    let y = hy + 1 + r;
                    for x in 1..width - 1 {
                        g.put(x, y, ' ', COL_BG, COL_BG);
                    }
                    draw_cells(g, 1, y, &folded[r], COL_BG);
                }
                let y = rows - 1;
                g.text(1, y, "< ", COL_DIM, COL_BG);
                g.text(3, y, edit, COL_LIGHT_GREEN, COL_BG);
                if width >= 5 {
                    g.text(width - 3, y, " >", COL_DIM, COL_BG);
                }
            }
        }
    }

    /// MessageLog Modern mirror (slice 6): search box
    /// over the same filtered, coalesced, timestamped
    /// lines Classic shows; click Search to edit the
    /// filter, [Clear] resets, scroll buttons + wheel +
    /// keys scroll. Same predicate, same messages.
    fn render_messages_modern(&mut self, view: &UiView, layout: &Layout) {
        let width = self.log_width();
        let rows = layout.rows;
        let lines = self.log_display_lines(view);
        let total = lines.len();
        let page = rows.saturating_sub(6).max(1);
        let max_up = total.saturating_sub(page);
        let up = self.scroll_up.min(max_up);
        let end = total - up;
        let start = end.saturating_sub(page);
        let shown = self.log_filter_edit.clone().unwrap_or_else(|| self.log_filter.clone());
        let matches = self.log_match_count(view);
        let g = &mut self.grid;
        g.clear(COL_BG);
        if width >= 2 && rows >= 2 {
            g.border(0, 0, width, rows, COL_DIM, COL_BG);
        }
        g.text_bold(2, 1, "Message log (Modern)", COL_ACCENT, COL_BG);
        g.text(
            2,
            2,
            &format!("Search: {shown}   ({matches} matches)   [Clear]"),
            COL_FG,
            COL_BG,
        );
        if total == 0 {
            g.text(2, 4, "(no messages yet)", COL_DIM, COL_BG);
        }
        for (i, line) in lines[start..end].iter().enumerate() {
            let y = 4 + i;
            if y + 2 >= rows {
                break;
            }
            if let Some(time) = &line.time {
                let tx = 12usize.saturating_sub(time.chars().count());
                g.text(tx, y, time, COL_LIGHT_BLUE, COL_BG);
            }
            if line.bracket != ' ' {
                g.put(11, y, line.bracket, COL_DIM, COL_BG);
            }
            draw_cells(g, 13, y, &line.cells, COL_BG);
        }
        if rows >= 2 {
            g.text(2, rows - 2, "[Scroll up] [Scroll down]", COL_DIM, COL_BG);
            g.text(2, rows - 1, "Esc: close", COL_DIM, COL_BG);
        }
    }

    /// Transfer window rect (grid cells): the Pickup
    /// geometry for all three transfer states — full
    /// width, rows 10..34 of 45.
    fn transfer_win(&self, layout: &Layout) -> (usize, usize, usize, usize) {
        (
            layout.rows * 10 / 45,
            0,
            layout.rows * 34 / 45,
            layout.cols - 1,
        )
    }

    /// Panel column spans: (left_x, left_right, right_x,
    /// right_right) — MY INVENTORY left, GROUND right.
    fn transfer_panels(
        &self,
        win: (usize, usize, usize, usize),
    ) -> (usize, usize, usize, usize) {
        let (_t, l, _b, r) = win;
        let mid = (l + r) / 2;
        (l + 2, mid.saturating_sub(2), mid + 2, r.saturating_sub(2))
    }

    fn transfer_title(&self, side: TransferSide) -> String {
        let name = match side {
            TransferSide::Inventory => "MY INVENTORY",
            TransferSide::Ground => "GROUND",
        };
        format!(
            "< {name}: {} >",
            INVENTORY_TABS[self.transfer_cat[side.index()]]
        )
    }

    /// First visible ordinal of a panel's list (cursor
    /// kept in the page; shared by renderer and click).
    fn transfer_top(&self, side: TransferSide, page: usize) -> usize {
        let cursor = self.transfer_cursor[side.index()];
        if page == 0 || cursor < page {
            0
        } else {
            cursor + 1 - page
        }
    }

    /// FO4 footer text (grid mirror): the explicit amount
    /// option appears only while a stack is selected —
    /// visible before any transfer click (Joey 2026-12-09).
    fn transfer_footer(&self, view: &UiView) -> String {
        match self.transfer_selected(view) {
            Some((side, _src, row)) if row.count > 1 => {
                let verb = match side {
                    TransferSide::Ground => "TAKE",
                    TransferSide::Inventory => "DROP",
                };
                format!(
                    "[TRANSFER]   [{verb} AMOUNT...]   [TAKE ALL]   [SORT]   [EXIT]"
                )
            }
            _ => "[TRANSFER]   [TAKE ALL]   [SORT]   [EXIT]".to_string(),
        }
    }

    /// Amount popup lines (grid mirror), shared by the
    /// renderer and the click handler so their geometry
    /// cannot drift.
    fn transfer_prompt_lines(prompt: &TransferPrompt) -> [String; 4] {
        [
            format!("{} amount: {}", prompt.verb(), prompt.name),
            format!("Amount: [ {} / {} ]", prompt.qty, prompt.count),
            "[-] [+]   [1] [Half] [All]".to_string(),
            format!("[{} {}]   [Cancel]", prompt.verb(), prompt.qty),
        ]
    }

    /// FO4 transfer screen, grid mirror: two flat panels
    /// over the world, category arrows at the titles,
    /// selected-item detail along the bottom, FO4 footer.
    /// The Blitz document is primary; this mirrors it so
    /// the equivalence gate drives it headless.
    fn render_transfer_modern(&mut self, view: &UiView, layout: &Layout) {
        self.render_gameplay(view, layout);
        let win = self.transfer_win(layout);
        let (t, l, b, r) = win;
        {
            let g = &mut self.grid;
            if r > l && b > t {
                g.fill_bg(l, t, r - l + 1, b - t + 1, COL_BG);
                g.border(l, t, r - l + 1, b - t + 1, COL_FG, COL_BG);
            }
        }
        let (lx, lr, rx, rr) = self.transfer_panels(win);
        let list_top = t + 3;
        let list_bottom = b.saturating_sub(5);
        let page = list_bottom.saturating_sub(list_top) + 1;
        for side in [TransferSide::Inventory, TransferSide::Ground] {
            let (px, pr) = match side {
                TransferSide::Inventory => (lx, lr),
                TransferSide::Ground => (rx, rr),
            };
            let focused = self.transfer_focus == side;
            let title = self.transfer_title(side);
            let rows = self.transfer_rows(view, side);
            let src = self.transfer_source(view, side);
            let top = self.transfer_top(side, page);
            let cursor = self.transfer_cursor[side.index()];
            let g = &mut self.grid;
            let title_fg = if focused { COL_ACCENT } else { COL_DIM };
            g.text_bold(px, t + 1, &title, title_fg, COL_BG);
            if rows.is_empty() {
                g.text(px + 2, list_top, "(empty)", COL_DIM, COL_BG);
            }
            for (i, &src_i) in rows.iter().enumerate().skip(top).take(page) {
                let Some(row) = src.get(src_i) else { continue };
                let y = list_top + (i - top);
                let selected = i == cursor;
                let bg = if selected && focused {
                    COL_HILITE_BG
                } else {
                    COL_BG
                };
                if selected && focused && pr > px {
                    g.fill_bg(px, y, pr - px + 1, 1, COL_HILITE_BG);
                }
                let marker = if selected { ">" } else { " " };
                let mut line = format!("{marker} {}", row.name);
                if row.count > 1 {
                    line.push_str(&format!(" ({})", row.count));
                }
                if row.worn {
                    line.push_str(" [worn]");
                }
                if row.wielded {
                    line.push_str(" [wielded]");
                }
                let wv = format!("{:.2} kg", row.weight_g as f64 * row.count as f64 / 1000.0);
                let name_w = pr
                    .saturating_sub(px)
                    .saturating_sub(wv.chars().count() + 1)
                    .max(4);
                let line: String = line.chars().take(name_w).collect();
                let fg = if selected && focused { COL_ACCENT } else { COL_FG };
                g.text(px, y, &line, fg, bg);
                let x = pr.saturating_sub(wv.chars().count());
                g.text(x, y, &wv, COL_DIM, bg);
            }
        }
        // Capacity under the left panel (FO4's weight line),
        // sort mode under the right.
        {
            let g = &mut self.grid;
            g.text(
                lx,
                b - 4,
                &format!(
                    "Weight {:.1}/{:.1} lbs",
                    lbs(view.carried_weight_g),
                    lbs(view.weight_capacity_g)
                ),
                COL_DIM,
                COL_BG,
            );
            g.text(
                rx,
                b - 4,
                &format!("Sort: {}", self.transfer_sort.name()),
                COL_DIM,
                COL_BG,
            );
            for y in (t + 1)..b {
                g.put((l + r) / 2, y, '│', COL_DIM, COL_BG);
            }
        }
        // Selected-item detail along the bottom.
        if let Some((_side, _src, row)) = self.transfer_selected(view) {
            let g = &mut self.grid;
            let mut name = row.name.clone();
            if row.count > 1 {
                name.push_str(&format!(" ({})", row.count));
            }
            let desc: String = row
                .description
                .chars()
                .take(r.saturating_sub(l + name.chars().count() + 6))
                .collect();
            g.text_bold(l + 2, b - 3, &name, COL_ACCENT, COL_BG);
            if !desc.is_empty() {
                g.text(
                    l + 4 + name.chars().count(),
                    b - 3,
                    &desc,
                    COL_FG,
                    COL_BG,
                );
            }
            let mut stats = format!(
                "Weight {:.2} kg   Volume {:.2} L",
                row.weight_g as f64 / 1000.0,
                litres(row.volume_ml)
            );
            if let Some(price) = row.price_cents {
                stats.push_str(&format!(
                    "   Value ${}.{:02}",
                    price.abs() / 100,
                    price.abs() % 100
                ));
            }
            g.text(l + 2, b - 2, &stats, COL_DIM, COL_BG);
        }
        // FO4 footer on the border row.
        {
            let footer = self.transfer_footer(view);
            let g = &mut self.grid;
            g.text(l + 2, b, &footer, COL_DIM, COL_BG);
        }
        // Amount popup overlay, centred (modal).
        if let Some(prompt) = self.transfer_prompt.clone() {
            let lines = Self::transfer_prompt_lines(&prompt);
            let w = lines.iter().map(|s| s.chars().count()).max().unwrap_or(20) + 4;
            let h = lines.len() + 2;
            let x0 = (l + r).saturating_sub(w) / 2;
            let y0 = (t + b).saturating_sub(h) / 2;
            let g = &mut self.grid;
            g.fill_bg(x0, y0, w, h, COL_BG);
            g.border(x0, y0, w, h, COL_FG, COL_BG);
            for (i, line) in lines.iter().enumerate() {
                g.text(x0 + 2, y0 + 1 + i, line, COL_FG, COL_BG);
            }
        }
    }

    /// Transfer grid click: prompt buttons first (modal),
    /// then category arrows, list rows (transfer via the
    /// pending request), and the footer TAKE ALL.
    fn apply_transfer_click(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        let layout = self.layout();
        let win = self.transfer_win(&layout);
        let (t, l, b, r) = win;
        let col = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
        let row = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
        if col < l || col > r || row < t || row > b {
            return false;
        }
        if let Some(prompt) = self.transfer_prompt.clone() {
            // Modal popup: steppers + quick choices on line
            // 3, confirm/cancel on line 4. Spans are found
            // in the rendered lines themselves.
            let lines = Self::transfer_prompt_lines(&prompt);
            let w = lines.iter().map(|s| s.chars().count()).max().unwrap_or(20) + 4;
            let h = lines.len() + 2;
            let x0 = (l + r).saturating_sub(w) / 2;
            let y0 = (t + b).saturating_sub(h) / 2;
            let span = |line: &str, needle: &str| -> Option<(usize, usize)> {
                let at = line.find(needle)?;
                Some((x0 + 2 + at, x0 + 2 + at + needle.chars().count()))
            };
            let hit = |line: &str, needle: &str| -> bool {
                span(line, needle).is_some_and(|(a, b)| col >= a && col < b)
            };
            if row == y0 + 3 {
                // "[-] [+]   [1] [Half] [All]"
                if hit(&lines[2], "[-]") {
                    return self.adjust_transfer_prompt(-1);
                }
                if hit(&lines[2], "[+]") {
                    return self.adjust_transfer_prompt(1);
                }
                if hit(&lines[2], "[1]") {
                    return self.set_transfer_prompt_qty(1);
                }
                if hit(&lines[2], "[Half]") {
                    return self.set_transfer_prompt_qty((prompt.count / 2).max(1));
                }
                if hit(&lines[2], "[All]") {
                    return self.set_transfer_prompt_qty(prompt.count);
                }
                return false;
            }
            if row == y0 + 4 {
                // "[Take N]   [Cancel]" (or Drop)
                let confirm = format!("[{} {}]", prompt.verb(), prompt.qty);
                if hit(&lines[3], &confirm) {
                    self.transfer_click = Some(TransferClick::Enter);
                    return true;
                }
                if hit(&lines[3], "[Cancel]") {
                    self.transfer_prompt = None;
                    return true;
                }
                return false;
            }
            return false;
        }
        let (lx, lr, rx, rr) = self.transfer_panels(win);
        // Category arrows on the title row.
        if row == t + 1 {
            for side in [TransferSide::Inventory, TransferSide::Ground] {
                let px = match side {
                    TransferSide::Inventory => lx,
                    TransferSide::Ground => rx,
                };
                let title_len = self.transfer_title(side).chars().count();
                if col == px {
                    self.transfer_focus = side;
                    return self.cycle_transfer_category(view, side, -1);
                }
                if col == px + title_len - 1 {
                    self.transfer_focus = side;
                    return self.cycle_transfer_category(view, side, 1);
                }
            }
            return false;
        }
        // Footer mouse buttons (no key letters, 2026-12-09):
        // TRANSFER / AMOUNT (stacks) / TAKE ALL / SORT / EXIT.
        if row == b {
            let footer = self.transfer_footer(view);
            let hit = |needle: &str| -> bool {
                footer.find(needle).is_some_and(|at| {
                    let start = l + 2 + at;
                    col >= start && col < start + needle.chars().count()
                })
            };
            if hit("AMOUNT") {
                return self.open_transfer_prompt(view);
            }
            if hit("TAKE ALL") {
                self.transfer_click = Some(TransferClick::TakeAll);
                return true;
            }
            if hit("[TRANSFER]") {
                self.transfer_click = Some(TransferClick::Enter);
                return true;
            }
            if hit("[SORT]") {
                return self.cycle_transfer_sort(view);
            }
            if hit("[EXIT]") {
                self.state = UiState::Gameplay;
                self.transfer_target = None;
                return true;
            }
            return false;
        }
        let list_top = t + 3;
        let list_bottom = b.saturating_sub(5);
        if row < list_top || row > list_bottom {
            return false;
        }
        let page = list_bottom - list_top + 1;
        let side = if col <= lr {
            TransferSide::Inventory
        } else if col >= rx && col <= rr {
            TransferSide::Ground
        } else {
            return false;
        };
        let ordinal = self.transfer_top(side, page) + (row - list_top);
        if ordinal >= self.transfer_rows(view, side).len() {
            return false;
        }
        self.set_transfer_cursor(view, side, ordinal);
        self.transfer_click = Some(TransferClick::Enter);
        true
    }

    /// Modern selector grid fallback (slice 5, mockup 06):
    /// search + match count, [Mark all], quantity prompt,
    /// collapsible category sections, checkbox rows with
    /// no invlet letters, detail/actions pane right. The
    /// Blitz document is primary; this mirrors its content
    /// so the equivalence gate drives it headless. Shared
    /// by Pickup / Drop / DropAdjacent / VerbSelect (verb
    /// selector: single-choice, no marks/quantity).
    fn render_selector_modern(&mut self, view: &UiView, layout: &Layout) {
        // Pickup/Drop/DropAdjacent in Modern are the FO4
        // transfer screen; VerbSelect keeps mockup 06.
        if self.state.is_selector() {
            return self.render_transfer_modern(view, layout);
        }
        self.sel_ensure(view);
        let win = self.sel_base(view, layout);
        let (t, l, b, r) = win;
        if r > l + 1 && b > t + 1 {
            let blank: String = std::iter::repeat_n(' ', r - l - 1).collect();
            for y in (t + 1)..b {
                self.grid.text(l + 1, y, &blank, COL_FG, COL_BG);
            }
        }
        let dx = self.modern_detail_col(layout);
        let list_right = dx.saturating_sub(1);
        let selector = self.state.is_selector();
        let title = match self.state {
            UiState::Pickup => "Pick up (Modern)".to_string(),
            UiState::Drop => "Drop (Modern)".to_string(),
            UiState::DropAdjacent => "Drop adjacent (Modern)".to_string(),
            _ => format!("{} (Modern)", self.verb.title()),
        };
        let src: &[UiItemRow] = match self.state {
            UiState::Pickup => &view.ground_rows,
            UiState::VerbSelect => &view.verb_rows,
            _ => &view.carried_rows,
        };
        let cursor_src = self.cursor_source();
        let cursor_row: Option<UiItemRow> =
            cursor_src.and_then(|s| src.get(s).cloned());
        let matches = self.sel_match_count();
        let match_word = if matches == 1 { "match" } else { "matches" };
        let filter = self.sel_filter_text().to_string();
        let search_line = if filter.is_empty() {
            format!("Search [/]: (type to filter)   {matches} {match_word}")
        } else {
            format!("Search [/]: {filter}   {matches} {match_word}")
        };
        let qty_line = match (selector, cursor_src, &cursor_row) {
            (true, Some(s), Some(row)) => format!(
                "[Mark all]   Quantity: [ {} / {} ]  [-] [+]",
                self.sel_quantity(s),
                row.count
            ),
            (true, _, _) => "[Mark all]   Quantity: [ - / - ]".to_string(),
            _ => "Click an item, then confirm. Only eligible items are listed.".to_string(),
        };
        let capacity_line = format!(
            "Capacity: {:.1} / {:.1} lbs   Volume: {:.2} L",
            lbs(view.carried_weight_g),
            lbs(view.weight_capacity_g),
            litres(
                view.carried_rows
                    .iter()
                    .map(|x| x.volume_ml * x.count as u64)
                    .sum::<u64>()
            )
        );
        let marked_count = self.marked.len();
        {
            let g = &mut self.grid;
            g.text_bold(l + 2, t + 1, &title, COL_ACCENT, COL_BG);
            g.text(l + 2, t + 2, &search_line, COL_DIM, COL_BG);
            g.text(l + 2, t + 3, &qty_line, COL_FG, COL_BG);
            if r > l + 2 {
                let div: String = std::iter::repeat_n('─', r - l - 3).collect();
                g.text(l + 2, t + 4, &div, COL_DIM, COL_BG);
            }
            g.text(l + 2, t + 5, &capacity_line, COL_DIM, COL_BG);
            for y in (t + 1)..b {
                g.put(dx, y, '│', COL_DIM, COL_BG);
            }
        }
        let (lt, lb) = self.sel_list_area(win);
        let page = lb.saturating_sub(lt) + 1;
        self.sel_fit(page);
        enum Draw {
            Heading(String),
            Item { ordinal: usize, src: usize, marked: bool, qty: usize },
        }
        let mut draws: Vec<(usize, Draw)> = Vec::new();
        let mut ordinal = 0usize;
        for (line_idx, row) in self.sel_rows.iter().enumerate() {
            match row {
                SelRow::Heading { name, collapsed, count, .. } => {
                    if line_idx >= self.sel_top && line_idx < self.sel_top + page {
                        let label = if *collapsed {
                            format!("[+] {name} ({count})")
                        } else {
                            format!("[-] {name}")
                        };
                        draws.push((lt + line_idx - self.sel_top, Draw::Heading(label)));
                    }
                }
                SelRow::Item(src_i) => {
                    if line_idx >= self.sel_top && line_idx < self.sel_top + page {
                        draws.push((
                            lt + line_idx - self.sel_top,
                            Draw::Item {
                                ordinal,
                                src: *src_i,
                                marked: self.is_marked(*src_i),
                                qty: self.sel_quantity(*src_i),
                            },
                        ));
                    }
                    ordinal += 1;
                }
            }
        }
        let cursor_now = self.cursor;
        let item_count_now = self.sel_item_count();
        {
            let g = &mut self.grid;
            if item_count_now == 0 {
                g.text(l + 2, lt, "(no matches)", COL_DIM, COL_BG);
            }
            for (y, draw) in draws {
                match draw {
                    Draw::Heading(name) => {
                        g.text(l + 2, y, &name, COL_PINK, COL_BG);
                    }
                    Draw::Item { ordinal, src: si, marked, qty } => {
                        let Some(row) = src.get(si) else { continue };
                        let selected = ordinal == cursor_now;
                        let bg = if selected { COL_HILITE_BG } else { COL_BG };
                        if selected && list_right > l + 1 {
                            g.fill_bg(l + 1, y, list_right - l - 1, 1, COL_HILITE_BG);
                        }
                        let marker = if selected { ">" } else { " " };
                        let mut line = if selector {
                            format!(
                                "{marker} [{}] {}",
                                if marked { "x" } else { " " },
                                row.name
                            )
                        } else {
                            format!("{marker} {}", row.name)
                        };
                        if row.count > 1 {
                            line.push_str(&format!(" × {}", row.count));
                        }
                        if selector && qty > 1 {
                            line.push_str(&format!("  (take {qty})"));
                        }
                        let wv = format!(
                            "{:.1} lbs  {:.2} L",
                            lbs(row.weight_g * row.count as u64),
                            litres(row.volume_ml * row.count as u64)
                        );
                        let name_w = list_right
                            .saturating_sub(l + 2)
                            .saturating_sub(wv.chars().count() + 1)
                            .max(4);
                        let line: String = line.chars().take(name_w).collect();
                        let fg = if selected { COL_ACCENT } else { COL_FG };
                        g.text(l + 2, y, &line, fg, bg);
                        let x = list_right.saturating_sub(1 + wv.chars().count());
                        g.text(x, y, &wv, COL_DIM, bg);
                    }
                }
            }
        }
        // Detail / actions pane.
        let dx_text = dx + 2;
        let detail_w = r.saturating_sub(dx_text + 1).max(8);
        let mut dy = t + 1;
        let put = |g: &mut CellGrid, y: usize, s: &str, fg: [u8; 4]| {
            let s: String = s.chars().take(detail_w).collect();
            g.text(dx_text, y, &s, fg, COL_BG);
        };
        {
            let g = &mut self.grid;
            match &cursor_row {
                Some(row) => {
                    let mut name = row.name.clone();
                    if row.count > 1 {
                        name.push_str(&format!(" × {}", row.count));
                    }
                    put(g, dy, &format!("{name} - actions"), COL_ACCENT);
                    dy += 2;
                    if !row.description.is_empty() {
                        let mut line = String::new();
                        for word in row.description.split_whitespace() {
                            if !line.is_empty()
                                && line.chars().count() + 1 + word.chars().count() > detail_w
                            {
                                put(g, dy, &line, COL_FG);
                                dy += 1;
                                line = String::new();
                                if dy >= b.saturating_sub(8) {
                                    break;
                                }
                            }
                            if !line.is_empty() {
                                line.push(' ');
                            }
                            line.push_str(word);
                        }
                        if !line.is_empty() && dy < b.saturating_sub(8) {
                            put(g, dy, &line, COL_FG);
                            dy += 1;
                        }
                        dy += 1;
                    }
                    put(
                        g,
                        dy,
                        &format!(
                            "Weight: {:.2} lbs each   Volume: {:.2} L each",
                            lbs(row.weight_g),
                            litres(row.volume_ml)
                        ),
                        COL_DIM,
                    );
                    dy += 2;
                }
                None => {
                    put(g, dy, "(nothing selected)", COL_DIM);
                    dy += 2;
                }
            }
            let confirm_label = match self.state {
                UiState::Pickup => "[Take (pick up)]".to_string(),
                UiState::Drop => "[Drop]".to_string(),
                UiState::DropAdjacent => "[Drop adjacent...]".to_string(),
                _ => {
                    let label = self.verb.menu_label();
                    let mut label = label.to_string();
                    if let Some(first) = label.get_mut(0..1) {
                        first.make_ascii_uppercase();
                    }
                    format!("[{label}]")
                }
            };
            if dy < b {
                put(g, dy, &confirm_label, COL_ACCENT);
                dy += 1;
            }
            if selector && dy < b {
                put(g, dy, "[Mark all]", COL_FG);
                dy += 2;
                put(
                    g,
                    dy,
                    &format!("{marked_count} marked. Enter confirms."),
                    COL_DIM,
                );
            }
        }
        let footer = if selector {
            "Click: mark   , mark all   +/- quantity   / search   Enter: confirm   Esc: back"
        } else {
            "Click: select   / search   Enter: confirm   Esc: back"
        };
        self.sel_footer(win, footer);
    }

    /// Modern item-action menu grid fallback (slice 5,
    /// mockup 06 right panel): verb buttons, no hotkey
    /// letters as the primary affordance.
    fn render_action_modern(&mut self, view: &UiView, layout: &Layout) {
        self.render_inventory(view, layout);
        let entries = view.action_entries.clone();
        if entries.is_empty() {
            return;
        }
        let win = self.sel_window(layout);
        let (t, _l, _b, r) = win;
        let item_name = self
            .action_source
            .and_then(|s| view.carried_rows.get(s))
            .map(|row| row.name.clone())
            .unwrap_or_default();
        let title = format!("{item_name} - actions (Modern)");
        let w = entries
            .iter()
            .map(|e| e.verb.menu_label().chars().count() + 4)
            .chain([title.chars().count() + 2])
            .max()
            .unwrap_or(20)
            + 2;
        let h = entries.len() + 3;
        let (x0, y0) = (r + 1 - w.min(r), t + 1);
        let g = &mut self.grid;
        g.fill_bg(x0, y0, w, h, COL_BG);
        g.border(x0, y0, w, h, COL_FG, COL_BG);
        g.text_bold(x0 + 2, y0 + 1, &title, COL_ACCENT, COL_BG);
        for (i, e) in entries.iter().enumerate() {
            let y = y0 + 2 + i;
            let selected = i == self.action_cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(x0 + 1, y, w - 2, 1, COL_HILITE_BG);
            }
            let mut label = e.verb.menu_label().to_string();
            if let Some(first) = label.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(x0 + 2, y, &format!("[{label}]"), fg, bg);
        }
    }

    /// Command palette grid fallback (slice 5, mockup 04):
    /// centred panel over the gameplay frame, query line,
    /// filtered entries with key hints.
    /// The contextual dropdown grid mirror (slice 9): box
    /// at the click anchor over the gameplay frame, tile
    /// name header, one row per valid action, no key
    /// letters (mouse-first; j/k + Enter also work — CDDA
    /// menu navigation).
    fn render_context_menu(&mut self, view: &UiView, layout: &Layout) {
        self.render_gameplay(view, layout);
        let (x0, y0, w, h) = self.context_window(layout);
        let g = &mut self.grid;
        g.fill_bg(x0, y0, w, h, COL_BG);
        g.border(x0, y0, w, h, COL_FG, COL_BG);
        g.text_bold(x0 + 2, y0 + 1, &self.context_title.clone(), COL_ACCENT, COL_BG);
        for (i, action) in self.context_entries.clone().iter().enumerate() {
            let y = y0 + 2 + i;
            let selected = i == self.cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(x0 + 1, y, w - 2, 1, COL_HILITE_BG);
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(x0 + 2, y, action.label(), fg, bg);
        }
        g.text(x0 + 2, y0 + h - 1, "Click an action. Esc: close", COL_DIM, COL_BG);
    }

    fn render_palette(&mut self, view: &UiView, layout: &Layout) {
        self.render_gameplay(view, layout);
        let (t, l, b, r) = self.palette_window(layout);
        let entries = self.palette_entries();
        let top = self.palette_top();
        let g = &mut self.grid;
        g.fill_bg(l, t, r - l + 1, b - t + 1, COL_BG);
        g.border(l, t, r - l + 1, b - t + 1, COL_FG, COL_BG);
        g.text_bold(l + 2, t + 1, "Command palette (F4) (Modern)", COL_ACCENT, COL_BG);
        g.text(l + 2, t + 2, &format!("> {}", self.palette_query), COL_FG, COL_BG);
        let page = b.saturating_sub(t + 4).max(1);
        if entries.is_empty() {
            g.text(l + 2, t + 3, "(no matching commands)", COL_DIM, COL_BG);
        }
        for (i, entry) in entries.iter().enumerate().skip(top).take(page) {
            let y = t + 3 + (i - top);
            let selected = i == self.palette_cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(l + 1, y, r - l - 1, 1, COL_HILITE_BG);
            }
            let line = format!("{} - {}", entry.label, entry.detail);
            let line: String = line.chars().take(r.saturating_sub(l + 6)).collect();
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(l + 2, y, &line, fg, bg);
            let kx = r.saturating_sub(1 + entry.key_hint.chars().count());
            g.text(kx, y, &entry.key_hint, COL_DIM, bg);
        }
        g.text(
            l + 2,
            b - 1,
            "Type what you want to do. Enter runs it. Esc: back",
            COL_DIM,
            COL_BG,
        );
    }

    /// Full-frame Classic list (slice 1 Help/ListItems):
    /// title row 1, subtitle/filter row 2, rows from
    /// row 3 with a `>` cursor marker, footer on the
    /// last row. Geometry shared with the click
    /// hit-test (`apply_classic_click`): rows start at
    /// grid row 3, first visible row is
    /// `classic_list_top(page)`.
    fn render_classic_list(
        &mut self,
        layout: &Layout,
        title: &str,
        subtitle: &str,
        rows: &[String],
        empty_text: &str,
        footer: &str,
    ) {
        let page = self.classic_page_rows();
        let top = self.classic_list_top(page);
        let cursor = self.cursor;
        let g = &mut self.grid;
        g.clear(COL_BG);
        if layout.rows > 1 {
            g.text_bold(2, 1, title, COL_ACCENT, COL_BG);
        }
        if layout.rows > 2 {
            g.text(2, 2, subtitle, COL_DIM, COL_BG);
        }
        if rows.is_empty() {
            g.text(2, 3, empty_text, COL_DIM, COL_BG);
        }
        for (i, row) in rows.iter().enumerate().skip(top).take(page) {
            let y = 3 + (i - top);
            if y >= layout.rows.saturating_sub(1) {
                break;
            }
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, layout.cols.saturating_sub(2), 1, COL_HILITE_BG);
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            let marker = if selected { ">" } else { " " };
            g.text(2, y, &format!("{marker} {row}"), fg, bg);
        }
        if layout.rows >= 1 {
            g.text(2, layout.rows - 1, footer, COL_DIM, COL_BG);
        }
    }

    /// Help (slice 1): searchable keybinding list.
    /// Classic grid in both styles (interim rule).
    fn render_help(&mut self, _view: &UiView, layout: &Layout) {
        let rows: Vec<String> = self
            .help_rows()
            .iter()
            .map(|(ctx, key, name, implemented)| {
                let suffix = if *implemented {
                    ""
                } else {
                    "  (not yet in sim)"
                };
                format!("{key:<18} {name}  [{ctx}]{suffix}")
            })
            .collect();
        let filter = self.help_filter.effective().to_string();
        let subtitle = if self.help_filter.editing() {
            format!("Filter: {filter}_   ({} matches)", rows.len())
        } else if filter.is_empty() {
            format!("{} keybindings   / filter", rows.len())
        } else {
            format!("Filter: {filter}   ({} matches)   r reset", rows.len())
        };
        self.render_classic_list(
            layout,
            "Help - Keybindings",
            &subtitle,
            &rows,
            "(no matching keybindings)",
            "j/k move   / filter   r reset   Esc/q close",
        );
    }

    /// ListItems (slice 1): visible items/monsters.
    /// Classic grid in both styles (interim rule).
    fn render_list_items(&mut self, view: &UiView, layout: &Layout) {
        let entries = self.list_display_entries(view);
        let rows: Vec<String> = entries
            .iter()
            .map(|e| {
                let count = if e.count > 1 {
                    format!(" x{}", e.count)
                } else {
                    String::new()
                };
                let cat = if e.category.is_empty() {
                    String::new()
                } else {
                    format!("  [{}]", e.category)
                };
                format!(
                    "{}{count}  {} {}{cat}",
                    e.name, e.distance, e.direction
                )
            })
            .collect();
        let (title, empty) = match self.list_tab {
            ListTab::Items => ("Items", "(You don't see any items around you!)"),
            ListTab::Monsters => {
                ("Monsters", "(You don't see any monsters around you!)")
            }
        };
        let filter = self.list_filter.effective().to_string();
        let subtitle = format!(
            "<Tab> {}   sort: {}   {} listed{}",
            title,
            self.list_sort.label(),
            rows.len(),
            if filter.is_empty() {
                String::new()
            } else {
                format!("   Filter: {filter}")
            }
        );
        let detail = if self.list_detail {
            entries.get(self.cursor).map(|e| {
                if e.description.is_empty() {
                    format!(
                        "Examine: {} - {} tiles {}",
                        e.name, e.distance, e.direction
                    )
                } else {
                    format!("Examine: {} - {}", e.name, e.description)
                }
            })
        } else {
            None
        };
        self.render_classic_list(
            layout,
            title,
            &subtitle,
            &rows,
            empty,
            "Tab items/monsters   s sort   e examine   / filter   Esc/q close",
        );
        if let Some(detail) = detail {
            let y = layout.rows.saturating_sub(2);
            let text: String = detail
                .chars()
                .take(layout.cols.saturating_sub(4))
                .collect();
            self.grid.text(2, y, &text, COL_YELLOW, COL_BG);
        }
    }

    /// Action menu (slice 1): centred popup over the
    /// gameplay sidebar (CDDA uilist shape; palette
    /// window geometry). Classic in both styles.
    fn render_actions_menu(&mut self, view: &UiView, layout: &Layout) {
        self.render_gameplay(view, layout);
        let (t, l, b, r) = self.palette_window(layout);
        let rows = self.action_menu_rows();
        let page = b.saturating_sub(t + 4).max(1);
        let top = self.classic_list_top(page);
        let title = match self.action_category {
            None => "Actions".to_string(),
            Some(cat) => format!("Actions: {}", ACTION_CATEGORIES[cat].0),
        };
        let g = &mut self.grid;
        g.fill_bg(l, t, r - l + 1, b - t + 1, COL_BG);
        g.border(l, t, r - l + 1, b - t + 1, COL_FG, COL_BG);
        g.text_bold(l + 2, t + 1, &title, COL_ACCENT, COL_BG);
        for (i, entry) in rows.iter().enumerate().skip(top).take(page) {
            let y = t + 3 + (i - top);
            let selected = i == self.cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(l + 1, y, r - l - 1, 1, COL_HILITE_BG);
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            let marker = if selected { ">" } else { " " };
            g.text(l + 2, y, &format!("{marker} {}", entry.label), fg, bg);
            if !entry.key_hint.is_empty() {
                let kx = r.saturating_sub(1 + entry.key_hint.chars().count());
                g.text(kx, y, &entry.key_hint, COL_DIM, bg);
            }
        }
        g.text(
            l + 2,
            b - 1,
            "Enter/click: choose   Esc/q: back",
            COL_DIM,
            COL_BG,
        );
    }

    /// Compare selector (slice 2): carried stacks under
    /// CDDA's hint. Classic grid in both styles (interim).
    fn render_compare_select(&mut self, view: &UiView, layout: &Layout) {
        let rows: Vec<String> = view
            .carried_rows
            .iter()
            .map(|r| {
                let mut line = String::new();
                if self.item_favorites.contains(&r.item_id) {
                    line.push_str("* ");
                }
                if r.damage > 0 {
                    line.push_str(crate::defs::DefRegistry::damage_indicator(
                        r.damage,
                    ));
                    line.push(' ');
                }
                line.push_str(&r.name);
                if r.count > 1 {
                    line.push_str(&format!(" x{}", r.count));
                }
                if r.worn {
                    line.push_str(" (worn)");
                }
                if r.wielded {
                    line.push_str(" (wielded)");
                }
                line
            })
            .collect();
        let subtitle = match &self.compare_first {
            Some(first) => format!(
                "Select item to compare with.   First: {}",
                first.name
            ),
            None => "Select two items to compare them.".to_string(),
        };
        self.render_classic_list(
            layout,
            "Compare",
            &subtitle,
            &rows,
            "There are no items to compare.",
            "j/k move   Enter/click: select   Esc/q: back",
        );
    }

    /// Compare screen (slice 2): CDDA compare_item_menu's
    /// two columns over the def fields the sim carries.
    /// Absent fields say "(not in defs)"; the footer names
    /// the CDDA info fields defs lack entirely.
    fn render_compare(&mut self, _view: &UiView, layout: &Layout) {
        let cols = layout.cols;
        let mid = cols / 2;
        let width = mid.saturating_sub(4).max(8);
        let column = |item: &CompareItem| -> Vec<(String, bool)> {
            let mut out: Vec<(String, bool)> = Vec::new();
            let push = |out: &mut Vec<(String, bool)>, s: String| {
                let mut wrapped: Vec<(String, [u8; 4], bool)> = Vec::new();
                craft_wrap(&mut wrapped, &s, width, COL_FG, false);
                out.extend(wrapped.into_iter().map(|(t, _, _)| (t, false)));
            };
            out.push((item.name.clone(), true));
            push(
                &mut out,
                format!(
                    "Category: {}",
                    if item.category.is_empty() {
                        "(not in defs)".to_string()
                    } else {
                        item.category.clone()
                    }
                ),
            );
            push(&mut out, format!("Count: {}", item.count));
            push(
                &mut out,
                format!(
                    "Weight: {}",
                    if item.weight_g > 0 {
                        fmt_craft_weight(item.weight_g)
                    } else {
                        "(not in defs)".to_string()
                    }
                ),
            );
            push(
                &mut out,
                format!(
                    "Volume: {}",
                    if item.volume_ml > 0 {
                        fmt_craft_volume(item.volume_ml)
                    } else {
                        "(not in defs)".to_string()
                    }
                ),
            );
            push(
                &mut out,
                format!(
                    "Length: {}",
                    if item.length_mm > 0 {
                        fmt_craft_length(item.length_mm)
                    } else {
                        "(not in defs)".to_string()
                    }
                ),
            );
            push(
                &mut out,
                match item.price_cents {
                    Some(p) => format!("Price: ${}.{:02}", p.abs() / 100, p.abs() % 100),
                    None => "Price: (not in defs)".to_string(),
                },
            );
            push(
                &mut out,
                format!(
                    "Material: {}",
                    if item.materials.is_empty() {
                        "(not in defs)".to_string()
                    } else {
                        item.materials.join(", ")
                    }
                ),
            );
            // Slice 2b: condition + item properties
            // (protection/warmth/coverage/encumbrance/
            // layer/material) from the def + material
            // table — replaces slice 2's "(not in defs)"
            // armor footer where the corpus supplies them.
            for line in &item.props {
                // The column already prints Material above.
                if !line.starts_with("Material:") {
                    push(&mut out, line.clone());
                }
            }
            if item.worn {
                push(&mut out, "Worn: yes".to_string());
            }
            if item.wielded {
                push(&mut out, "Wielded: yes".to_string());
            }
            out.push((String::new(), false));
            if item.description.is_empty() {
                push(&mut out, "Description: (not in defs)".to_string());
            } else {
                for para in item.description.split('\n') {
                    if !para.trim().is_empty() {
                        push(&mut out, para.to_string());
                    }
                }
            }
            out
        };
        let left = self.compare_first.as_ref().map(column).unwrap_or_default();
        let right = self.compare_second.as_ref().map(column).unwrap_or_default();
        let g = &mut self.grid;
        g.clear(COL_BG);
        if layout.rows > 1 {
            g.text_bold(2, 1, "Compare", COL_ACCENT, COL_BG);
        }
        for y in 3..layout.rows.saturating_sub(2) {
            g.put(mid, y, '│', COL_DIM, COL_BG);
        }
        for (i, (text, bold)) in left.iter().enumerate() {
            let y = 3 + i;
            if y >= layout.rows.saturating_sub(2) {
                break;
            }
            if *bold {
                g.text_bold(2, y, text, COL_ACCENT, COL_BG);
            } else {
                g.text(2, y, text, COL_FG, COL_BG);
            }
        }
        for (i, (text, bold)) in right.iter().enumerate() {
            let y = 3 + i;
            if y >= layout.rows.saturating_sub(2) {
                break;
            }
            if *bold {
                g.text_bold(mid + 2, y, text, COL_ACCENT, COL_BG);
            } else {
                g.text(mid + 2, y, text, COL_FG, COL_BG);
            }
        }
        if layout.rows >= 2 {
            g.text(
                2,
                layout.rows - 2,
                "Melee damage / to-hit: not in defs.",
                COL_DIM,
                COL_BG,
            );
            g.text(2, layout.rows - 1, "Esc/q: back", COL_DIM, COL_BG);
        }
    }

    /// Repair selector (slice 2b): CDDA's "Repair what?"
    /// with the preset columns (materials available,
    /// success/damage chance, difficulty) and the hint
    /// line (tool + skill). Classic grid in both styles
    /// (interim).
    fn render_repair(&mut self, view: &UiView, layout: &Layout) {
        let rows: Vec<String> = view
            .repair_rows
            .iter()
            .map(|r| {
                let cond = if r.condition.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", r.condition)
                };
                format!(
                    "{} {}{cond}   {} ({}/{})   success {:.1}%   damage {:.1}%   difficulty {}",
                    r.indicator,
                    r.name,
                    r.component_name,
                    r.have,
                    r.need,
                    r.success_pct,
                    r.damage_pct,
                    r.difficulty
                )
            })
            .collect();
        let subtitle = format!(
            "Tool: {} | {} | MATERIALS AVAILABLE / SUCCESS CHANCE / DAMAGE CHANCE / DIFFICULTY",
            view.repair_tool_name, view.repair_skill_line
        );
        self.render_classic_list(
            layout,
            "Repair what?",
            &subtitle,
            &rows,
            "You have no items that could be repaired.",
            "j/k move   Enter/click: repair   Esc/q: never mind",
        );
    }

    /// Advanced inventory (slice 3): CDDA's two panes.
    /// Classic grid in both styles (interim rule). Pane
    /// headers carry the source name + volume accounting;
    /// the focused pane is bracketed. Rows show favorite /
    /// condition / worn / wielded / container-contents /
    /// auto-pickup markers and stack weight/volume.
    // ---- Classic-menus slice 4: Overmap ------------------

    pub fn overmap_cursor(&self) -> [i32; 3] {
        self.overmap_cursor
    }
    pub fn overmap_toggles(&self) -> crate::overmap::OvermapToggles {
        self.overmap_toggles
    }
    pub fn overmap_mode(&self) -> &OvermapMode {
        &self.overmap_mode
    }
    /// True while a modal prompt (string input / query)
    /// captures keys — `?` help must not open over it.
    pub fn overmap_capturing(&self) -> bool {
        !matches!(self.overmap_mode, OvermapMode::Map)
    }

    /// Map-area geometry: (map width cells, map height
    /// cells, legend x). CDDA's legend sidebar is
    /// OVERMAP_LEGEND_WIDTH = clamp(TERMX/5, 28, 55).
    fn overmap_geometry(&self, layout: &Layout) -> (usize, usize, usize) {
        let legend_w = (layout.cols / 5).clamp(28, 55).min(layout.cols.saturating_sub(10));
        let map_w = layout.cols.saturating_sub(legend_w + 1).max(1);
        let map_h = layout.rows.saturating_sub(2).max(1);
        (map_w, map_h, map_w + 1)
    }
    fn overmap_scale(&self) -> (i32, i32) {
        match self.overmap_zoom {
            0 => (1, 1),
            1 => (2, 1),
            _ => (3, 2),
        }
    }

    /// Overmap keys: CDDA 0.I-1 OVERMAP context exactly
    /// (keybindings.json OVERMAP + overmap_ui.cpp
    /// display()). Returns (changed, world action).
    /// Uppercase toggle/note keys are shift bindings
    /// (keyboard_char), so lowercase vi-keys stay
    /// directions. No turn anywhere here.
    pub fn apply_overmap_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<OvermapAction>) {
        use crate::overmap::{FAST_SCROLL_OFFSET, OVERMAP_DEPTH, OVERMAP_HEIGHT};
        let ch = char::from_u32(key_code as u32);
        // Modal sub-modes first.
        match self.overmap_mode.clone() {
            OvermapMode::NoteEntry { pos, mut buf, then_danger, from_list } => {
                match key_code {
                    k if k == KEY_ESCAPE => {
                        self.overmap_mode = if from_list {
                            OvermapMode::NotesList { cursor: self.cursor }
                        } else {
                            OvermapMode::Map
                        };
                        return (true, None);
                    }
                    k if k == KEY_BACKSPACE => {
                        buf.pop();
                        self.overmap_mode = OvermapMode::NoteEntry { pos, buf, then_danger, from_list };
                        return (true, None);
                    }
                    k if k == KEY_ENTER => {
                        let existing = view
                            .overmap
                            .as_ref()
                            .and_then(|v| v.notes.iter().find(|(p, _)| *p == pos))
                            .map(|(_, n)| n.text.clone());
                        if buf.is_empty() {
                            if existing.is_some() && !then_danger {
                                // CDDA: empty edit of an
                                // existing note asks to delete.
                                self.overmap_mode = OvermapMode::Confirm {
                                    prompt: "Really delete note?".to_string(),
                                    action: OvermapAction::DeleteNote { pos },
                                    from_list,
                                };
                                return (true, None);
                            }
                            self.overmap_mode = if from_list {
                                OvermapMode::NotesList { cursor: self.cursor }
                            } else {
                                OvermapMode::Map
                            };
                            return (true, None);
                        }
                        if then_danger {
                            self.overmap_mode = OvermapMode::DangerRadius {
                                pos,
                                buf: String::new(),
                                from_list,
                            };
                        } else {
                            self.overmap_mode = if from_list {
                                OvermapMode::NotesList { cursor: self.cursor }
                            } else {
                                OvermapMode::Map
                            };
                        }
                        return (true, Some(OvermapAction::SetNote { pos, text: buf }));
                    }
                    k if (32..127).contains(&k) => {
                        if let Some(c) = ch {
                            buf.push(c);
                        }
                        self.overmap_mode = OvermapMode::NoteEntry { pos, buf, then_danger, from_list };
                        return (true, None);
                    }
                    _ => return (false, None),
                }
            }
            OvermapMode::DangerRadius { pos, mut buf, from_list } => {
                match key_code {
                    k if k == KEY_ESCAPE => {
                        self.overmap_mode = if from_list {
                            OvermapMode::NotesList { cursor: self.cursor }
                        } else {
                            OvermapMode::Map
                        };
                        return (true, None);
                    }
                    k if k == KEY_BACKSPACE => {
                        buf.pop();
                        self.overmap_mode = OvermapMode::DangerRadius { pos, buf, from_list };
                        return (true, None);
                    }
                    k if k == KEY_ENTER => {
                        let radius: i32 = buf.parse().unwrap_or(0).clamp(0, 20);
                        self.overmap_mode = if from_list {
                            OvermapMode::NotesList { cursor: self.cursor }
                        } else {
                            OvermapMode::Map
                        };
                        return (true, Some(OvermapAction::MarkDanger { pos, radius: Some(radius) }));
                    }
                    _ => {
                        if let Some(c) = ch.filter(|c| c.is_ascii_digit()) {
                            if buf.len() < 2 {
                                buf.push(c);
                            }
                            self.overmap_mode = OvermapMode::DangerRadius { pos, buf, from_list };
                            return (true, None);
                        }
                        return (false, None);
                    }
                }
            }
            OvermapMode::Confirm { action, from_list, .. } => {
                match ch {
                    Some('y' | 'Y') => {
                        self.overmap_mode = if from_list {
                            OvermapMode::NotesList { cursor: self.cursor }
                        } else {
                            OvermapMode::Map
                        };
                        return (true, Some(action));
                    }
                    Some('n' | 'N' | 'q') => {
                        self.overmap_mode = if from_list {
                            OvermapMode::NotesList { cursor: self.cursor }
                        } else {
                            OvermapMode::Map
                        };
                        return (true, None);
                    }
                    _ if key_code == KEY_ESCAPE => {
                        self.overmap_mode = if from_list {
                            OvermapMode::NotesList { cursor: self.cursor }
                        } else {
                            OvermapMode::Map
                        };
                        return (true, None);
                    }
                    _ => return (false, None),
                }
            }
            OvermapMode::NotesList { cursor } => {
                let notes = view.overmap.as_ref().map(|v| v.notes.clone()).unwrap_or_default();
                let len = notes.len();
                let cur = cursor.min(len.saturating_sub(1));
                self.cursor = cur;
                match key_code {
                    k if k == KEY_ESCAPE => {
                        self.overmap_mode = OvermapMode::Map;
                        return (true, None);
                    }
                    k if k == KEY_ENTER => {
                        if let Some((pos, _)) = notes.get(cur) {
                            self.overmap_cursor = *pos;
                        }
                        self.overmap_mode = OvermapMode::Map;
                        return (true, None);
                    }
                    k if k == KEY_DOWN => {
                        if cur + 1 < len {
                            self.overmap_mode = OvermapMode::NotesList { cursor: cur + 1 };
                            return (true, None);
                        }
                        return (false, None);
                    }
                    k if k == KEY_UP => {
                        if cur > 0 {
                            self.overmap_mode = OvermapMode::NotesList { cursor: cur - 1 };
                            return (true, None);
                        }
                        return (false, None);
                    }
                    _ => {}
                }
                return match ch {
                    Some('q' | 'Q') => {
                        self.overmap_mode = OvermapMode::Map;
                        (true, None)
                    }
                    Some('j') if cur + 1 < len => {
                        self.overmap_mode = OvermapMode::NotesList { cursor: cur + 1 };
                        (true, None)
                    }
                    Some('k') if cur > 0 => {
                        self.overmap_mode = OvermapMode::NotesList { cursor: cur - 1 };
                        (true, None)
                    }
                    // OVERMAP_NOTES: EDIT_NOTE E, DELETE_NOTE
                    // D, MARK_DANGER R on the selected note.
                    Some('E') => match notes.get(cur) {
                        Some((pos, note)) => {
                            self.overmap_mode = OvermapMode::NoteEntry {
                                pos: *pos,
                                buf: note.text.clone(),
                                then_danger: false,
                                from_list: true,
                            };
                            (true, None)
                        }
                        None => (false, None),
                    },
                    Some('D') => match notes.get(cur) {
                        Some((pos, _)) => {
                            self.overmap_mode = OvermapMode::Confirm {
                                prompt: "Really delete note?".to_string(),
                                action: OvermapAction::DeleteNote { pos: *pos },
                                from_list: true,
                            };
                            (true, None)
                        }
                        None => (false, None),
                    },
                    Some('R') => match notes.get(cur) {
                        Some((pos, note)) => {
                            if note.danger_radius.is_some() {
                                self.overmap_mode = OvermapMode::Confirm {
                                    prompt: "Remove dangerous mark?".to_string(),
                                    action: OvermapAction::MarkDanger { pos: *pos, radius: None },
                                    from_list: true,
                                };
                            } else {
                                self.overmap_mode = OvermapMode::DangerRadius {
                                    pos: *pos,
                                    buf: String::new(),
                                    from_list: true,
                                };
                            }
                            (true, None)
                        }
                        None => (false, None),
                    },
                    _ => (false, None),
                }
            }
            OvermapMode::SearchEntry { mut buf } => {
                match key_code {
                    k if k == KEY_ESCAPE => {
                        self.overmap_mode = OvermapMode::Map;
                        return (true, None);
                    }
                    k if k == KEY_BACKSPACE => {
                        buf.pop();
                        self.overmap_mode = OvermapMode::SearchEntry { buf };
                        return (true, None);
                    }
                    k if k == KEY_ENTER => {
                        if buf.is_empty() {
                            self.overmap_mode = OvermapMode::Map;
                            return (true, None);
                        }
                        // CDDA search(): notes + seen terrain
                        // names matching the term (comma =
                        // any, -term = exclude; bounded to
                        // the published cells).
                        let term = buf.to_lowercase();
                        let mut results: Vec<[i32; 3]> = Vec::new();
                        if let Some(v) = &view.overmap {
                            for cell in &v.cells {
                                let hay = format!(
                                    "{} {}",
                                    cell.name,
                                    cell.note.as_deref().unwrap_or("")
                                )
                                .to_lowercase();
                                if cell.explored && hay.contains(&term) {
                                    results.push(cell.pos);
                                }
                            }
                            for (pos, note) in &v.notes {
                                if note.text.to_lowercase().contains(&term)
                                    && !results.contains(pos)
                                {
                                    results.push(*pos);
                                }
                            }
                        }
                        results.sort_by_key(|p| {
                            (p[0] - self.overmap_cursor[0]).abs()
                                + (p[1] - self.overmap_cursor[1]).abs()
                        });
                        if results.is_empty() {
                            self.overmap_notice =
                                format!("No results found for \"{buf}\".");
                            self.overmap_mode = OvermapMode::Map;
                            return (true, None);
                        }
                        let prev_cursor = self.overmap_cursor;
                        self.overmap_cursor = results[0];
                        self.overmap_mode = OvermapMode::SearchResults {
                            term: buf,
                            results,
                            idx: 0,
                            prev_cursor,
                        };
                        return (true, None);
                    }
                    k if (32..127).contains(&k) => {
                        if let Some(c) = ch {
                            buf.push(c);
                        }
                        self.overmap_mode = OvermapMode::SearchEntry { buf };
                        return (true, None);
                    }
                    _ => return (false, None),
                }
            }
            OvermapMode::SearchResults { term, results, idx, prev_cursor } => {
                match key_code {
                    k if k == KEY_ENTER => {
                        self.overmap_mode = OvermapMode::Map;
                        return (true, None);
                    }
                    k if k == KEY_ESCAPE => {
                        self.overmap_cursor = prev_cursor;
                        self.overmap_mode = OvermapMode::Map;
                        return (true, None);
                    }
                    k if k == KEY_TAB => {
                        let next = (idx + 1) % results.len();
                        self.overmap_cursor = results[next];
                        self.overmap_mode = OvermapMode::SearchResults {
                            term,
                            results,
                            idx: next,
                            prev_cursor,
                        };
                        return (true, None);
                    }
                    _ => return (false, None),
                }
            }
            OvermapMode::Map => {}
        }

        // Map mode.
        let step = if self.overmap_toggles.fast_scroll { FAST_SCROLL_OFFSET } else { 1 };
        let dir = match key_code {
            k if k == KEY_LEFT => Some((-1, 0)),
            k if k == KEY_RIGHT => Some((1, 0)),
            k if k == KEY_UP => Some((0, -1)),
            k if k == KEY_DOWN => Some((0, 1)),
            k => keypad_dir(k),
        }
        .or_else(|| match ch {
            Some('h') => Some((-1, 0)),
            Some('j') => Some((0, 1)),
            Some('k') => Some((0, -1)),
            Some('l') => Some((1, 0)),
            Some('y') => Some((-1, -1)),
            Some('u') => Some((1, -1)),
            Some('b') => Some((-1, 1)),
            Some('n') => Some((1, 1)),
            _ => None,
        });
        if let Some((dx, dy)) = dir {
            self.overmap_cursor[0] += dx * step;
            self.overmap_cursor[1] += dy * step;
            return (true, None);
        }
        match key_code {
            k if k == KEY_ESCAPE || k == KEY_ENTER => {
                // QUIT (Esc) / CONFIRM (Enter) close the map
                // (back to Zones when opened from there,
                // slice 7 SHOW_ZONE_ON_MAP).
                self.close_overmap();
                return (true, None);
            }
            k if k == KEY_KEYPAD_0 => {
                if let Some(v) = &view.overmap {
                    self.overmap_cursor = v.player;
                }
                return (true, None);
            }
            k if k == KEY_PAGE_UP => {
                self.overmap_cursor[2] =
                    (self.overmap_cursor[2] + 1).min(OVERMAP_HEIGHT);
                return (true, None);
            }
            k if k == KEY_PAGE_DOWN => {
                self.overmap_cursor[2] =
                    (self.overmap_cursor[2] - 1).max(-OVERMAP_DEPTH);
                return (true, None);
            }
            _ => {}
        }
        let Some(c) = ch else { return (false, None) };
        let t = &mut self.overmap_toggles;
        match c {
            // QUIT: m / q / Q / Space.
            'm' | 'q' | 'Q' | ' ' => {
                self.close_overmap();
                (true, None)
            }
            // CENTER (0): on the player.
            '0' => {
                if let Some(v) = &view.overmap {
                    self.overmap_cursor = v.player;
                }
                (true, None)
            }
            // LEVEL_UP / LEVEL_DOWN.
            '<' => {
                self.overmap_cursor[2] =
                    (self.overmap_cursor[2] + 1).min(OVERMAP_HEIGHT);
                (true, None)
            }
            '>' => {
                self.overmap_cursor[2] =
                    (self.overmap_cursor[2] - 1).max(-OVERMAP_DEPTH);
                (true, None)
            }
            // zoom_in / zoom_out (glyph-grid scale).
            'z' => {
                self.overmap_zoom = (self.overmap_zoom + 1).min(2);
                (true, None)
            }
            'Z' => {
                self.overmap_zoom = self.overmap_zoom.saturating_sub(1);
                (true, None)
            }
            // look (;): look around at the cursor cell.
            ';' => (true, Some(OvermapAction::Look { pos: self.overmap_cursor })),
            // CREATE_NOTE (N): create/edit at cursor.
            'N' => {
                let pos = self.overmap_cursor;
                let buf = view
                    .overmap
                    .as_ref()
                    .and_then(|v| v.notes.iter().find(|(p, _)| *p == pos))
                    .map(|(_, n)| n.text.clone())
                    .unwrap_or_default();
                self.overmap_mode = OvermapMode::NoteEntry {
                    pos,
                    buf,
                    then_danger: false,
                    from_list: false,
                };
                (true, None)
            }
            // DELETE_NOTE (D): query_yn when a note exists.
            'D' => {
                let pos = self.overmap_cursor;
                let has = view
                    .overmap
                    .as_ref()
                    .is_some_and(|v| v.notes.iter().any(|(p, _)| *p == pos));
                if has {
                    self.overmap_mode = OvermapMode::Confirm {
                        prompt: "Really delete note?".to_string(),
                        action: OvermapAction::DeleteNote { pos },
                        from_list: false,
                    };
                    (true, None)
                } else {
                    (false, None)
                }
            }
            // MARK_DANGER (R): remove (query_yn), radius
            // prompt, or create a danger note first.
            'R' => {
                let pos = self.overmap_cursor;
                let note = view
                    .overmap
                    .as_ref()
                    .and_then(|v| v.notes.iter().find(|(p, _)| *p == pos))
                    .map(|(_, n)| n.clone());
                match note {
                    Some(n) if n.danger_radius.is_some() => {
                        self.overmap_mode = OvermapMode::Confirm {
                            prompt: "Remove dangerous mark?".to_string(),
                            action: OvermapAction::MarkDanger { pos, radius: None },
                            from_list: false,
                        };
                    }
                    Some(_) => {
                        self.overmap_mode = OvermapMode::DangerRadius {
                            pos,
                            buf: String::new(),
                            from_list: false,
                        };
                    }
                    None => {
                        self.overmap_mode = OvermapMode::NoteEntry {
                            pos,
                            buf: String::new(),
                            then_danger: true,
                            from_list: false,
                        };
                    }
                }
                (true, None)
            }
            // LIST_NOTES (L).
            'L' => {
                let notes = view.overmap.as_ref().map(|v| &v.notes);
                let cursor = notes
                    .and_then(|ns| ns.iter().position(|(p, _)| *p == self.overmap_cursor))
                    .unwrap_or(0);
                self.cursor = cursor;
                self.overmap_mode = OvermapMode::NotesList { cursor };
                (true, None)
            }
            // SEARCH (/).
            '/' => {
                self.overmap_mode = OvermapMode::SearchEntry { buf: String::new() };
                (true, None)
            }
            // Toggles. CDDA blinking/overlays interplay:
            // turning blinking off forces overlays on;
            // toggling overlays while blinking turns
            // blinking off (overmap_ui.cpp). The sim has
            // no blink timer: overlays render in their
            // shown phase (declared).
            'B' => {
                t.blinking = !t.blinking;
                if !t.blinking {
                    t.overlays = true;
                }
                self.overmap_notice =
                    format!("Blinking: {}", if t.blinking { "on" } else { "off" });
                (true, None)
            }
            'O' => {
                if t.blinking {
                    t.blinking = false;
                    t.overlays = false;
                } else {
                    t.overlays = !t.overlays;
                }
                self.overmap_notice =
                    format!("Overlays: {}", if t.overlays { "on" } else { "off" });
                (true, None)
            }
            'G' => {
                t.map_notes = !t.map_notes;
                self.overmap_notice =
                    format!("Map notes: {}", if t.map_notes { "on" } else { "off" });
                (true, None)
            }
            'C' => {
                t.city_labels = !t.city_labels;
                self.overmap_notice =
                    format!("City labels: {}", if t.city_labels { "on" } else { "off" });
                (true, None)
            }
            'A' => {
                t.land_use_codes = !t.land_use_codes;
                self.overmap_notice = format!(
                    "Land use codes: {}",
                    if t.land_use_codes { "on" } else { "off" }
                );
                (true, None)
            }
            'V' => {
                t.map_reveals = !t.map_reveals;
                self.overmap_notice = format!(
                    "Map reveals: {}",
                    if t.map_reveals { "on" } else { "off" }
                );
                (true, None)
            }
            // Layers the sim does not have: toggle state
            // is real, the legend says there is no such
            // layer — never faked content.
            'H' => {
                t.hordes = !t.hordes;
                self.overmap_notice = if t.hordes {
                    "(no horde layer in sim)".to_string()
                } else {
                    "Hordes: off".to_string()
                };
                (true, None)
            }
            'w' => {
                t.weather = !t.weather;
                self.overmap_notice = if t.weather {
                    "(no per-cell weather layer)".to_string()
                } else {
                    "Weather: off".to_string()
                };
                (true, None)
            }
            'T' => {
                t.forest_trails = !t.forest_trails;
                self.overmap_notice = if t.forest_trails {
                    "(no forest-trail layer)".to_string()
                } else {
                    "Forest trails: off".to_string()
                };
                (true, None)
            }
            // TOGGLE_EXPLORED (E): real per-cell state.
            'E' => (true, Some(OvermapAction::ToggleExplored { pos: self.overmap_cursor })),
            // TOGGLE_FAST_TRAVEL (x/X): state only.
            'x' | 'X' => {
                t.fast_travel = !t.fast_travel;
                self.overmap_notice = format!(
                    "Fast travel: {}",
                    if t.fast_travel { "on" } else { "off" }
                );
                (true, None)
            }
            // TOGGLE_FAST_SCROLL (f).
            'f' => {
                t.fast_scroll = !t.fast_scroll;
                self.overmap_notice = format!(
                    "Fast scroll: {}",
                    if t.fast_scroll { "on" } else { "off" }
                );
                (true, None)
            }
            // CHOOSE_DESTINATION (W): destination marker.
            'W' => (true, Some(OvermapAction::ChooseDestination { pos: self.overmap_cursor })),
            // CENTER_ON_DESTINATION (c).
            'c' => {
                if let Some(d) = view.overmap.as_ref().and_then(|v| v.destination) {
                    self.overmap_cursor = d;
                    (true, None)
                } else {
                    (false, None)
                }
            }
            // GO_TO_DESTINATION (g): world refuses travel
            // execution (declared, no worldgen travel).
            'g' => (true, Some(OvermapAction::GoToDestination)),
            // MISSIONS (M): slice 5; world declares the gap.
            'M' => (true, Some(OvermapAction::Missions)),
            _ => (false, None),
        }
    }

    /// Overmap (slice 4): Classic glyph grid + legend
    /// sidebar (CDDA draw_ascii + draw_om_sidebar shape).
    /// The sprite layer over the published ids is the
    /// named engine remainder (overmap.rs); this grid is
    /// the no-tileset fallback + parity oracle, rendered
    /// in both styles (interim rule).
    fn render_overmap(&mut self, view: &UiView, layout: &Layout) {
        let (map_w, map_h, legend_x) = self.overmap_geometry(layout);
        let (sx, sy) = self.overmap_scale();
        let toggles = self.overmap_toggles;
        let cursor = self.overmap_cursor;
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(1, 0, "Overmap", COL_ACCENT, COL_BG);
        let Some(om) = &view.overmap else {
            g.text(1, 1, "(no overmap data)", COL_DIM, COL_BG);
            return;
        };
        // Danger-area cells (within a danger note's radius).
        let danger_cells: Vec<([i32; 3], i32)> = om
            .notes
            .iter()
            .filter_map(|(p, n)| n.danger_radius.map(|r| (*p, r)))
            .collect();
        let origin = [
            cursor[0] - (map_w as i32 / sx) / 2,
            cursor[1] - (map_h as i32 / sy) / 2,
        ];
        for cell in &om.cells {
            if cell.pos[2] != cursor[2] {
                continue;
            }
            let gx = (cell.pos[0] - origin[0]) * sx;
            let gy = 1 + (cell.pos[1] - origin[1]) * sy;
            if gx < 0 || gy < 1 || gx as usize >= map_w || gy as usize > map_h {
                continue;
            }
            let in_danger = toggles.overlays
                && danger_cells.iter().any(|(p, r)| {
                    (cell.pos[0] - p[0]).abs().max((cell.pos[1] - p[1]).abs()) <= *r
                });
            let mut bg = COL_BG;
            if in_danger {
                bg = [90, 30, 30, 255];
            }
            if toggles.map_reveals && cell.explored {
                bg = COL_HILITE_BG;
            }
            if cell.is_destination && toggles.overlays {
                bg = [90, 80, 30, 255];
            }
            if cell.is_cursor {
                bg = COL_HILITE_BG;
            }
            let (glyph, fg) = if cell.is_player && toggles.overlays {
                ('@', COL_WHITE)
            } else if toggles.overlays && cell.zone_marker.is_some() {
                // Slice 7 displayed-zone marker.
                ('Z', COL_YELLOW)
            } else if toggles.overlays && toggles.map_notes && cell.note_glyph.is_some() {
                (
                    cell.note_glyph.unwrap(),
                    if cell.danger_radius.is_some() { COL_LIGHT_RED } else { COL_YELLOW },
                )
            } else if toggles.land_use_codes {
                (cell.land_use_glyph.unwrap_or(cell.glyph), cell.color)
            } else {
                (cell.glyph, cell.color)
            };
            for dy in 0..sy {
                for dx in 0..sx {
                    let ch = if dx == 0 && dy == 0 { glyph } else { ' ' };
                    g.put((gx + dx) as usize, (gy + dy) as usize, ch, fg, bg);
                }
            }
        }
        // City label (scene place name at the player cell).
        if toggles.city_labels && !om.place_name.is_empty() {
            let gx = (om.player[0] - origin[0]) * sx + 2;
            let gy = 1 + (om.player[1] - origin[1]) * sy;
            if gx >= 0 && gy >= 1 && (gx as usize) < map_w && (gy as usize) <= map_h {
                let label: String = om
                    .place_name
                    .chars()
                    .take(map_w.saturating_sub(gx as usize))
                    .collect();
                g.text(gx as usize, gy as usize, &label, COL_LIGHT_GREEN, COL_BG);
            }
        }
        // Legend sidebar.
        let lx = legend_x;
        let mut ly = 0usize;
        let mut line = |g: &mut CellGrid, text: &str, fg: [u8; 4]| {
            if ly < layout.rows {
                let text: String = text
                    .chars()
                    .take(layout.cols.saturating_sub(lx + 1))
                    .collect();
                g.text(lx, ly, &text, fg, COL_BG);
                ly += 1;
            }
        };
        line(g, &format!("Overmap  z={}", cursor[2]), COL_ACCENT);
        if toggles.city_labels {
            line(g, &om.place_name, COL_LIGHT_GREEN);
        }
        if let Some(cell) = om.cursor_cell() {
            line(
                g,
                &format!("{} ({}, {}, {})", cell.name, cursor[0], cursor[1], cursor[2]),
                COL_FG,
            );
            line(g, &format!("sprite: {}", cell.sprite_id), COL_DIM);
            if let Some(note) = &cell.note {
                let (_, off) = crate::overmap::note_display(note);
                line(g, &format!("Note: {}", &note[off.min(note.len())..]), COL_YELLOW);
            }
            if let Some(r) = cell.danger_radius {
                line(g, &format!("DANGEROUS AREA! (R={r})"), COL_LIGHT_RED);
            }
            if let Some(zone) = &cell.zone_marker {
                line(g, &format!("Zone: {zone}"), COL_YELLOW);
            }
        }
        if let Some(d) = om.destination {
            line(g, &format!("Destination: ({}, {}, {})", d[0], d[1], d[2]), COL_YELLOW);
        }
        if toggles.fast_travel {
            line(g, "Fast travel: on", COL_YELLOW);
        }
        if !self.overmap_notice.is_empty() {
            // Wrap the notice to the legend width.
            let notice = self.overmap_notice.clone();
            let width = layout.cols.saturating_sub(lx + 1).max(10);
            let mut cur = String::new();
            for word in notice.split_whitespace() {
                if !cur.is_empty() && cur.len() + 1 + word.len() > width {
                    line(g, &cur, COL_LIGHT_BLUE);
                    cur = word.to_string();
                } else {
                    if !cur.is_empty() {
                        cur.push(' ');
                    }
                    cur.push_str(word);
                }
            }
            if !cur.is_empty() {
                line(g, &cur, COL_LIGHT_BLUE);
            }
        }
        line(g, "", COL_DIM);
        let on_off = |b: bool| if b { "on" } else { "off" };
        for (label, val) in [
            ("Overlays", toggles.overlays),
            ("Blinking", toggles.blinking),
            ("Map notes", toggles.map_notes),
            ("City labels", toggles.city_labels),
            ("Land use codes", toggles.land_use_codes),
            ("Map reveals", toggles.map_reveals),
            ("Hordes", toggles.hordes),
            ("Weather", toggles.weather),
            ("Forest trails", toggles.forest_trails),
            ("Fast travel", toggles.fast_travel),
            ("Fast scroll", toggles.fast_scroll),
        ] {
            line(g, &format!("{label}: {}", on_off(val)), COL_DIM);
        }
        line(g, "", COL_DIM);
        for hint in [
            "hjkl/yubn move  0 center",
            "N note  D delete  R danger",
            "L notes  / search  ; look",
            "W destination  g go  c center",
            "O/C/G/A/V/H/w/T/B/E toggles",
            "x fast travel  f fast scroll",
            "z/Z zoom  </> level",
            "m/Esc/q close",
        ] {
            line(g, hint, COL_DIM);
        }
        // Modal sub-mode surfaces.
        match &self.overmap_mode {
            OvermapMode::Map => {}
            OvermapMode::NoteEntry { buf, then_danger, .. } => {
                let title = if *then_danger { "Create a danger note." } else { "Note:" };
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(1, y, &format!("{title} {buf}_"), COL_YELLOW, COL_HILITE_BG);
            }
            OvermapMode::DangerRadius { buf, .. } => {
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(
                    1,
                    y,
                    &format!("Danger radius in overmap squares? (0-20) {buf}_"),
                    COL_LIGHT_RED,
                    COL_HILITE_BG,
                );
            }
            OvermapMode::Confirm { prompt, .. } => {
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(1, y, &format!("{prompt} (y/n)"), COL_YELLOW, COL_HILITE_BG);
            }
            OvermapMode::SearchEntry { buf } => {
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(1, y, &format!("Search term: {buf}_"), COL_YELLOW, COL_HILITE_BG);
            }
            OvermapMode::SearchResults { term, results, idx, .. } => {
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(
                    1,
                    y,
                    &format!(
                        "Search: {term}  {}/{}  Tab next  Enter confirm  Esc quit",
                        idx + 1,
                        results.len()
                    ),
                    COL_YELLOW,
                    COL_HILITE_BG,
                );
            }
            OvermapMode::NotesList { cursor: list_cursor } => {
                // Notes list over the legend (CDDA uilist).
                let x0 = legend_x.saturating_sub(20);
                let w = layout.cols.saturating_sub(x0);
                g.fill_bg(x0, 0, w, layout.rows, COL_BG);
                g.text_bold(
                    x0 + 1,
                    0,
                    &format!("Map notes ({})", om.notes.len()),
                    COL_ACCENT,
                    COL_BG,
                );
                g.text(
                    x0 + 1,
                    1,
                    "Enter center  E edit  R danger  D delete  Esc close",
                    COL_DIM,
                    COL_BG,
                );
                for (i, (pos, note)) in om.notes.iter().enumerate() {
                    let y = 3 + i;
                    if y >= layout.rows.saturating_sub(1) {
                        break;
                    }
                    let (glyph, off) = crate::overmap::note_display(&note.text);
                    let danger = match note.danger_radius {
                        Some(r) => format!("  DANGEROUS AREA! (R={r})"),
                        None => String::new(),
                    };
                    let marker = if i == *list_cursor { ">" } else { " " };
                    let bg = if i == *list_cursor { COL_HILITE_BG } else { COL_BG };
                    g.fill_bg(x0, y, w, 1, bg);
                    g.text(
                        x0 + 1,
                        y,
                        &format!(
                            "{marker} [{glyph}] {}  ({}, {}){danger}",
                            &note.text[off.min(note.text.len())..],
                            pos[0],
                            pos[1]
                        ),
                        COL_FG,
                        bg,
                    );
                }
                if om.notes.is_empty() {
                    g.text(x0 + 1, 3, "(no map notes)", COL_DIM, COL_BG);
                }
            }
        }
    }

    // ---- Classic-menus slice 5: missions / factions /
    // diary / scores -----------------------------------
    //
    // Interim Classic in both styles (no MenuView/HudView
    // publish), exactly as slices 1-4. Keys are CDDA's
    // contexts (mission_ui.cpp, faction.cpp display(),
    // diary_ui.cpp, scores_ui.cpp): navigate_ui_list
    // (j/k/arrows/PgUp/PgDn/Home/End), leftright +
    // NEXT_TAB for tabs/panes (PREV_TAB/BackTab is not
    // representable in sim input — the crafting
    // declaration), CONFIRM, QUIT (Esc/q/Q/space, the
    // generic QUIT binding), HELP_KEYBINDINGS (`?`,
    // world-intercepted). World-mutating keys return an
    // action for the centralized rules.rs dispatchers.

    fn mission_tab_status(tab: usize) -> crate::missions::MissionStatus {
        use crate::missions::MissionStatus;
        match tab {
            1 => MissionStatus::Completed,
            2 => MissionStatus::Failed,
            _ => MissionStatus::Active,
        }
    }

    /// Missions in the current tab, add order.
    fn mission_rows<'a>(&self, view: &'a UiView) -> Vec<&'a UiMission> {
        let status = Self::mission_tab_status(self.mission_tab);
        view.missions.iter().filter(|m| m.status == status).collect()
    }

    /// Missions keys. Returns (changed, action).
    pub fn apply_missions_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<MissionAction>) {
        let len = self.mission_rows(view).len();
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return (changed, None);
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = self.mission_prev;
                return (true, None);
            }
            k if k == KEY_TAB || k == KEY_RIGHT => {
                self.mission_tab = (self.mission_tab + 1) % 3;
                self.cursor = 0;
                return (true, None);
            }
            k if k == KEY_LEFT => {
                self.mission_tab = (self.mission_tab + 2) % 3;
                self.cursor = 0;
                return (true, None);
            }
            k if k == KEY_ENTER => {
                // CONFIRM: set current objective, ACTIVE
                // tab only (mission_ui.cpp).
                if self.mission_tab == 0 {
                    if let Some(m) = self.mission_rows(view).get(self.cursor) {
                        return (true, Some(MissionAction::SetObjective { id: m.id }));
                    }
                }
                return (false, None);
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q' | 'Q' | ' ') => {
                self.state = self.mission_prev;
                (true, None)
            }
            Some('l') => {
                self.mission_tab = (self.mission_tab + 1) % 3;
                self.cursor = 0;
                (true, None)
            }
            Some('h') => {
                self.mission_tab = (self.mission_tab + 2) % 3;
                self.cursor = 0;
                (true, None)
            }
            _ => (false, None),
        }
    }

    /// Factions keys (pure view state: CONFIRM talks to a
    /// follower / renames a camp in CDDA — the sim has
    /// neither, so CONFIRM is an honest no-op, declared).
    pub fn apply_factions_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let len = if self.faction_tab == 2 {
            view.factions.len()
        } else {
            0
        };
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return changed;
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_TAB || k == KEY_RIGHT => {
                self.faction_tab = (self.faction_tab + 1) % 5;
                self.cursor = 0;
                return true;
            }
            k if k == KEY_LEFT => {
                self.faction_tab = (self.faction_tab + 4) % 5;
                self.cursor = 0;
                return true;
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q' | 'Q' | ' ') => {
                self.state = UiState::Gameplay;
                true
            }
            Some('l') => {
                self.faction_tab = (self.faction_tab + 1) % 5;
                self.cursor = 0;
                true
            }
            Some('h') => {
                self.faction_tab = (self.faction_tab + 4) % 5;
                self.cursor = 0;
                true
            }
            _ => false,
        }
    }

    /// Diary keys. Returns (changed, action). Modal
    /// sub-modes (edit/query) capture first.
    pub fn apply_diary_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<DiaryAction>) {
        let pages = view.diary.as_ref().map_or(0, |d| d.pages.len());
        if self.diary_page >= pages {
            self.diary_page = pages.saturating_sub(1);
        }
        match std::mem::replace(&mut self.diary_mode, DiaryMode::Normal) {
            DiaryMode::Edit { idx, mut buf } => {
                match key_code {
                    k if k == KEY_ENTER => {
                        return (true, Some(DiaryAction::SetPageText { idx, text: buf }));
                    }
                    k if k == KEY_ESCAPE => return (true, None),
                    k if k == KEY_BACKSPACE => {
                        buf.pop();
                    }
                    k if (32..127).contains(&k) => {
                        if let Some(c) = char::from_u32(k as u32) {
                            buf.push(c);
                        }
                    }
                    _ => {}
                }
                self.diary_mode = DiaryMode::Edit { idx, buf };
                return (true, None);
            }
            DiaryMode::ConfirmDelete { idx } => {
                return match char::from_u32(key_code as u32) {
                    Some('y' | 'Y') => (true, Some(DiaryAction::DeletePage { idx })),
                    _ => (true, None),
                };
            }
            DiaryMode::ConfirmExport => {
                return match char::from_u32(key_code as u32) {
                    Some('y' | 'Y') => (true, Some(DiaryAction::Export)),
                    _ => (true, None),
                };
            }
            DiaryMode::Normal => {}
        }
        // Pane navigation (leftright / NEXT_TAB cycles
        // PAGE -> CHANGE -> TEXT, diary_ui.cpp).
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return (true, None);
            }
            k if k == KEY_TAB || k == KEY_RIGHT => {
                self.diary_pane = (self.diary_pane + 1) % 3;
                self.diary_scroll = 0;
                return (true, None);
            }
            k if k == KEY_LEFT => {
                self.diary_pane = (self.diary_pane + 2) % 3;
                self.diary_scroll = 0;
                return (true, None);
            }
            k if k == KEY_ENTER => {
                // CONFIRM = edit text (string editor).
                if pages > 0 {
                    let text = view
                        .diary
                        .as_ref()
                        .and_then(|d| d.pages.get(self.diary_page))
                        .map(|p| p.text.clone())
                        .unwrap_or_default();
                    self.diary_mode = DiaryMode::Edit {
                        idx: self.diary_page,
                        buf: text,
                    };
                    return (true, None);
                }
                return (false, None);
            }
            k if k == KEY_UP || k == KEY_DOWN || k == KEY_PAGE_UP || k == KEY_PAGE_DOWN
                || k == KEY_HOME || k == KEY_END =>
            {
                let delta = match key_code {
                    k if k == KEY_UP => -1,
                    k if k == KEY_DOWN => 1,
                    k if k == KEY_PAGE_UP => -10,
                    k if k == KEY_PAGE_DOWN => 10,
                    k if k == KEY_HOME => i32::MIN / 2,
                    _ => i32::MAX / 2,
                };
                return (self.diary_move(delta, view), None);
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            // QUIT (generic binding ESC/q/Q/SPACE).
            Some('q' | 'Q' | ' ') => {
                self.state = UiState::Gameplay;
                (true, None)
            }
            Some('l') => {
                self.diary_pane = (self.diary_pane + 1) % 3;
                self.diary_scroll = 0;
                (true, None)
            }
            Some('h') => {
                self.diary_pane = (self.diary_pane + 2) % 3;
                self.diary_scroll = 0;
                (true, None)
            }
            Some('j') => (self.diary_move(1, view), None),
            Some('k') => (self.diary_move(-1, view), None),
            // NEW_PAGE (n): world creates, cursor follows
            // to the new last page (rules.rs sets it via
            // `diary_goto_last_page` after execution).
            Some('n') => (true, Some(DiaryAction::NewPage)),
            Some('d') => {
                if pages > 0 {
                    self.diary_mode = DiaryMode::ConfirmDelete {
                        idx: self.diary_page,
                    };
                    (true, None)
                } else {
                    (false, None)
                }
            }
            Some('e') => {
                self.diary_mode = DiaryMode::ConfirmExport;
                (true, None)
            }
            // VIEW_SCORES (v).
            Some('v') => {
                self.state = UiState::Scores;
                self.scores_tab = 0;
                (true, None)
            }
            _ => (false, None),
        }
    }

    /// navigate_ui_list within the focused diary pane.
    fn diary_move(&mut self, delta: i32, view: &UiView) -> bool {
        let Some(diary) = &view.diary else {
            return false;
        };
        let (cur, len) = match self.diary_pane {
            0 => (self.diary_page, diary.pages.len()),
            1 => (
                self.diary_change,
                diary
                    .pages
                    .get(self.diary_page)
                    .map_or(0, |p| p.changes.len()),
            ),
            _ => (self.diary_scroll, usize::MAX / 2),
        };
        if len == 0 {
            return false;
        }
        let next = (cur as i64 + delta as i64).clamp(0, len as i64 - 1) as usize;
        if next == cur {
            return false;
        }
        match self.diary_pane {
            0 => {
                self.diary_page = next;
                self.diary_change = 0;
                self.diary_scroll = 0;
            }
            1 => self.diary_change = next,
            _ => self.diary_scroll = next,
        }
        true
    }

    /// After NEW_PAGE execution: cursor to the new page,
    /// pane back to pages (diary_ui.cpp).
    pub fn diary_goto_last_page(&mut self, pages: usize) {
        self.diary_page = pages.saturating_sub(1);
        self.diary_pane = 0;
        self.diary_change = 0;
        self.diary_scroll = 0;
    }

    /// Scores keys (pure view state; Esc/q returns to
    /// Diary, the window it opened from).
    pub fn apply_scores_key(&mut self, key_code: i32, _view: &UiView) -> bool {
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Diary;
                return true;
            }
            k if k == KEY_TAB || k == KEY_RIGHT => {
                self.scores_tab = (self.scores_tab + 1) % 4;
                return true;
            }
            k if k == KEY_LEFT => {
                self.scores_tab = (self.scores_tab + 3) % 4;
                return true;
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q' | 'Q' | ' ') => {
                self.state = UiState::Diary;
                true
            }
            Some('l') => {
                self.scores_tab = (self.scores_tab + 1) % 4;
                true
            }
            Some('h') => {
                self.scores_tab = (self.scores_tab + 3) % 4;
                true
            }
            _ => false,
        }
    }

    // ---- Classic-menus slice 6: bionics / mutations /
    // medical / body status / sort armor -------------
    //
    // Keyboard is CDDA 0.I-1's contexts exactly
    // (keybindings.json + bionics_ui.cpp /
    // mutation_ui.cpp / medical_ui.cpp / bodygraph.cpp /
    // armor_layers.cpp). Load-bearing subtleties:
    // - BIONICS/MUTATIONS register updown (8/2/arrows
    //   only): j/k/h/l are invlets there, NOT navigation.
    // - MEDICAL/SORT_ARMOR register cardinal (j/k/h/l).
    // - BODYGRAPH registers navigate_ui_list (j/k +
    //   PgUp/PgDn/Home/End).
    // - QUIT is the generic Esc/q/Q/Space in all five;
    //   in bionics QUIT wins over an assigned q invlet,
    //   in mutations an assigned q activates first
    //   (the char handler runs before QUIT there).

    /// Bionics rows for the current tab, sorted per
    /// `bionic_sort` (CDDA power sort: fueled first at
    /// -1 kJ x efficiency, then act+over-time; ties by
    /// name — bionics_ui.cpp sort_bionics).
    pub fn bionic_display_rows(&self, view: &UiView) -> Vec<UiBionicRow> {
        let mut rows: Vec<UiBionicRow> = view
            .bionics
            .iter()
            .filter(|r| r.activatable == (self.bionic_tab == 0))
            .cloned()
            .collect();
        match self.bionic_sort {
            BionicSort::None => {}
            BionicSort::Name => {
                rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            }
            BionicSort::Manual => rows.sort_by_key(|r| {
                crate::world::INVLET_CHARS
                    .find(r.invlet)
                    .unwrap_or(usize::MAX)
            }),
            BionicSort::Power => {
                let key = |r: &UiBionicRow| -> i64 {
                    if r.fueled {
                        (-1000.0 * r.fuel_efficiency as f64) as i64
                    } else {
                        r.act_j + r.react_j
                    }
                };
                rows.sort_by(|a, b| {
                    key(a)
                        .cmp(&key(b))
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
        }
        rows
    }

    /// Bionics keys. Returns (changed, action).
    pub fn apply_bionics_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<BionicAction>) {
        let rows = self.bionic_display_rows(view);
        let len = rows.len();
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        let cur = rows.get(self.cursor).cloned();
        // Modal sub-modes capture first.
        match self.bionic_mode {
            BionicMode::SortPick => {
                self.bionic_mode = BionicMode::Normal;
                return match char::from_u32(key_code as u32) {
                    Some('p') => {
                        self.bionic_sort = BionicSort::Power;
                        self.cursor = 0;
                        (true, None)
                    }
                    Some('n') => {
                        self.bionic_sort = BionicSort::Name;
                        self.cursor = 0;
                        (true, None)
                    }
                    Some('i') => {
                        self.bionic_sort = BionicSort::Manual;
                        self.cursor = 0;
                        (true, None)
                    }
                    Some('o') => {
                        self.bionic_sort = BionicSort::None;
                        self.cursor = 0;
                        (true, None)
                    }
                    _ => (true, None),
                };
            }
            BionicMode::ReassignLetter { index } => {
                if key_code == KEY_ESCAPE {
                    self.bionic_mode = BionicMode::Normal;
                    return (true, None);
                }
                if let Some(c) = char::from_u32(key_code as u32) {
                    if crate::world::INVLET_CHARS.contains(c) {
                        self.bionic_mode = BionicMode::Normal;
                        return (true, Some(BionicAction::Reassign { index, invlet: c }));
                    }
                    if c == ' ' {
                        self.bionic_mode = BionicMode::Normal;
                        return (
                            true,
                            Some(BionicAction::Reassign { index, invlet: '\0' }),
                        );
                    }
                }
                return (true, None);
            }
            BionicMode::ReassignPick => {
                // Pick the row (Enter or its invlet), Esc
                // cancels (CDDA reassigning mode).
                if key_code == KEY_ESCAPE {
                    self.bionic_mode = BionicMode::Normal;
                    return (true, None);
                }
                if key_code == KEY_ENTER {
                    if let Some(r) = cur {
                        self.bionic_mode = BionicMode::ReassignLetter { index: r.index };
                    } else {
                        self.bionic_mode = BionicMode::Normal;
                    }
                    return (true, None);
                }
                if let Some(c) = char::from_u32(key_code as u32) {
                    if let Some(pos) = rows.iter().position(|r| r.invlet == c && c != '\0') {
                        self.cursor = pos;
                        self.bionic_mode =
                            BionicMode::ReassignLetter { index: rows[pos].index };
                        return (true, None);
                    }
                }
                if let Some(changed) = self.updown_nav(key_code, len) {
                    return (changed, None);
                }
                return (true, None);
            }
            BionicMode::Normal => {}
        }
        if let Some(changed) = self.updown_nav(key_code, len) {
            self.bionic_scroll = 0;
            return (changed, None);
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return (true, None);
            }
            k if k == KEY_TAB => {
                self.bionic_tab = (self.bionic_tab + 1) % 2;
                self.cursor = 0;
                self.bionic_scroll = 0;
                return (true, None);
            }
            k if k == KEY_ENTER => {
                return match cur {
                    Some(r) => (true, Some(BionicAction::Toggle { index: r.index })),
                    None => (false, None),
                };
            }
            _ => {}
        }
        let Some(c) = char::from_u32(key_code as u32) else {
            return (false, None);
        };
        // QUIT wins over invlets in bionics (the action
        // resolves before ANY_INPUT there).
        if matches!(c, 'q' | 'Q' | ' ') {
            self.state = UiState::Gameplay;
            return (true, None);
        }
        match c {
            '!' => {
                self.bionic_examine = !self.bionic_examine;
                self.bionic_scroll = 0;
                (true, None)
            }
            's' => {
                self.bionic_mode = BionicMode::SortPick;
                (true, None)
            }
            '=' => {
                self.bionic_mode = BionicMode::ReassignPick;
                (true, None)
            }
            'R' => match cur {
                Some(r) => (true, Some(BionicAction::Refuel { index: r.index })),
                None => (false, None),
            },
            'S' => match cur {
                Some(r) => (true, Some(BionicAction::ToggleSafeFuel { index: r.index })),
                None => (false, None),
            },
            'A' => match cur {
                Some(r) => (true, Some(BionicAction::ToggleAutoStart { index: r.index })),
                None => (false, None),
            },
            'H' => match cur {
                Some(r) => (true, Some(BionicAction::ToggleSprite { index: r.index })),
                None => (false, None),
            },
            '<' | ',' => {
                self.bionic_scroll = self.bionic_scroll.saturating_sub(1);
                (true, None)
            }
            '>' | '.' => {
                self.bionic_scroll += 1;
                (true, None)
            }
            _ => {
                // ANY_INPUT invlet: jump + activate (or
                // jump + examine in examine mode).
                if let Some(pos) = rows.iter().position(|r| r.invlet == c && c != '\0') {
                    self.cursor = pos;
                    self.bionic_scroll = 0;
                    if self.bionic_examine {
                        return (true, None);
                    }
                    return (
                        true,
                        Some(BionicAction::Toggle { index: rows[pos].index }),
                    );
                }
                (false, None)
            }
        }
    }

    /// updown navigation (BIONICS/MUTATIONS): 8/2 and
    /// arrows only — j/k are invlets in those contexts.
    fn updown_nav(&mut self, key_code: i32, len: usize) -> Option<bool> {
        match key_code {
            k if k == KEY_UP => Some(self.move_cursor(-1, len)),
            k if k == KEY_DOWN => Some(self.move_cursor(1, len)),
            _ => match char::from_u32(key_code as u32) {
                Some('8') => Some(self.move_cursor(-1, len)),
                Some('2') => Some(self.move_cursor(1, len)),
                _ => None,
            },
        }
    }

    /// Mutations rows for the current tab (add order;
    /// CDDA lists in cached_mutations order).
    pub fn mutation_display_rows(&self, view: &UiView) -> Vec<UiMutationRow> {
        view.mutations
            .iter()
            .filter(|r| r.active == (self.mutation_tab == 0))
            .cloned()
            .collect()
    }

    /// Mutations keys. Returns (changed, action).
    pub fn apply_mutations_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<MutationAction>) {
        let rows = self.mutation_display_rows(view);
        let len = rows.len();
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        let cur = rows.get(self.cursor).cloned();
        match self.mutation_mode {
            MutationMode::Hiding => {
                // `,` hiding mode: invlet toggles sprite;
                // Esc/q exits the mode (mutation_ui.cpp).
                if key_code == KEY_ESCAPE {
                    self.mutation_mode = MutationMode::Normal;
                    return (true, None);
                }
                if let Some(c) = char::from_u32(key_code as u32) {
                    if let Some(pos) = rows.iter().position(|r| r.invlet == c && c != '\0') {
                        self.cursor = pos;
                        return (
                            true,
                            Some(MutationAction::ToggleSprite { index: rows[pos].index }),
                        );
                    }
                    if matches!(c, 'q' | 'Q' | ' ' | ',') {
                        self.mutation_mode = MutationMode::Normal;
                        return (true, None);
                    }
                }
                if let Some(changed) = self.updown_nav(key_code, len) {
                    return (changed, None);
                }
                return (true, None);
            }
            MutationMode::ReassignLetter { index } => {
                if key_code == KEY_ESCAPE {
                    self.mutation_mode = MutationMode::Normal;
                    return (true, None);
                }
                if let Some(c) = char::from_u32(key_code as u32) {
                    if crate::world::INVLET_CHARS.contains(c) {
                        self.mutation_mode = MutationMode::Normal;
                        return (true, Some(MutationAction::Reassign { index, invlet: c }));
                    }
                    if c == ' ' {
                        self.mutation_mode = MutationMode::Normal;
                        return (
                            true,
                            Some(MutationAction::Reassign { index, invlet: '\0' }),
                        );
                    }
                }
                return (true, None);
            }
            MutationMode::ReassignPick => {
                if key_code == KEY_ESCAPE {
                    self.mutation_mode = MutationMode::Normal;
                    return (true, None);
                }
                if key_code == KEY_ENTER {
                    if let Some(r) = cur {
                        self.mutation_mode =
                            MutationMode::ReassignLetter { index: r.index };
                    } else {
                        self.mutation_mode = MutationMode::Normal;
                    }
                    return (true, None);
                }
                if let Some(c) = char::from_u32(key_code as u32) {
                    if let Some(pos) = rows.iter().position(|r| r.invlet == c && c != '\0') {
                        self.cursor = pos;
                        self.mutation_mode =
                            MutationMode::ReassignLetter { index: rows[pos].index };
                        return (true, None);
                    }
                }
                if let Some(changed) = self.updown_nav(key_code, len) {
                    return (changed, None);
                }
                return (true, None);
            }
            MutationMode::Normal => {}
        }
        if let Some(changed) = self.updown_nav(key_code, len) {
            self.mutation_scroll = 0;
            return (changed, None);
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return (true, None);
            }
            k if k == KEY_TAB => {
                self.mutation_tab = (self.mutation_tab + 1) % 2;
                self.cursor = 0;
                self.mutation_scroll = 0;
                return (true, None);
            }
            k if k == KEY_ENTER => {
                return match cur {
                    Some(r) => (true, Some(MutationAction::Toggle { index: r.index })),
                    None => (false, None),
                };
            }
            _ => {}
        }
        let Some(c) = char::from_u32(key_code as u32) else {
            return (false, None);
        };
        match c {
            '!' => {
                self.mutation_examine = !self.mutation_examine;
                self.mutation_scroll = 0;
                (true, None)
            }
            ',' => {
                self.mutation_mode = MutationMode::Hiding;
                (true, None)
            }
            '=' => {
                self.mutation_mode = MutationMode::ReassignPick;
                (true, None)
            }
            '<' => {
                self.mutation_scroll = self.mutation_scroll.saturating_sub(1);
                (true, None)
            }
            '>' => {
                self.mutation_scroll += 1;
                (true, None)
            }
            _ => {
                // Invlet first (mutations char handler runs
                // before QUIT): an assigned q activates.
                if let Some(pos) = rows.iter().position(|r| r.invlet == c && c != '\0') {
                    self.cursor = pos;
                    self.mutation_scroll = 0;
                    if self.mutation_examine {
                        return (true, None);
                    }
                    return (
                        true,
                        Some(MutationAction::Toggle { index: rows[pos].index }),
                    );
                }
                if matches!(c, 'q' | 'Q' | ' ') {
                    self.state = UiState::Gameplay;
                    return (true, None);
                }
                (false, None)
            }
        }
    }

    /// Medical STATS column lines (label, value):
    /// CDDA disp_medical stats over the sim's real
    /// stats/vitals/speed.
    pub fn medical_stat_lines(view: &UiView) -> Vec<(String, String)> {
        let v = view.character.vitals;
        vec![
            ("Current Speed".to_string(), format!("{}", view.speed)),
            ("Strength".to_string(), format!("{}", view.stats.strength)),
            ("Dexterity".to_string(), format!("{}", view.stats.dexterity)),
            ("Intelligence".to_string(), format!("{}", view.stats.intelligence)),
            ("Perception".to_string(), format!("{}", view.stats.perception)),
            ("Pain".to_string(), format!("{}", v.pain)),
            ("Hunger".to_string(), format!("{}", v.hunger)),
            ("Thirst".to_string(), format!("{}", v.thirst)),
            ("Weariness".to_string(), format!("{}", v.weariness)),
            ("Focus".to_string(), format!("{}", v.focus)),
            ("Mood".to_string(), format!("{}", v.mood)),
            ("Stamina".to_string(), format!("{}%", v.stamina_percent)),
        ]
    }

    fn medical_col_len(&self, view: &UiView, col: usize) -> usize {
        match col {
            0 => view.part_rows.len(),
            1 => view.character.effects.len().max(1),
            _ => Self::medical_stat_lines(view).len(),
        }
    }

    /// Medical keys (pure view; APPLY `A` is intercepted
    /// in rules.rs — it opens the Apply verb selector).
    pub fn apply_medical_key(&mut self, key_code: i32, view: &UiView) -> bool {
        for col in 0..3 {
            let len = self.medical_col_len(view, col);
            if self.medical_cursors[col] >= len {
                self.medical_cursors[col] = len.saturating_sub(1);
            }
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            k if k == KEY_LEFT => {
                self.medical_col = (self.medical_col + 2) % 3;
                return true;
            }
            k if k == KEY_RIGHT => {
                self.medical_col = (self.medical_col + 1) % 3;
                return true;
            }
            k if k == KEY_UP => return self.medical_move(view, -1),
            k if k == KEY_DOWN => return self.medical_move(view, 1),
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q' | 'Q' | ' ') => {
                self.state = UiState::Gameplay;
                true
            }
            Some('h') => {
                self.medical_col = (self.medical_col + 2) % 3;
                true
            }
            Some('l') => {
                self.medical_col = (self.medical_col + 1) % 3;
                true
            }
            Some('k') => self.medical_move(view, -1),
            Some('j') => self.medical_move(view, 1),
            Some('<' | ',') => {
                self.medical_scroll = self.medical_scroll.saturating_sub(1);
                true
            }
            Some('>' | '.') => {
                self.medical_scroll += 1;
                true
            }
            _ => false,
        }
    }

    fn medical_move(&mut self, view: &UiView, delta: i32) -> bool {
        let col = self.medical_col;
        let len = self.medical_col_len(view, col);
        if len == 0 {
            return false;
        }
        let cur = self.medical_cursors[col] as i32;
        let next = (cur + delta).clamp(0, len as i32 - 1) as usize;
        if next == self.medical_cursors[col] {
            return false;
        }
        self.medical_cursors[col] = next;
        self.medical_scroll = 0;
        true
    }

    /// Body-status keys (pure view; BODYGRAPH
    /// navigate_ui_list + scroll info). CONFIRM/RIGHT
    /// enter CDDA's nested sub-part graph — the sim's
    /// six-part model has no sub-parts, so they are an
    /// honest no-op (declared).
    pub fn apply_body_key(&mut self, key_code: i32, view: &UiView) -> bool {
        let len = view.part_rows.len();
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            self.body_scroll = 0;
            return changed;
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return true;
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q' | 'Q' | ' ') => {
                self.state = UiState::Gameplay;
                true
            }
            Some('<' | ',') => {
                self.body_scroll = self.body_scroll.saturating_sub(1);
                true
            }
            Some('>' | '.') => {
                self.body_scroll += 1;
                true
            }
            _ => false,
        }
    }

    /// Sort-armor tabs: All + the six parts (CDDA tabs
    /// are every bodypart + All; the sim's part set is
    /// the six-part model, All first — declared).
    pub const SORT_TABS: [&'static str; 7] = [
        "All", "Head", "Torso", "L Arm", "R Arm", "L Leg", "R Leg",
    ];

    /// Worn rows for the current sort tab, worn order.
    pub fn sort_display_rows(&self, view: &UiView) -> Vec<UiWornRow> {
        if self.sort_tab == 0 {
            return view.worn_rows.clone();
        }
        let cover = ["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"]
            [self.sort_tab - 1];
        view.worn_rows
            .iter()
            .filter(|r| r.covers.iter().any(|c| c == cover))
            .cloned()
            .collect()
    }

    /// Sort-armor keys. Returns (changed, action);
    /// EQUIP_ARMOR/EQUIP_ARMOR_HERE return the Equip
    /// pseudo-action through `sort_equip_request`
    /// (rules.rs opens the shared Wear selector).
    pub fn apply_sort_armor_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<SortArmorAction>) {
        let rows = self.sort_display_rows(view);
        let len = rows.len();
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        let cur = rows.get(self.cursor).cloned();
        // Modal query_yn / help capture first.
        match self.sort_mode {
            SortMode::ConfirmRemove { id } => {
                self.sort_mode = SortMode::Normal;
                return match char::from_u32(key_code as u32) {
                    Some('y' | 'Y') => (true, Some(SortArmorAction::Remove { id })),
                    _ => (true, None),
                };
            }
            SortMode::ConfirmSide { id } => {
                self.sort_mode = SortMode::Normal;
                return match char::from_u32(key_code as u32) {
                    Some('y' | 'Y') => (true, Some(SortArmorAction::ChangeSide { id })),
                    _ => (true, None),
                };
            }
            SortMode::ConfirmAssign => {
                self.sort_mode = SortMode::Normal;
                return match char::from_u32(key_code as u32) {
                    Some('y' | 'Y') => (true, Some(SortArmorAction::AssignInvlets)),
                    _ => (true, None),
                };
            }
            SortMode::UsageHelp => {
                if key_code == KEY_ESCAPE
                    || matches!(char::from_u32(key_code as u32), Some('q' | 'Q' | ' '))
                {
                    self.sort_mode = SortMode::Normal;
                }
                return (true, None);
            }
            SortMode::Normal => {}
        }
        // Cursor movement; with a piece selected for
        // moving (MOVE_ARMOR), movement splices it in
        // the worn order (armor_layers.cpp).
        let nav = match key_code {
            k if k == KEY_UP => Some(-1),
            k if k == KEY_DOWN => Some(1),
            k if k == KEY_PAGE_UP => Some(-10),
            k if k == KEY_PAGE_DOWN => Some(10),
            _ => match char::from_u32(key_code as u32) {
                Some('k') => Some(-1),
                Some('j') => Some(1),
                _ => None,
            },
        };
        if let Some(delta) = nav {
            if len == 0 {
                return (false, None);
            }
            let next = (self.cursor as i32 + delta).clamp(0, len as i32 - 1) as usize;
            if next == self.cursor {
                return (false, None);
            }
            if let Some(sel_id) = self.sort_selected {
                // Splice in the FULL worn order: from the
                // selected piece's worn index to the
                // target row's worn index.
                let from = view.worn_rows.iter().position(|r| r.id == sel_id);
                let to_id = rows[next].id;
                let to = view.worn_rows.iter().position(|r| r.id == to_id);
                self.cursor = next;
                self.sort_scroll = 0;
                if let (Some(from), Some(to)) = (from, to) {
                    if from != to {
                        return (true, Some(SortArmorAction::Move { from, to }));
                    }
                }
                return (true, None);
            }
            self.cursor = next;
            self.sort_scroll = 0;
            return (true, None);
        }
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return (true, None);
            }
            k if k == KEY_TAB || k == KEY_RIGHT => {
                self.sort_tab = (self.sort_tab + 1) % Self::SORT_TABS.len();
                self.cursor = 0;
                self.sort_scroll = 0;
                return (true, None);
            }
            k if k == KEY_LEFT => {
                self.sort_tab =
                    (self.sort_tab + Self::SORT_TABS.len() - 1) % Self::SORT_TABS.len();
                self.cursor = 0;
                self.sort_scroll = 0;
                return (true, None);
            }
            k if k == KEY_ENTER => {
                return (self.sort_toggle_select(cur.as_ref()), None);
            }
            k if k == KEY_F1 => {
                self.sort_mode = SortMode::UsageHelp;
                return (true, None);
            }
            _ => {}
        }
        let Some(c) = char::from_u32(key_code as u32) else {
            return (false, None);
        };
        match c {
            'q' | 'Q' | ' ' => {
                self.state = UiState::Gameplay;
                (true, None)
            }
            'h' => {
                self.sort_tab =
                    (self.sort_tab + Self::SORT_TABS.len() - 1) % Self::SORT_TABS.len();
                self.cursor = 0;
                (true, None)
            }
            'l' => {
                self.sort_tab = (self.sort_tab + 1) % Self::SORT_TABS.len();
                self.cursor = 0;
                (true, None)
            }
            's' => (self.sort_toggle_select(cur.as_ref()), None),
            'S' => {
                self.sort_selected = None;
                (true, Some(SortArmorAction::SortLayers))
            }
            'c' => match cur {
                Some(r) if r.sided => {
                    self.sort_mode = SortMode::ConfirmSide { id: r.id };
                    (true, None)
                }
                Some(r) => {
                    self.slice6_notice =
                        format!("The {} cannot be worn on either side.", r.name);
                    (true, None)
                }
                None => (false, None),
            },
            'u' => match cur {
                Some(r) if r.integrated => {
                    self.slice6_notice =
                        "You can't remove your integrated armor!".to_string();
                    (true, None)
                }
                Some(r) => {
                    self.sort_mode = SortMode::ConfirmRemove { id: r.id };
                    (true, None)
                }
                None => (false, None),
            },
            'H' => match cur {
                Some(r) => (true, Some(SortArmorAction::ToggleHidden { id: r.id })),
                None => (false, None),
            },
            'r' => {
                self.sort_mode = SortMode::ConfirmAssign;
                (true, None)
            }
            '<' | ',' => {
                self.sort_scroll = self.sort_scroll.saturating_sub(1);
                (true, None)
            }
            '>' | '.' => {
                self.sort_scroll += 1;
                (true, None)
            }
            // EQUIP_ARMOR / EQUIP_ARMOR_HERE are handled
            // in rules.rs (they open the Wear selector).
            _ => (false, None),
        }
    }

    /// MOVE_ARMOR toggle (slice 6): select/deselect the
    /// cursor piece for reordering. Integrated armor
    /// cannot move (CDDA popup, as notice).
    fn sort_toggle_select(&mut self, cur: Option<&UiWornRow>) -> bool {
        let Some(r) = cur else {
            return false;
        };
        if self.sort_selected == Some(r.id) {
            self.sort_selected = None;
            return true;
        }
        if r.integrated {
            self.slice6_notice =
                "Can't move your integrated armor!".to_string();
            return true;
        }
        self.sort_selected = Some(r.id);
        true
    }

    /// Worn-order insert index for EQUIP_ARMOR_HERE:
    /// the cursor row's worn index (0 when the tab list
    /// is empty — innermost).
    pub fn sort_insert_index(&self, view: &UiView) -> usize {
        let rows = self.sort_display_rows(view);
        match rows.get(self.cursor) {
            Some(r) => view
                .worn_rows
                .iter()
                .position(|w| w.id == r.id)
                .unwrap_or(view.worn_rows.len()),
            None => view.worn_rows.len(),
        }
    }

    /// Tab bar line: `[ACTIVE]  COMPLETED  FAILED`.
    // ---- Classic-menus slice 7: construction + zones --
    //
    // Keyboard is CDDA 0.I-1's contexts exactly
    // (keybindings.json CONSTRUCTION / ZONES_MANAGER +
    // construction.cpp construction_menu + game.cpp
    // zones_manager). Load-bearing subtleties:
    // - CONSTRUCTION registers navigate_ui_list (j/k),
    //   leftright (h/l) for category tabs, NEXT_TAB /
    //   PREV_TAB, FILTER, RESET_FILTER, CONFIRM, QUIT,
    //   HELP_KEYBINDINGS, plus TOGGLE_UNAVAILABLE_
    //   CONSTRUCTIONS (`;`) and SCROLL_STAGE_UP/DOWN
    //   (`<`/`>`, also shift-`,`/shift-`.` codes).
    //   `/` filters (FILTER wins over HELP_KEYBINDINGS'
    //   `/`); `?` is help.
    // - ZONES_MANAGER registers navigate_ui_list,
    //   CONFIRM (edit), QUIT, and the ADD/REMOVE/MOVE/
    //   SHOW/TOGGLE/ENABLE/DISABLE/SHOW_ALL actions.
    //   CHANGE_FACTION (`F`) is debug-only registration:
    //   in normal play `F` does nothing.
    // - Zone type picker / edit menu are CDDA uilists:
    //   navigate, hotkey chars, FILTER `/`, CONFIRM,
    //   QUIT Esc (UILIST.QUIT is Esc-only).

    /// Construction groups for the current tab/filter/
    /// hide-unavailable state (construction_menu's
    /// available list): FILTER tab matches group names by
    /// case-insensitive substring (lcmatch — exact
    /// substring, not the tokenized TextFilter match);
    /// other tabs match the group's category (ALL = all);
    /// hide-unavailable drops groups with no buildable
    /// stage.
    pub fn construction_display_rows(
        &self,
        view: &UiView,
    ) -> Vec<crate::construction::UiConstructionGroup> {
        let cats = &view.construction.categories;
        let tab_id = cats
            .get(self.con_tab.min(cats.len().saturating_sub(1)))
            .map(|(id, _)| id.as_str())
            .unwrap_or("ALL");
        let filter = self.con_filter.effective().to_lowercase();
        view.construction
            .groups
            .iter()
            .filter(|g| {
                if tab_id == "FILTER" {
                    filter.is_empty()
                        || g.name.to_lowercase().contains(&filter)
                } else if tab_id == "ALL" || tab_id == "DECONSTRUCT" {
                    // CDDA lists deconstruction groups under
                    // ALL as well; the DECONSTRUCT tab holds
                    // the deconstruct-category groups (none
                    // in the 0.I-1 corpus carry that
                    // category — the tab reads empty honestly
                    // unless the corpus gains some).
                    tab_id == "ALL" || g.category == "DECONSTRUCT"
                } else {
                    g.category == tab_id
                }
            })
            .filter(|g| !self.con_hide_unavailable || g.buildable)
            .cloned()
            .collect()
    }

    /// Restore the construction cursor to the last
    /// selected group (CDDA uistate last_construction),
    /// called by the opener once the view exists.
    pub fn restore_construction_cursor(&mut self, view: &UiView) {
        if let Some(last) = self.con_last_group.clone() {
            let rows = self.construction_display_rows(view);
            if let Some(i) = rows.iter().position(|g| g.group_id == last) {
                self.cursor = i;
            }
        }
    }

    pub fn set_construction_notice(&mut self, notice: String) {
        self.con_notice = notice;
    }

    /// Arm the "Construct where?" prompt (world confirm
    /// path; CDDA place_construction).
    pub fn arm_construction_target(&mut self, group_id: String) {
        self.con_mode = ConstructionMode::Target { group_id };
        self.con_notice.clear();
    }

    /// True while a slice-7 modal captures keys (`?`
    /// help must not open over it; filter/name entry
    /// types `?` instead).
    pub fn slice7_capturing(&self) -> bool {
        self.con_filter.editing()
            || self.con_mode != ConstructionMode::Normal
            || self.zone_mode != ZoneMode::Normal
    }

    /// Construction keys. Returns (changed, action).
    pub fn apply_construction_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<ConstructionAction>) {
        // Target prompt captures first: direction keys
        // name the adjacent tile (choose_adjacent);
        // QUIT cancels back to the list (bounded: CDDA
        // exits to gameplay on cancel of the whole flow;
        // the menu staying open is the declared
        // presentation deviation).
        if let ConstructionMode::Target { group_id } = self.con_mode.clone() {
            if key_code == KEY_ESCAPE {
                self.con_mode = ConstructionMode::Normal;
                return (true, None);
            }
            let dir = match key_code {
                k if k == KEY_LEFT => Some((-1, 0)),
                k if k == KEY_RIGHT => Some((1, 0)),
                k if k == KEY_UP => Some((0, -1)),
                k if k == KEY_DOWN => Some((0, 1)),
                k => keypad_dir(k),
            }
            .or_else(|| match char::from_u32(key_code as u32) {
                Some('h') => Some((-1, 0)),
                Some('j') => Some((0, 1)),
                Some('k') => Some((0, -1)),
                Some('l') => Some((1, 0)),
                Some('y') => Some((-1, -1)),
                Some('u') => Some((1, -1)),
                Some('b') => Some((-1, 1)),
                Some('n') => Some((1, 1)),
                _ => None,
            });
            return match dir {
                Some(dir) => {
                    self.con_mode = ConstructionMode::Normal;
                    (true, Some(ConstructionAction::Build { group_id, dir }))
                }
                None => (false, None),
            };
        }
        // Filter entry captures (string input popup):
        // Enter commits and switches to the FILTER tab
        // (construction_menu), Esc clears.
        if self.con_filter.editing() {
            let was_enter = key_code == KEY_ENTER;
            let changed = self.con_filter.apply_edit_key(key_code);
            if changed {
                self.cursor = 0;
                self.con_scroll = 0;
                if was_enter {
                    if let Some(i) = view
                        .construction
                        .categories
                        .iter()
                        .position(|(id, _)| id == "FILTER")
                    {
                        self.con_tab = i;
                    }
                }
            }
            return (changed, None);
        }
        let rows = self.construction_display_rows(view);
        let len = rows.len();
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            self.con_scroll = 0;
            if let Some(g) = rows.get(self.cursor) {
                self.con_last_group = Some(g.group_id.clone());
            }
            return (changed, None);
        }
        let cats_len = view.construction.categories.len().max(1);
        match key_code {
            k if k == KEY_ESCAPE => {
                self.state = UiState::Gameplay;
                return (true, None);
            }
            k if k == KEY_TAB => {
                self.con_tab = (self.con_tab + 1) % cats_len;
                self.cursor = 0;
                self.con_scroll = 0;
                return (true, None);
            }
            k if k == KEY_ENTER => {
                if let Some(g) = rows.get(self.cursor) {
                    self.con_last_group = Some(g.group_id.clone());
                    return (
                        true,
                        Some(ConstructionAction::Confirm {
                            group_id: g.group_id.clone(),
                        }),
                    );
                }
                return (false, None);
            }
            k if k == KEY_LEFT => {
                self.con_tab = (self.con_tab + cats_len - 1) % cats_len;
                self.cursor = 0;
                self.con_scroll = 0;
                return (true, None);
            }
            k if k == KEY_RIGHT => {
                self.con_tab = (self.con_tab + 1) % cats_len;
                self.cursor = 0;
                self.con_scroll = 0;
                return (true, None);
            }
            _ => {}
        }
        match char::from_u32(key_code as u32) {
            Some('q' | 'Q' | ' ') => {
                self.state = UiState::Gameplay;
                (true, None)
            }
            Some('h') => {
                self.con_tab = (self.con_tab + cats_len - 1) % cats_len;
                self.cursor = 0;
                self.con_scroll = 0;
                (true, None)
            }
            Some('l') => {
                self.con_tab = (self.con_tab + 1) % cats_len;
                self.cursor = 0;
                self.con_scroll = 0;
                (true, None)
            }
            // TOGGLE_UNAVAILABLE_CONSTRUCTIONS.
            Some(';') => {
                self.con_hide_unavailable = !self.con_hide_unavailable;
                self.cursor = 0;
                self.con_scroll = 0;
                (true, None)
            }
            // SCROLL_STAGE_UP / DOWN (detail scroll).
            Some('<') => {
                self.con_scroll = self.con_scroll.saturating_sub(1);
                (true, None)
            }
            Some('>') => {
                self.con_scroll += 1;
                (true, None)
            }
            // FILTER (`f`/`F`/`/`; keypad divide handled
            // by the caller shape — code check below).
            Some('f' | 'F' | '/') => {
                self.con_filter.open_edit();
                (true, None)
            }
            // RESET_FILTER: only on the FILTER tab with a
            // non-empty filter (construction_menu).
            Some('r' | 'R') => {
                let on_filter = view
                    .construction
                    .categories
                    .get(self.con_tab)
                    .is_some_and(|(id, _)| id == "FILTER");
                if on_filter && self.con_filter.reset() {
                    self.con_tab = 0;
                    self.cursor = 0;
                    self.con_scroll = 0;
                    (true, None)
                } else {
                    (false, None)
                }
            }
            _ => {
                if key_code == KEY_KEYPAD_DIVIDE {
                    self.con_filter.open_edit();
                    (true, None)
                } else {
                    (false, None)
                }
            }
        }
    }

    /// Zones shown in the manager (game.cpp get_zones):
    /// shown faction + hidden-type filter are world-side
    /// (rows carry every zone; hidden types never reach
    /// the view), distant filter is view-side so
    /// SHOW_ALL_ZONES toggles without a rebuild.
    pub fn zone_display_rows(&self, view: &UiView) -> Vec<UiZoneRow> {
        view.zones
            .iter()
            .filter(|z| {
                self.zone_show_all
                    || crate::zones::rl_dist(
                        view.player_pos.unwrap_or([0, 0, 0]),
                        z.center,
                    ) <= crate::zones::MAX_VIEW_DISTANCE
            })
            .cloned()
            .collect()
    }

    /// Zone-type picker rows for a flow (query_type:
    /// visible types name-sorted; personal picker only
    /// can_be_personal), filter applied.
    fn zone_type_rows(
        &self,
        view: &UiView,
        flow: &ZoneFlow,
        filter: &TextFilter,
    ) -> Vec<UiZoneTypeRow> {
        view.zone_types
            .iter()
            .filter(|t| !flow.personal || t.can_be_personal)
            .filter(|t| filter.matches(&t.name))
            .cloned()
            .collect()
    }

    pub fn set_zone_notice(&mut self, notice: String) {
        self.zone_notice = notice;
    }

    /// Open the overmap centered on a zone
    /// (SHOW_ZONE_ON_MAP / display_zones): Esc/q/m/Enter
    /// return to the manager with its state restored.
    pub fn open_overmap_from_zones(&mut self, center_omt: [i32; 3]) {
        self.overmap_zone_return =
            Some((self.cursor, self.zone_show_all, self.zone_changed));
        self.state = UiState::Overmap;
        self.overmap_cursor = center_omt;
        self.overmap_mode = OvermapMode::Map;
        self.overmap_notice.clear();
    }

    /// Close the overmap: back to Zones when it was
    /// opened from there, else Gameplay.
    fn close_overmap(&mut self) {
        if let Some((cursor, show_all, changed)) =
            self.overmap_zone_return.take()
        {
            self.state = UiState::Zones;
            self.cursor = cursor;
            self.zone_show_all = show_all;
            self.zone_changed = changed;
            self.zone_mode = ZoneMode::Normal;
        } else {
            self.state = UiState::Gameplay;
        }
    }

    /// Zones keys. Returns (changed, action).
    pub fn apply_zones_key(
        &mut self,
        key_code: i32,
        view: &UiView,
    ) -> (bool, Option<ZoneAction>) {
        let ch = char::from_u32(key_code as u32);
        // Modal sub-modes capture first.
        match self.zone_mode.clone() {
            ZoneMode::SaveConfirm => {
                // query_ynq YESNOQUIT: Y/y yes, N/n no,
                // Q/q/Esc quit (stay in the manager).
                return match ch {
                    Some('y' | 'Y') => {
                        self.zone_mode = ZoneMode::Normal;
                        self.zone_changed = false;
                        self.state = UiState::Gameplay;
                        (true, Some(ZoneAction::QuitSave))
                    }
                    Some('n' | 'N') => {
                        self.zone_mode = ZoneMode::Normal;
                        self.zone_changed = false;
                        self.state = UiState::Gameplay;
                        (true, Some(ZoneAction::QuitRevert))
                    }
                    Some('q' | 'Q') => {
                        self.zone_mode = ZoneMode::Normal;
                        (true, None)
                    }
                    _ if key_code == KEY_ESCAPE => {
                        self.zone_mode = ZoneMode::Normal;
                        (true, None)
                    }
                    _ => (false, None),
                };
            }
            ZoneMode::TypePick { flow, mut filter, mut cursor } => {
                if filter.editing() {
                    let changed = filter.apply_edit_key(key_code);
                    if changed {
                        cursor = 0;
                    }
                    self.zone_mode = ZoneMode::TypePick { flow, filter, cursor };
                    return (changed, None);
                }
                let rows = self.zone_type_rows(view, &flow, &filter);
                let len = rows.len();
                cursor = cursor.min(len.saturating_sub(1));
                let nav = match key_code {
                    k if k == KEY_UP => Some(-1),
                    k if k == KEY_DOWN => Some(1),
                    k if k == KEY_PAGE_UP => Some(-10),
                    k if k == KEY_PAGE_DOWN => Some(10),
                    k if k == KEY_HOME => Some(-(len as i32)),
                    k if k == KEY_END => Some(len as i32),
                    _ => match ch {
                        Some('k') => Some(-1),
                        Some('j') => Some(1),
                        _ => None,
                    },
                };
                if let Some(delta) = nav {
                    cursor = (cursor as i32 + delta)
                        .clamp(0, len.saturating_sub(1) as i32)
                        as usize;
                    self.zone_mode = ZoneMode::TypePick { flow, filter, cursor };
                    return (true, None);
                }
                match key_code {
                    k if k == KEY_ESCAPE => {
                        self.zone_mode = ZoneMode::Normal;
                        return (true, None);
                    }
                    k if k == KEY_ENTER => {
                        let Some(row) = rows.get(cursor).cloned() else {
                            return (false, None);
                        };
                        let mut flow = flow;
                        flow.type_id = row.id.clone();
                        flow.options = Default::default();
                        // Options query at creation
                        // (query_at_creation), then name
                        // (add) or straight to the edit
                        // action (edit type).
                        if crate::zones::ZoneOptions::has_options(&row.id) {
                            self.zone_mode = ZoneMode::OptionsEntry {
                                flow,
                                buf: String::new(),
                            };
                        } else if let Some(id) = flow.edit_id {
                            self.zone_mode = ZoneMode::Normal;
                            self.zone_changed = true;
                            return (
                                true,
                                Some(ZoneAction::EditType {
                                    id,
                                    type_id: row.id,
                                    options: flow.options,
                                }),
                            );
                        } else {
                            self.zone_mode = ZoneMode::NameEntry {
                                buf: row.name.clone(),
                                flow,
                            };
                        }
                        return (true, None);
                    }
                    _ => {}
                }
                return match ch {
                    Some('/') => {
                        filter.open_edit();
                        self.zone_mode =
                            ZoneMode::TypePick { flow, filter, cursor };
                        (true, None)
                    }
                    _ if key_code == KEY_KEYPAD_DIVIDE => {
                        filter.open_edit();
                        self.zone_mode =
                            ZoneMode::TypePick { flow, filter, cursor };
                        (true, None)
                    }
                    _ => (false, None),
                };
            }
            ZoneMode::OptionsEntry { flow, mut buf } => {
                let yes_no = crate::zones::ZoneOptions::prompt(&flow.type_id)
                    .is_some_and(|(_, yn)| yn);
                if yes_no {
                    return match ch {
                        Some('y' | 'Y' | 'n' | 'N') => {
                            let mut flow = flow;
                            flow.options.ignore_contents =
                                matches!(ch, Some('y' | 'Y'));
                            self.zone_after_options(view, flow)
                        }
                        _ if key_code == KEY_ESCAPE => {
                            self.zone_mode = ZoneMode::Normal;
                            (true, None)
                        }
                        _ => (false, None),
                    };
                }
                return match key_code {
                    k if k == KEY_ESCAPE => {
                        self.zone_mode = ZoneMode::Normal;
                        (true, None)
                    }
                    k if k == KEY_BACKSPACE => {
                        buf.pop();
                        self.zone_mode = ZoneMode::OptionsEntry { flow, buf };
                        (true, None)
                    }
                    k if k == KEY_ENTER => {
                        let mut flow = flow;
                        flow.options.mark = buf;
                        self.zone_after_options(view, flow)
                    }
                    k if (32..127).contains(&k) => {
                        if let Some(c) = ch {
                            buf.push(c);
                        }
                        self.zone_mode = ZoneMode::OptionsEntry { flow, buf };
                        (true, None)
                    }
                    _ => (false, None),
                };
            }
            ZoneMode::NameEntry { flow, mut buf } => {
                return match key_code {
                    k if k == KEY_ESCAPE => {
                        self.zone_mode = ZoneMode::Normal;
                        (true, None)
                    }
                    k if k == KEY_BACKSPACE => {
                        buf.pop();
                        self.zone_mode = ZoneMode::NameEntry { flow, buf };
                        (true, None)
                    }
                    k if k == KEY_ENTER => {
                        // query_name: empty becomes
                        // "<no name>" on edit; on add the
                        // default was prefilled.
                        let name = if buf.is_empty() {
                            "<no name>".to_string()
                        } else {
                            buf
                        };
                        if let Some(id) = flow.edit_id {
                            self.zone_mode = ZoneMode::Normal;
                            self.zone_changed = true;
                            (true, Some(ZoneAction::EditName { id, name }))
                        } else {
                            let mut flow = flow;
                            flow.name = name;
                            self.zone_mode = ZoneMode::Position {
                                flow,
                                first: None,
                                cursor_pos: view
                                    .player_pos
                                    .unwrap_or([0, 0, 0]),
                            };
                            (true, None)
                        }
                    }
                    k if (32..127).contains(&k) => {
                        if let Some(c) = ch {
                            buf.push(c);
                        }
                        self.zone_mode = ZoneMode::NameEntry { flow, buf };
                        (true, None)
                    }
                    _ => (false, None),
                };
            }
            ZoneMode::Position { flow, first, mut cursor_pos } => {
                if let Some(new_pos) = self.zone_cursor_move(key_code, view, cursor_pos) {
                    cursor_pos = new_pos;
                    self.zone_mode =
                        ZoneMode::Position { flow, first, cursor_pos };
                    return (true, None);
                }
                return match key_code {
                    k if k == KEY_ESCAPE => {
                        self.zone_mode = ZoneMode::Normal;
                        (true, None)
                    }
                    k if k == KEY_ENTER => match first {
                        None => {
                            self.zone_mode = ZoneMode::Position {
                                flow,
                                first: Some(cursor_pos),
                                cursor_pos,
                            };
                            (true, None)
                        }
                        Some(first_pos) => {
                            self.zone_mode = ZoneMode::Normal;
                            self.zone_changed = true;
                            let (start, end) =
                                Self::normalize_rect(first_pos, cursor_pos);
                            if let Some(id) = flow.edit_id {
                                (
                                    true,
                                    Some(ZoneAction::SetPosition {
                                        id,
                                        start: Self::rel_rect(
                                            start,
                                            flow.personal,
                                            view,
                                        ),
                                        end: Self::rel_rect(end, flow.personal, view),
                                    }),
                                )
                            } else {
                                (
                                    true,
                                    Some(ZoneAction::Add {
                                        name: flow.name,
                                        type_id: flow.type_id,
                                        personal: flow.personal,
                                        start: Self::rel_rect(
                                            start,
                                            flow.personal,
                                            view,
                                        ),
                                        end: Self::rel_rect(end, flow.personal, view),
                                        options: flow.options,
                                    }),
                                )
                            }
                        }
                    },
                    _ => match ch {
                        Some('q' | 'Q' | ' ') => {
                            self.zone_mode = ZoneMode::Normal;
                            (true, None)
                        }
                        _ => (false, None),
                    },
                };
            }
            ZoneMode::MovePosition { id, mut cursor_pos, size } => {
                if let Some(new_pos) = self.zone_cursor_move(key_code, view, cursor_pos) {
                    cursor_pos = new_pos;
                    self.zone_mode =
                        ZoneMode::MovePosition { id, cursor_pos, size };
                    return (true, None);
                }
                return match key_code {
                    k if k == KEY_ESCAPE => {
                        self.zone_mode = ZoneMode::Normal;
                        (true, None)
                    }
                    k if k == KEY_ENTER => {
                        self.zone_mode = ZoneMode::Normal;
                        let row = view.zones.iter().find(|z| z.id == id);
                        let personal =
                            row.is_some_and(|z| z.personal);
                        let start = cursor_pos;
                        let end = [
                            cursor_pos[0] + size[0],
                            cursor_pos[1] + size[1],
                            cursor_pos[2] + size[2],
                        ];
                        // CDDA: unchanged start = no change.
                        if row.is_some_and(|z| z.start == start) {
                            return (true, None);
                        }
                        self.zone_changed = true;
                        (
                            true,
                            Some(ZoneAction::SetPosition {
                                id,
                                start: Self::rel_rect(start, personal, view),
                                end: Self::rel_rect(end, personal, view),
                            }),
                        )
                    }
                    _ => match ch {
                        Some('q' | 'Q' | ' ') => {
                            self.zone_mode = ZoneMode::Normal;
                            (true, None)
                        }
                        _ => (false, None),
                    },
                };
            }
            ZoneMode::EditMenu { id, mut cursor } => {
                let row = view.zones.iter().find(|z| z.id == id).cloned();
                let Some(row) = row else {
                    self.zone_mode = ZoneMode::Normal;
                    return (true, None);
                };
                // uilist entries 1..5 with hotkeys;
                // disabled entries (no options / vehicle)
                // refuse selection.
                let enabled = [
                    true,
                    true,
                    row.has_options,
                    !row.is_vehicle,
                    !row.is_vehicle,
                ];
                let pick = match ch {
                    Some(c @ '1'..='5') => Some(c as usize - '1' as usize),
                    _ if key_code == KEY_ENTER => Some(cursor),
                    _ => None,
                };
                if let Some(idx) = pick {
                    if !enabled[idx] {
                        return (false, None);
                    }
                    return self.zone_edit_pick(view, &row, idx);
                }
                let nav = match key_code {
                    k if k == KEY_UP => Some(-1),
                    k if k == KEY_DOWN => Some(1),
                    _ => match ch {
                        Some('k') => Some(-1),
                        Some('j') => Some(1),
                        _ => None,
                    },
                };
                if let Some(delta) = nav {
                    cursor = (cursor as i32 + delta).clamp(0, 4) as usize;
                    self.zone_mode = ZoneMode::EditMenu { id, cursor };
                    return (true, None);
                }
                return match key_code {
                    k if k == KEY_ESCAPE => {
                        self.zone_mode = ZoneMode::Normal;
                        (true, None)
                    }
                    _ => (false, None),
                };
            }
            ZoneMode::Normal => {}
        }
        // Manager list keys (ZONES_MANAGER context).
        let rows = self.zone_display_rows(view);
        let len = rows.len();
        if self.cursor >= len {
            self.cursor = len.saturating_sub(1);
        }
        if let Some(changed) = self.classic_list_nav(key_code, len) {
            return (changed, None);
        }
        let cur = rows.get(self.cursor).cloned();
        match key_code {
            k if k == KEY_ESCAPE => {
                return (true, self.zone_quit());
            }
            k if k == KEY_ENTER => {
                if let Some(row) = cur {
                    self.zone_mode =
                        ZoneMode::EditMenu { id: row.id, cursor: 0 };
                    return (true, None);
                }
                return (false, None);
            }
            _ => {}
        }
        match ch {
            Some('q' | 'Q' | ' ') => (true, self.zone_quit()),
            // ADD_ZONE / ADD_PERSONAL_ZONE.
            Some('a' | 'A') => {
                self.zone_mode = ZoneMode::TypePick {
                    flow: ZoneFlow::default(),
                    filter: TextFilter::default(),
                    cursor: 0,
                };
                (true, None)
            }
            Some('p' | 'P') => {
                self.zone_mode = ZoneMode::TypePick {
                    flow: ZoneFlow {
                        personal: true,
                        ..Default::default()
                    },
                    filter: TextFilter::default(),
                    cursor: 0,
                };
                (true, None)
            }
            // SHOW_ALL_ZONES (active index resets, CDDA).
            Some('s' | 'S') => {
                self.zone_show_all = !self.zone_show_all;
                self.cursor = 0;
                (true, None)
            }
            // ENABLE/DISABLE_PERSONAL_ZONES over the
            // SHOWN list (CDDA iterates `zones`).
            Some('z' | 'Z') => {
                let ids: Vec<u32> = rows
                    .iter()
                    .filter(|z| z.personal && !z.enabled)
                    .map(|z| z.id)
                    .collect();
                if ids.is_empty() {
                    (false, None)
                } else {
                    self.zone_changed = true;
                    (
                        true,
                        Some(ZoneAction::SetPersonalEnabled {
                            ids,
                            enabled: true,
                        }),
                    )
                }
            }
            Some('x' | 'X') => {
                let ids: Vec<u32> = rows
                    .iter()
                    .filter(|z| z.personal && z.enabled)
                    .map(|z| z.id)
                    .collect();
                if ids.is_empty() {
                    (false, None)
                } else {
                    self.zone_changed = true;
                    (
                        true,
                        Some(ZoneAction::SetPersonalEnabled {
                            ids,
                            enabled: false,
                        }),
                    )
                }
            }
            _ => {
                let Some(row) = cur else {
                    return (false, None);
                };
                match ch {
                    // REMOVE_ZONE (no confirmation, CDDA;
                    // active index decrements).
                    Some('r' | 'R') => {
                        self.zone_changed = true;
                        self.cursor = self.cursor.saturating_sub(1);
                        (true, Some(ZoneAction::Remove { id: row.id }))
                    }
                    // MOVE_ZONE_UP (`=`/`+`) / DOWN (`-`):
                    // cursor follows the zone.
                    Some('=' | '+') => {
                        if self.cursor == 0 {
                            (false, None)
                        } else {
                            self.zone_changed = true;
                            self.cursor -= 1;
                            (
                                true,
                                Some(ZoneAction::Swap {
                                    id: row.id,
                                    dir: -1,
                                }),
                            )
                        }
                    }
                    Some('-') => {
                        if self.cursor + 1 >= len {
                            (false, None)
                        } else {
                            self.zone_changed = true;
                            self.cursor += 1;
                            (
                                true,
                                Some(ZoneAction::Swap {
                                    id: row.id,
                                    dir: 1,
                                }),
                            )
                        }
                    }
                    Some('m' | 'M') => {
                        (true, Some(ZoneAction::ShowOnMap { id: row.id }))
                    }
                    Some('t' | 'T') => {
                        self.zone_changed = true;
                        (
                            true,
                            Some(ZoneAction::ToggleDisplay { id: row.id }),
                        )
                    }
                    Some('e' | 'E') => {
                        self.zone_changed = true;
                        (
                            true,
                            Some(ZoneAction::SetEnabled {
                                id: row.id,
                                enabled: true,
                            }),
                        )
                    }
                    Some('d' | 'D') => {
                        self.zone_changed = true;
                        (
                            true,
                            Some(ZoneAction::SetEnabled {
                                id: row.id,
                                enabled: false,
                            }),
                        )
                    }
                    // CHANGE_FACTION is debug-only: `F`
                    // does nothing in normal play.
                    _ => (false, None),
                }
            }
        }
    }

    /// QUIT from the manager: save prompt when changed
    /// (query_ynq "Save changes?"), else close.
    fn zone_quit(&mut self) -> Option<ZoneAction> {
        if self.zone_changed {
            self.zone_mode = ZoneMode::SaveConfirm;
            None
        } else {
            self.state = UiState::Gameplay;
            None
        }
    }

    /// After the options query: name entry (add), edit
    /// action (edit type / edit options).
    fn zone_after_options(
        &mut self,
        view: &UiView,
        flow: ZoneFlow,
    ) -> (bool, Option<ZoneAction>) {
        if let Some(id) = flow.edit_id {
            self.zone_mode = ZoneMode::Normal;
            self.zone_changed = true;
            // Edit-type flow carries a new type_id that
            // differs from the zone's current one;
            // edit-options keeps it.
            let current = view
                .zones
                .iter()
                .find(|z| z.id == id)
                .map(|z| z.type_id.clone());
            if current.as_deref() != Some(flow.type_id.as_str()) {
                (
                    true,
                    Some(ZoneAction::EditType {
                        id,
                        type_id: flow.type_id,
                        options: flow.options,
                    }),
                )
            } else {
                (
                    true,
                    Some(ZoneAction::EditOptions {
                        id,
                        options: flow.options,
                    }),
                )
            }
        } else {
            let suggestion = if flow.options.mark.is_empty() {
                view.zone_types
                    .iter()
                    .find(|t| t.id == flow.type_id)
                    .map(|t| t.name.clone())
                    .unwrap_or_default()
            } else {
                flow.options.mark.clone()
            };
            self.zone_mode = ZoneMode::NameEntry { flow, buf: suggestion };
            (true, None)
        }
    }

    /// Edit-menu selection (game.cpp CONFIRM uilist).
    fn zone_edit_pick(
        &mut self,
        view: &UiView,
        row: &UiZoneRow,
        idx: usize,
    ) -> (bool, Option<ZoneAction>) {
        let flow = ZoneFlow {
            personal: row.personal,
            edit_id: Some(row.id),
            type_id: row.type_id.clone(),
            options: Default::default(),
            name: row.name.clone(),
        };
        match idx {
            0 => {
                self.zone_mode = ZoneMode::NameEntry {
                    buf: row.name.clone(),
                    flow,
                };
            }
            1 => {
                self.zone_mode = ZoneMode::TypePick {
                    flow,
                    filter: TextFilter::default(),
                    cursor: 0,
                };
            }
            2 => {
                self.zone_mode = ZoneMode::OptionsEntry {
                    flow,
                    buf: String::new(),
                };
            }
            3 => {
                self.zone_mode = ZoneMode::Position {
                    flow,
                    first: None,
                    cursor_pos: view.player_pos.unwrap_or([0, 0, 0]),
                };
            }
            _ => {
                self.zone_mode = ZoneMode::MovePosition {
                    id: row.id,
                    cursor_pos: row.start,
                    size: [
                        row.end[0] - row.start[0],
                        row.end[1] - row.start[1],
                        row.end[2] - row.start[2],
                    ],
                };
            }
        }
        (true, None)
    }

    /// Position-selection cursor movement (LOOK context
    /// directions + LEVEL_UP/DOWN + CENTER), shared by
    /// first/second point and move-position.
    fn zone_cursor_move(
        &self,
        key_code: i32,
        view: &UiView,
        cursor_pos: [i32; 3],
    ) -> Option<[i32; 3]> {
        let dir = match key_code {
            k if k == KEY_LEFT => Some((-1, 0)),
            k if k == KEY_RIGHT => Some((1, 0)),
            k if k == KEY_UP => Some((0, -1)),
            k if k == KEY_DOWN => Some((0, 1)),
            k => keypad_dir(k),
        }
        .or_else(|| match char::from_u32(key_code as u32) {
            Some('h') => Some((-1, 0)),
            Some('j') => Some((0, 1)),
            Some('k') => Some((0, -1)),
            Some('l') => Some((1, 0)),
            Some('y') => Some((-1, -1)),
            Some('u') => Some((1, -1)),
            Some('b') => Some((-1, 1)),
            Some('n') => Some((1, 1)),
            _ => None,
        });
        if let Some((dx, dy)) = dir {
            return Some([
                cursor_pos[0] + dx,
                cursor_pos[1] + dy,
                cursor_pos[2],
            ]);
        }
        // CENTER (`0` / KEYPAD_0): cursor back to the
        // player tile (look_around CENTER).
        if key_code == KEY_KEYPAD_0
            || char::from_u32(key_code as u32) == Some('0')
        {
            return view.player_pos;
        }
        let dz = match key_code {
            k if k == KEY_PAGE_UP => Some(1),
            k if k == KEY_PAGE_DOWN => Some(-1),
            _ => match char::from_u32(key_code as u32) {
                // LEVEL_UP (`<`, shift-`,` code) /
                // LEVEL_DOWN (`>`, shift-`.` code).
                Some('<' | ',') => Some(1),
                Some('>' | '.') => Some(-1),
                _ => None,
            },
        }?;
        Some([cursor_pos[0], cursor_pos[1], cursor_pos[2] + dz])
    }


    /// Rect min/max normalization per axis
    /// (query_position).
    fn normalize_rect(
        a: [i32; 3],
        b: [i32; 3],
    ) -> ([i32; 3], [i32; 3]) {
        (
            [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
            [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
        )
    }

    /// Personal zones store rect corners relative to
    /// the player (query_personal_position).
    fn rel_rect(pos: [i32; 3], personal: bool, view: &UiView) -> [i32; 3] {
        if personal {
            let p = view.player_pos.unwrap_or([0, 0, 0]);
            [pos[0] - p[0], pos[1] - p[1], pos[2] - p[2]]
        } else {
            pos
        }
    }

    fn tab_bar(tabs: &[&str], active: usize) -> String {
        tabs.iter()
            .enumerate()
            .map(|(i, t)| {
                if i == active {
                    format!("[{t}]")
                } else {
                    format!(" {t} ")
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Word-wrap plain text to `width` (detail panes).
    fn wrap_plain(text: &str, width: usize) -> Vec<String> {
        let cells: Vec<(char, [u8; 4])> = text.chars().map(|c| (c, COL_FG)).collect();
        fold_cells(&cells, width.max(1))
            .into_iter()
            .map(|line| line.into_iter().map(|(c, _)| c).collect())
            .collect()
    }

    /// CDDA energy display (units::display_energy):
    /// kJ with one decimal trimmed, else J.
    fn energy_label(joules: i64) -> String {
        if joules.abs() >= 1000 && joules % 100 == 0 {
            let kj = joules as f64 / 1000.0;
            if kj.fract() == 0.0 {
                format!("{}kJ", kj as i64)
            } else {
                format!("{kj:.1}kJ")
            }
        } else {
            format!("{joules}J")
        }
    }

    /// Bionic row power string (bionics_ui.cpp
    /// bionic_power_string, bounded to imported fields).
    fn bionic_power_string(r: &UiBionicRow) -> String {
        let mut parts: Vec<String> = Vec::new();
        if r.act_j > 0 {
            parts.push(format!("{} act", Self::energy_label(r.act_j)));
        }
        if r.deact_j > 0 {
            parts.push(format!("{} deact", Self::energy_label(r.deact_j)));
        }
        if r.trigger_j > 0 {
            parts.push(format!("{} trigger", Self::energy_label(r.trigger_j)));
        }
        if r.react_j != 0 {
            if r.charge_time_s > 1 {
                parts.push(format!(
                    "{}/{} turns",
                    Self::energy_label(r.react_j),
                    r.charge_time_s
                ));
            } else {
                parts.push(format!("{}/turn", Self::energy_label(r.react_j)));
            }
        }
        if r.capacity_j != 0 {
            parts.push(format!("capacity {}", Self::energy_label(r.capacity_j)));
        }
        if r.toggled {
            parts.push(if r.powered { "ON" } else { "OFF" }.to_string());
        } else if r.powered {
            parts.push("ON".to_string());
        }
        if !r.show_sprite {
            parts.push("(hidden)".to_string());
        }
        if r.safe_fuel {
            parts.push("(fuel saving ON)".to_string());
        }
        if r.auto_start {
            parts.push("(auto-start)".to_string());
        }
        parts.join(", ")
    }

    fn render_bionics(&mut self, view: &UiView, layout: &Layout) {
        let rows = self.bionic_display_rows(view);
        let cursor = self.cursor.min(rows.len().saturating_sub(1));
        let active_n = view.bionics.iter().filter(|r| r.activatable).count();
        let passive_n = view.bionics.len() - active_n;
        let (power, max_power) = view.character.power;
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Bionics", COL_ACCENT, COL_BG);
        g.text(
            2,
            2,
            &format!(
                "Bionic Power: {}/{}",
                Self::energy_label(power),
                Self::energy_label(max_power)
            ),
            COL_FG,
            COL_BG,
        );
        let mode = match self.bionic_mode {
            BionicMode::ReassignPick | BionicMode::ReassignLetter { .. } => "Reassigning",
            _ if self.bionic_examine => "Examining",
            _ => "Activating",
        };
        g.text(
            2,
            3,
            &format!(
                "{}  [Tab] Switch tabs  [=] Reassign  [S] Toggle fuel saving mode  [H] Toggle sprite visibility  [s] Sort: {}",
                mode,
                self.bionic_sort.label()
            ),
            COL_DIM,
            COL_BG,
        );
        g.text(
            2,
            4,
            &Self::tab_bar(
                &[
                    &format!("ACTIVE ({active_n})"),
                    &format!("PASSIVE ({passive_n})"),
                ],
                self.bionic_tab,
            ),
            COL_FG,
            COL_BG,
        );
        if !view.bionic_fuel.is_empty() {
            let fuel: Vec<String> = view
                .bionic_fuel
                .iter()
                .map(|(name, mat, n)| format!("{name} ({mat}) x{n}"))
                .collect();
            g.text(
                2,
                layout.rows.saturating_sub(3),
                &format!("Available Fuel: {}", fuel.join(", ")),
                COL_DIM,
                COL_BG,
            );
        }
        let list_w = (layout.cols / 2).max(30);
        let detail_x = list_w + 4;
        let page = layout.rows.saturating_sub(9).max(1);
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        if rows.is_empty() {
            let empty = if self.bionic_tab == 0 {
                "No activatable bionics installed."
            } else {
                "No passive bionics installed."
            };
            g.text(2, 6, empty, COL_DIM, COL_BG);
        }
        for (i, r) in rows.iter().enumerate().skip(top).take(page) {
            let y = 6 + (i - top);
            if y >= layout.rows.saturating_sub(2) {
                break;
            }
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
            }
            let invlet = if r.invlet == '\0' { ' ' } else { r.invlet };
            let power_str = Self::bionic_power_string(r);
            let label = if power_str.is_empty() {
                format!("{} {}", invlet, r.name)
            } else {
                format!("{} {}, {}", invlet, r.name, power_str)
            };
            let label: String = label.chars().take(list_w).collect();
            g.text(2, y, &label, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        // Detail pane: examine description (always shown
        // for the cursor row; CDDA shows it in examine
        // mode — bounded: shown in both, mode line says
        // which mode Enter acts in).
        if let Some(r) = rows.get(cursor) {
            let width = layout.cols.saturating_sub(detail_x + 2).max(10);
            let mut lines: Vec<String> = vec![r.name.clone()];
            let power_str = Self::bionic_power_string(r);
            if !power_str.is_empty() {
                lines.push(format!("Power usage: {power_str}"));
            }
            if r.fueled {
                lines.push(format!(
                    "Fuel: {} (efficiency {})",
                    r.fuel_options.join(", "),
                    r.fuel_efficiency
                ));
            }
            lines.push(String::new());
            if r.def_missing {
                lines.push("(no bionic def in defs)".to_string());
            } else if r.description.is_empty() {
                lines.push("(no description in defs)".to_string());
            } else {
                lines.extend(Self::wrap_plain(&r.description, width));
            }
            let scroll = self.bionic_scroll.min(lines.len().saturating_sub(1));
            for (i, line) in lines.iter().skip(scroll).enumerate() {
                let y = 6 + i;
                if y >= layout.rows.saturating_sub(2) {
                    break;
                }
                g.text(detail_x, y, line, COL_FG, COL_BG);
            }
        }
        if self.bionic_mode == BionicMode::SortPick {
            let y = layout.rows.saturating_sub(4);
            g.text(
                2,
                y,
                "Sort bionics by: [p] Power usage  [n] Name  [i] Manual (shortcut)  [o] None",
                COL_YELLOW,
                COL_BG,
            );
        }
        if matches!(self.bionic_mode, BionicMode::ReassignLetter { .. }) {
            g.text(
                2,
                layout.rows.saturating_sub(4),
                "Enter new letter. Space to clear. Esc to cancel.",
                COL_YELLOW,
                COL_BG,
            );
        }
        if !self.slice6_notice.is_empty() {
            g.text(
                2,
                layout.rows.saturating_sub(2),
                &self.slice6_notice.clone(),
                COL_YELLOW,
                COL_BG,
            );
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "8/2 move   Enter activate   ! examine   R refuel   A auto-start   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    fn render_mutations(&mut self, view: &UiView, layout: &Layout) {
        let rows = self.mutation_display_rows(view);
        let cursor = self.cursor.min(rows.len().saturating_sub(1));
        let active_n = view.mutations.iter().filter(|r| r.active).count();
        let passive_n = view.mutations.len() - active_n;
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Mutations", COL_ACCENT, COL_BG);
        let mode = match self.mutation_mode {
            MutationMode::Hiding => "Hiding",
            MutationMode::ReassignPick | MutationMode::ReassignLetter { .. } => {
                "Reassigning"
            }
            _ if self.mutation_examine => "Examining",
            _ => "Activating",
        };
        g.text(
            2,
            2,
            &format!(
                "{mode}  [Tab] Switch tabs  [=] Reassign  [,] Toggle sprite visibility"
            ),
            COL_DIM,
            COL_BG,
        );
        g.text(
            2,
            3,
            &Self::tab_bar(
                &[
                    &format!("ACTIVE ({active_n})"),
                    &format!("PASSIVE ({passive_n})"),
                ],
                self.mutation_tab,
            ),
            COL_FG,
            COL_BG,
        );
        let list_w = (layout.cols / 2).max(30);
        let detail_x = list_w + 4;
        let page = layout.rows.saturating_sub(8).max(1);
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        if rows.is_empty() {
            g.text(2, 5, "None", COL_DIM, COL_BG);
        }
        for (i, r) in rows.iter().enumerate().skip(top).take(page) {
            let y = 5 + (i - top);
            if y >= layout.rows.saturating_sub(2) {
                break;
            }
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
            }
            let invlet = if r.invlet == '\0' { ' ' } else { r.invlet };
            let mut label = format!("{} {}", invlet, r.name);
            if r.cost != 0 {
                let mut units: Vec<&str> = Vec::new();
                if r.kcal {
                    units.push("kcal");
                }
                if r.thirst {
                    units.push("thirst");
                }
                if r.sleepiness {
                    units.push("sleepiness");
                }
                if r.mana {
                    units.push("mana");
                }
                label.push_str(&format!(" - {} {}", r.cost, units.join("/")));
                if r.cooldown_s > 0 {
                    label.push_str(&format!("/ {}s", r.cooldown_s));
                }
            }
            if r.powered {
                label.push_str(" - Active");
            }
            if !r.show_sprite {
                label.push_str(" (hidden)");
            }
            let label: String = label.chars().take(list_w).collect();
            g.text(2, y, &label, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        if let Some(r) = rows.get(cursor) {
            let width = layout.cols.saturating_sub(detail_x + 2).max(10);
            let mut lines: Vec<String> = vec![r.name.clone()];
            if let Some(points) = r.points {
                lines.push(format!("Points: {points}"));
            }
            if r.starting_trait {
                lines.push("Starting trait".to_string());
            }
            lines.push(String::new());
            if r.def_missing {
                lines.push("(no mutation def in defs)".to_string());
            } else if r.description.is_empty() {
                lines.push("(no description in defs)".to_string());
            } else {
                lines.extend(Self::wrap_plain(&r.description, width));
            }
            if !r.purifiable {
                lines.push(String::new());
                lines.push(
                    "This mutation cannot be removed with purifier.".to_string(),
                );
            }
            let scroll = self.mutation_scroll.min(lines.len().saturating_sub(1));
            for (i, line) in lines.iter().skip(scroll).enumerate() {
                let y = 5 + i;
                if y >= layout.rows.saturating_sub(2) {
                    break;
                }
                g.text(detail_x, y, line, COL_FG, COL_BG);
            }
        }
        if matches!(self.mutation_mode, MutationMode::ReassignLetter { .. }) {
            g.text(
                2,
                layout.rows.saturating_sub(3),
                "Enter new letter. Space to clear. Esc to cancel.",
                COL_YELLOW,
                COL_BG,
            );
        }
        if !self.slice6_notice.is_empty() {
            g.text(
                2,
                layout.rows.saturating_sub(2),
                &self.slice6_notice.clone(),
                COL_YELLOW,
                COL_BG,
            );
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "8/2 move   Enter activate   ! examine   </> scroll info   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    fn hp_bar(hp: i32) -> String {
        let filled = ((hp.clamp(0, 100) as usize) * 10) / 100;
        format!("[{}{}]", "#".repeat(filled), "-".repeat(10 - filled))
    }

    fn render_medical(&mut self, view: &UiView, layout: &Layout) {
        let v = view.character.vitals;
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Medical", COL_ACCENT, COL_BG);
        g.text(
            2,
            2,
            &format!(
                "Pain: {}   Hunger: {}   Thirst: {}   Weariness: {}",
                v.pain, v.hunger, v.thirst, v.weariness
            ),
            COL_FG,
            COL_BG,
        );
        g.text(
            2,
            3,
            "[</>] Scroll info  [A] Use item  [?] Keybindings",
            COL_DIM,
            COL_BG,
        );
        let col_w = (layout.cols / 3).max(24);
        let headers = ["HEALTH", "EFFECTS", "STATS"];
        for (col, header) in headers.iter().enumerate() {
            let x = 2 + col * col_w;
            let marker = if col == self.medical_col { ">" } else { " " };
            g.text_bold(x, 5, &format!("{marker} {header}"), COL_ACCENT, COL_BG);
        }
        // HEALTH column: part HP bars + effect tags.
        let effect_ids: Vec<&str> = view
            .character
            .effects
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        for (i, part) in view.part_rows.iter().enumerate() {
            let y = 6 + i;
            if y >= layout.rows.saturating_sub(8) {
                break;
            }
            let selected = self.medical_col == 0 && self.medical_cursors[0] == i;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, col_w, 1, COL_HILITE_BG);
            }
            let mut tags = String::new();
            if effect_ids.contains(&"bleed") {
                tags.push_str(" [BLEEDING]");
            }
            if effect_ids.contains(&"bite") {
                tags.push_str(" [BITTEN]");
            }
            if effect_ids.contains(&"infected") {
                tags.push_str(" [SEPTIC]");
            }
            let label = format!(
                "{} {} {}/100{}",
                part.name,
                Self::hp_bar(part.hp),
                part.hp,
                tags
            );
            let label: String = label.chars().take(col_w).collect();
            g.text(2, y, &label, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        // EFFECTS column.
        let ex = 2 + col_w;
        if view.character.effects.is_empty() {
            g.text(ex, 6, "None", COL_DIM, COL_BG);
        }
        for (i, e) in view.character.effects.iter().enumerate() {
            let y = 6 + i;
            if y >= layout.rows.saturating_sub(8) {
                break;
            }
            let selected = self.medical_col == 1 && self.medical_cursors[1] == i;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(ex - 1, y, col_w, 1, COL_HILITE_BG);
            }
            let dur = e
                .duration_seconds
                .map(|d| format!(", {d}s"))
                .unwrap_or_default();
            let label = format!("{} (intensity {}{})", e.name, e.intensity, dur);
            let label: String = label.chars().take(col_w).collect();
            g.text(ex, y, &label, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        // STATS column.
        let sx = 2 + 2 * col_w;
        for (i, (label, value)) in Self::medical_stat_lines(view).iter().enumerate() {
            let y = 6 + i;
            if y >= layout.rows.saturating_sub(8) {
                break;
            }
            let selected = self.medical_col == 2 && self.medical_cursors[2] == i;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(sx - 1, y, col_w, 1, COL_HILITE_BG);
            }
            let text = format!("{label}: {value}");
            let text: String = text.chars().take(col_w).collect();
            g.text(sx, y, &text, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        // Detail pane for the selected row.
        let detail_y = layout.rows.saturating_sub(7);
        let mut lines: Vec<String> = Vec::new();
        match self.medical_col {
            0 => {
                if let Some(part) = view.part_rows.get(self.medical_cursors[0]) {
                    lines.push(format!("{} STATS", part.name.to_uppercase()));
                    lines.push(format!(
                        "Health: {}/100 {}",
                        part.hp,
                        Self::hp_bar(part.hp)
                    ));
                    lines.push(format!(
                        "Encumbrance: {}-{}",
                        part.encumbrance.0, part.encumbrance.1
                    ));
                    if let Some(cov) = part.coverage_avg {
                        lines.push(format!("Coverage (avg): {cov}%"));
                    }
                    if let (Some(b), Some(c)) =
                        (part.protection_bash, part.protection_cut)
                    {
                        lines.push(format!("Protection (avg): bash {b:.1}, cut {c:.1}"));
                    }
                    if part.worn.is_empty() {
                        lines.push("Worn: nothing".to_string());
                    } else {
                        lines.push(format!("Worn: {}", part.worn.join(", ")));
                    }
                }
            }
            1 => {
                if let Some(e) = view.character.effects.get(self.medical_cursors[1]) {
                    lines.push(format!("Effect: {}", e.name));
                    lines.push(format!("Intensity: {}", e.intensity));
                    if let Some(d) = e.duration_seconds {
                        lines.push(format!("Duration: {d}s remaining"));
                    }
                } else {
                    lines.push("No active effects.".to_string());
                }
            }
            _ => {
                if let Some((label, value)) =
                    Self::medical_stat_lines(view).get(self.medical_cursors[2])
                {
                    lines.push(format!("{label}: {value}"));
                }
            }
        }
        let scroll = self.medical_scroll.min(lines.len().saturating_sub(1));
        for (i, line) in lines.iter().skip(scroll).enumerate() {
            let y = detail_y + i;
            if y >= layout.rows.saturating_sub(1) {
                break;
            }
            g.text(2, y, line, COL_FG, COL_BG);
        }
        if !self.slice6_notice.is_empty() {
            g.text(
                2,
                layout.rows.saturating_sub(2),
                &self.slice6_notice.clone(),
                COL_YELLOW,
                COL_BG,
            );
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "h/l columns   j/k move   A use item   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    fn render_body_status(&mut self, view: &UiView, layout: &Layout) {
        let cursor = self.cursor.min(view.part_rows.len().saturating_sub(1));
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "< Body status >", COL_ACCENT, COL_BG);
        let list_w = (layout.cols / 3).max(24);
        let detail_x = list_w + 4;
        for (i, part) in view.part_rows.iter().enumerate() {
            let y = 3 + i;
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
            }
            let marker = if selected { ">" } else { " " };
            let label = format!(
                "{marker} {} {} {}/100",
                part.name,
                Self::hp_bar(part.hp),
                part.hp
            );
            let label: String = label.chars().take(list_w).collect();
            g.text(2, y, &label, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        if let Some(part) = view.part_rows.get(cursor) {
            let mut lines: Vec<String> = vec![
                part.name.clone(),
                format!("Health: {}/100 {}", part.hp, Self::hp_bar(part.hp)),
            ];
            if view.character.effects.is_empty() {
                lines.push("Effects: none".to_string());
            } else {
                let names: Vec<String> = view
                    .character
                    .effects
                    .iter()
                    .map(|e| format!("{} ({})", e.name, e.intensity))
                    .collect();
                lines.push(format!("Effects: {}", names.join(", ")));
            }
            if part.worn.is_empty() {
                lines.push("Worn: nothing".to_string());
            } else {
                lines.push("Worn:".to_string());
                for name in &part.worn {
                    lines.push(format!("  {name}"));
                }
            }
            match part.coverage_avg {
                Some(cov) => lines.push(format!("Coverage (Avg.): {cov}%")),
                None => lines.push("Coverage (Avg.): -".to_string()),
            }
            lines.push(format!(
                "Encumbrance: {}-{}",
                part.encumbrance.0, part.encumbrance.1
            ));
            match (part.protection_bash, part.protection_cut) {
                (Some(b), Some(c)) => {
                    lines.push(format!("Protection (Avg.): bash {b:.1}, cut {c:.1}"))
                }
                _ => lines.push("Protection (Avg.): -".to_string()),
            }
            let scroll = self.body_scroll.min(lines.len().saturating_sub(1));
            for (i, line) in lines.iter().skip(scroll).enumerate() {
                let y = 3 + i;
                if y >= layout.rows.saturating_sub(1) {
                    break;
                }
                g.text(detail_x, y, line, COL_FG, COL_BG);
            }
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "j/k move   </> scroll info   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    /// Encumbrance penalty marker for a part (CDDA
    /// get_item_penalties shape): out-of-order layers or
    /// same-layer stacking on the part.
    fn sort_part_penalty(view: &UiView, cover: &str) -> bool {
        let covering: Vec<&UiWornRow> = view
            .worn_rows
            .iter()
            .filter(|r| r.covers.iter().any(|c| c == cover))
            .collect();
        for i in 0..covering.len() {
            for j in (i + 1)..covering.len() {
                if covering[i].layer_rank >= covering[j].layer_rank {
                    return true;
                }
            }
        }
        false
    }

    fn render_sort_armor(&mut self, view: &UiView, layout: &Layout) {
        let rows = self.sort_display_rows(view);
        let cursor = self.cursor.min(rows.len().saturating_sub(1));
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Sort Armor", COL_ACCENT, COL_BG);
        g.text(
            2,
            2,
            &format!("<< {} >>", Self::SORT_TABS[self.sort_tab]),
            COL_FG,
            COL_BG,
        );
        g.text(
            2,
            3,
            "[H] Hide sprite. [c] Change side. Press [F1] for help. Press [?] to change keybindings.",
            COL_DIM,
            COL_BG,
        );
        let list_w = (layout.cols / 3).max(28);
        let detail_x = list_w + 4;
        let right_x = (layout.cols * 2 / 3).max(detail_x + 24);
        let page = layout.rows.saturating_sub(9).max(1);
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        g.text(2, 5, "(Innermost)", COL_DIM, COL_BG);
        if rows.is_empty() {
            g.text(2, 6, "<empty>", COL_DIM, COL_BG);
        }
        for (i, r) in rows.iter().enumerate().skip(top).take(page) {
            let y = 6 + (i - top);
            if y >= layout.rows.saturating_sub(3) {
                break;
            }
            let selected = i == cursor;
            let moving = self.sort_selected == Some(r.id);
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
            }
            let marker = if moving {
                "*"
            } else if selected {
                ">"
            } else {
                " "
            };
            let layer = r
                .layers
                .first()
                .map(|l| crate::defs::layer_display_name(l).to_string())
                .unwrap_or_else(|| "Normal".to_string());
            let mut label = format!("{marker} {} [{layer}]", r.name);
            if r.hidden {
                label.push_str(" H (hidden)");
            }
            if let Some(invlet) = r.invlet {
                label.push_str(&format!(" (invlet {invlet})"));
            }
            if r.side_flipped {
                label.push_str(" (other side)");
            }
            let label: String = label.chars().take(list_w).collect();
            g.text(
                2,
                y,
                &label,
                if moving {
                    COL_YELLOW
                } else if selected {
                    COL_ACCENT
                } else {
                    COL_FG
                },
                bg,
            );
        }
        g.text(
            2,
            layout.rows.saturating_sub(3),
            "(Outermost)",
            COL_DIM,
            COL_BG,
        );
        // Middle: item info pane.
        if let Some(r) = rows.get(cursor) {
            let mut lines: Vec<String> = vec![r.name.clone()];
            lines.extend(r.props.iter().cloned());
            let scroll = self.sort_scroll.min(lines.len().saturating_sub(1));
            for (i, line) in lines.iter().skip(scroll).enumerate() {
                let y = 5 + i;
                if y >= layout.rows.saturating_sub(2) {
                    break;
                }
                let width = right_x.saturating_sub(detail_x + 1).max(10);
                let line: String = line.chars().take(width).collect();
                g.text(detail_x, y, &line, COL_FG, COL_BG);
            }
        }
        // Right: per-part encumbrance summary.
        g.text_bold(right_x, 5, "Encumbrance", COL_ACCENT, COL_BG);
        let covers = ["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"];
        for (i, part) in view.part_rows.iter().enumerate() {
            let y = 6 + i;
            if y >= layout.rows.saturating_sub(2) {
                break;
            }
            let penalty = if Self::sort_part_penalty(view, covers[i]) {
                " +"
            } else {
                ""
            };
            g.text(
                right_x,
                y,
                &format!(
                    "{}: {}-{}{}",
                    part.name, part.encumbrance.0, part.encumbrance.1, penalty
                ),
                COL_FG,
                COL_BG,
            );
        }
        let warmth: i32 = view.worn_rows.iter().filter_map(|r| r.warmth).sum();
        g.text(
            right_x,
            13,
            &format!("Warmth: {warmth}"),
            COL_FG,
            COL_BG,
        );
        // Modal overlays.
        match self.sort_mode {
            SortMode::ConfirmRemove { .. } => {
                g.text(
                    2,
                    layout.rows.saturating_sub(2),
                    "Remove selected armor? (y/n)",
                    COL_YELLOW,
                    COL_BG,
                );
            }
            SortMode::ConfirmSide { id } => {
                let name = view
                    .worn_rows
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
                g.text(
                    2,
                    layout.rows.saturating_sub(2),
                    &format!("Swap side for {name}? (y/n)"),
                    COL_YELLOW,
                    COL_BG,
                );
            }
            SortMode::ConfirmAssign => {
                g.text(
                    2,
                    layout.rows.saturating_sub(2),
                    "Reassign inventory letters for armor? (y/n)",
                    COL_YELLOW,
                    COL_BG,
                );
            }
            SortMode::UsageHelp => {
                let lines = [
                    "Sort armor help",
                    "",
                    "Use the movement keys to scroll the panes.",
                    "Select a piece of armor for reordering with [s] or Enter,",
                    "then move it up/down in the layer stack.",
                    "Press [r] to assign inventory letters to armor.",
                    "Press [c] to change the side a sided piece is worn on.",
                    "Press [H] to toggle sprite visibility.",
                    "Press [S] to sort armor into its natural layer order.",
                    "Press [e] to equip armor, [E] to equip it here in the stack.",
                    "Press [u] to remove the selected armor.",
                    "Encumbrance rises when layers stack or are worn out of order;",
                    "a + marks a part carrying such a penalty.",
                    "",
                    "Esc/q closes this help.",
                ];
                for (i, line) in lines.iter().enumerate() {
                    let y = 5 + i;
                    if y >= layout.rows.saturating_sub(1) {
                        break;
                    }
                    g.fill_bg(1, y, layout.cols.saturating_sub(2), 1, COL_BG);
                    g.text(2, y, line, COL_FG, COL_BG);
                }
            }
            SortMode::Normal => {}
        }
        if !self.slice6_notice.is_empty() && self.sort_mode == SortMode::Normal {
            g.text(
                2,
                layout.rows.saturating_sub(2),
                &self.slice6_notice.clone(),
                COL_YELLOW,
                COL_BG,
            );
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "j/k move   s select   S sort   e equip   E equip here   u remove   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    /// Construction screen (slice 7): category tabs,
    /// group list, stage detail pane (construction_menu
    /// shape, bounded to the Classic grid).
    fn render_construction(&mut self, view: &UiView, layout: &Layout) {
        let rows = self.construction_display_rows(view);
        let cursor = self.cursor.min(rows.len().saturating_sub(1));
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Construction", COL_ACCENT, COL_BG);
        // Category tabs in file order (ALL first, FILTER
        // last), two rows so every tab name is visible.
        let cats = &view.construction.categories;
        let names: Vec<&str> = cats.iter().map(|(_, n)| n.as_str()).collect();
        let split = names.len().div_ceil(2);
        if !names.is_empty() {
            g.text(2, 2, &Self::tab_bar(&names[..split], self.con_tab.min(split - 1)), COL_FG, COL_BG);
            if names.len() > split {
                let active2 = if self.con_tab >= split {
                    self.con_tab - split
                } else {
                    usize::MAX
                };
                g.text(2, 3, &Self::tab_bar(&names[split..], active2), COL_FG, COL_BG);
            }
        }
        // Filter / mode banner row.
        match &self.con_mode {
            ConstructionMode::Target { group_id } => {
                let name = view
                    .construction
                    .groups
                    .iter()
                    .find(|gr| &gr.group_id == group_id)
                    .map(|gr| gr.name.clone())
                    .unwrap_or_else(|| group_id.clone());
                g.text(
                    2,
                    4,
                    &format!(
                        "Construct where? {name} (direction key; Esc cancels)"
                    ),
                    COL_YELLOW,
                    COL_BG,
                );
            }
            ConstructionMode::Normal => {
                if self.con_filter.editing()
                    || !self.con_filter.effective().is_empty()
                {
                    g.text(
                        2,
                        4,
                        &format!(
                            "Search: {}{}",
                            self.con_filter.effective(),
                            if self.con_filter.editing() { "_" } else { "" }
                        ),
                        COL_YELLOW,
                        COL_BG,
                    );
                } else if self.con_hide_unavailable {
                    g.text(
                        2,
                        4,
                        "Hiding unavailable constructions",
                        COL_DIM,
                        COL_BG,
                    );
                }
            }
        }
        let list_w = (layout.cols / 2).max(30);
        let detail_x = list_w + 4;
        let page = layout.rows.saturating_sub(9).max(1);
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        if rows.is_empty() {
            let empty = if view.construction.groups.is_empty() {
                "You can not construct anything here."
            } else {
                "(no constructions match)"
            };
            g.text(2, 6, empty, COL_DIM, COL_BG);
        }
        for (i, r) in rows.iter().enumerate().skip(top).take(page) {
            let y = 6 + (i - top);
            if y >= layout.rows.saturating_sub(3) {
                break;
            }
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
            }
            let marker = if selected { ">" } else { " " };
            let suffix = if r.buildable { "" } else { " (unavailable)" };
            let label: String =
                format!("{marker} {}{suffix}", r.name).chars().take(list_w).collect();
            g.text(
                2,
                y,
                &label,
                if selected {
                    COL_ACCENT
                } else if r.buildable {
                    COL_FG
                } else {
                    COL_DIM
                },
                bg,
            );
        }
        // Detail pane: stages of the selected group
        // (construction_menu detail buffer; `<`/`>`
        // scroll it).
        if let Some(group) = rows.get(cursor) {
            let width = layout.cols.saturating_sub(detail_x + 2).max(10);
            let mut lines: Vec<(String, [u8; 4])> = Vec::new();
            let multi = group.stages.len() > 1;
            for (i, stage) in group.stages.iter().enumerate() {
                if self.con_hide_unavailable && !stage.buildable {
                    // CDDA detail skips spot-invalid stages
                    // when hiding; bounded: skip unbuildable.
                    continue;
                }
                if multi {
                    lines.push((
                        format!(
                            "Stage/Variant #{}: {}",
                            i + 1,
                            stage.result_name
                        ),
                        COL_ACCENT,
                    ));
                } else {
                    lines.push((
                        format!("Result: {}", stage.result_name),
                        COL_ACCENT,
                    ));
                }
                if !stage.result_desc.is_empty() {
                    for line in Self::wrap_plain(&stage.result_desc, width) {
                        lines.push((line, COL_DIM));
                    }
                }
                if stage.skills.is_empty() {
                    lines.push(("Required skills: N/A".to_string(), COL_FG));
                } else {
                    let text = stage
                        .skills
                        .iter()
                        .map(|(s, lvl, _)| format!("{s} {lvl}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    lines.push((format!("Required skills: {text}"), COL_FG));
                }
                if !stage.pre_terrain_names.is_empty() {
                    lines.push((
                        format!(
                            "Requires: {}",
                            stage.pre_terrain_names.join(", ")
                        ),
                        COL_FG,
                    ));
                }
                if let Some(note) = &stage.pre_note {
                    lines.push((format!("Annotation: {note}"), COL_DIM));
                }
                lines.push((
                    format!(
                        "Time: {}",
                        crate::construction::duration_label(
                            stage.time_seconds
                        )
                    ),
                    COL_FG,
                ));
                for (text, ok) in &stage.requirements {
                    lines.push((
                        format!("{} {text}", if *ok { "+" } else { "-" }),
                        if *ok { COL_GREEN } else { COL_RED },
                    ));
                }
                for reason in &stage.reasons {
                    for line in Self::wrap_plain(reason, width) {
                        lines.push((line, COL_RED));
                    }
                }
                lines.push((String::new(), COL_FG));
            }
            let scroll = self.con_scroll.min(lines.len().saturating_sub(1));
            for (i, (line, color)) in lines.iter().skip(scroll).enumerate() {
                let y = 6 + i;
                if y >= layout.rows.saturating_sub(3) {
                    break;
                }
                let text: String = line.chars().take(width).collect();
                g.text(detail_x, y, &text, *color, COL_BG);
            }
        }
        if !self.con_notice.is_empty() {
            let text: String =
                self.con_notice.chars().take(layout.cols.saturating_sub(4)).collect();
            g.text(2, layout.rows.saturating_sub(2), &text, COL_YELLOW, COL_BG);
        }
        if layout.rows >= 1 {
            let toggle = if self.con_hide_unavailable {
                "; show unavailable"
            } else {
                "; hide unavailable"
            };
            g.text(
                2,
                layout.rows - 1,
                &format!(
                    "h/l/Tab category   / filter   {toggle}   </> scroll stage   Enter construct   Esc/q close"
                ),
                COL_DIM,
                COL_BG,
            );
        }
    }

    /// Zones manager screen (slice 7): zone list +
    /// options pane (zones_manager shape), with the
    /// modal popups rendered over the list area.
    fn render_zones(&mut self, view: &UiView, layout: &Layout) {
        let rows = self.zone_display_rows(view);
        let cursor = self.cursor.min(rows.len().saturating_sub(1));
        let pick_types = match &self.zone_mode {
            ZoneMode::TypePick { flow, filter, .. } => {
                self.zone_type_rows(view, flow, filter)
            }
            _ => Vec::new(),
        };
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Zones manager", COL_ACCENT, COL_BG);
        let show_label = if self.zone_show_all {
            "Showing all zones"
        } else {
            "Hiding distant zones"
        };
        g.text(
            2,
            2,
            &format!(
                "[a] Add  [p] Personal  [r] Remove  [e] Enable  [d] Disable  [t] Toggle zone display  [z] Enable personal  [x] Disable personal"
            ),
            COL_DIM,
            COL_BG,
        );
        g.text(
            2,
            3,
            &format!(
                "[=] Move up  [-] Move down  [Enter] Edit  [s] {show_label}  [m] Map   Shown faction: {}",
                crate::zones::ZONES_FACTION
            ),
            COL_DIM,
            COL_BG,
        );
        let list_w = (layout.cols / 2).max(30);
        let detail_x = list_w + 4;
        let page = layout.rows.saturating_sub(9).max(1);
        match &self.zone_mode {
            ZoneMode::TypePick { flow: _, filter, cursor: pick } => {
                let types = &pick_types;
                let pick = (*pick).min(types.len().saturating_sub(1));
                g.text(2, 5, "Select zone type:", COL_YELLOW, COL_BG);
                if filter.editing() || !filter.effective().is_empty() {
                    g.text(
                        24,
                        5,
                        &format!("Filter: {}_", filter.effective()),
                        COL_YELLOW,
                        COL_BG,
                    );
                }
                let top = if pick >= page { pick + 1 - page } else { 0 };
                if types.is_empty() {
                    g.text(2, 6, "(no zone types match)", COL_DIM, COL_BG);
                }
                for (i, t) in types.iter().enumerate().skip(top).take(page) {
                    let y = 6 + (i - top);
                    if y >= layout.rows.saturating_sub(3) {
                        break;
                    }
                    let selected = i == pick;
                    let bg = if selected { COL_HILITE_BG } else { COL_BG };
                    if selected {
                        g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
                    }
                    let label: String = format!(
                        "{} {}",
                        if selected { ">" } else { " " },
                        t.name
                    )
                    .chars()
                    .take(list_w)
                    .collect();
                    g.text(
                        2,
                        y,
                        &label,
                        if selected { COL_ACCENT } else { COL_FG },
                        bg,
                    );
                }
                if let Some(t) = types.get(pick) {
                    let width =
                        layout.cols.saturating_sub(detail_x + 2).max(10);
                    g.text(detail_x, 6, &t.name, COL_ACCENT, COL_BG);
                    for (i, line) in
                        Self::wrap_plain(&t.description, width).iter().enumerate()
                    {
                        g.text(detail_x, 8 + i, line, COL_FG, COL_BG);
                    }
                }
            }
            ZoneMode::OptionsEntry { flow, buf } => {
                let (title, yes_no) =
                    crate::zones::ZoneOptions::prompt(&flow.type_id)
                        .unwrap_or(("Options:", false));
                if yes_no {
                    g.text(
                        2,
                        6,
                        &format!("{title} [y]es [n]o"),
                        COL_YELLOW,
                        COL_BG,
                    );
                } else {
                    g.text(
                        2,
                        6,
                        &format!("{title} {buf}_"),
                        COL_YELLOW,
                        COL_BG,
                    );
                }
            }
            ZoneMode::NameEntry { buf, .. } => {
                g.text(
                    2,
                    6,
                    &format!("Zone name: {buf}_"),
                    COL_YELLOW,
                    COL_BG,
                );
            }
            ZoneMode::Position { first, cursor_pos, .. } => {
                let title = if first.is_none() {
                    "Select first point."
                } else {
                    "Select second point."
                };
                g.text(2, 6, title, COL_YELLOW, COL_BG);
                g.text(
                    2,
                    8,
                    &format!(
                        "Cursor: ({}, {}, {})",
                        cursor_pos[0], cursor_pos[1], cursor_pos[2]
                    ),
                    COL_FG,
                    COL_BG,
                );
                if let Some(f) = first {
                    g.text(
                        2,
                        9,
                        &format!(
                            "First point: ({}, {}, {})",
                            f[0], f[1], f[2]
                        ),
                        COL_FG,
                        COL_BG,
                    );
                }
                g.text(
                    2,
                    11,
                    "Direction keys move, Enter selects, Esc cancels.",
                    COL_DIM,
                    COL_BG,
                );
            }
            ZoneMode::MovePosition { cursor_pos, size, .. } => {
                g.text(2, 6, "Moving zone.", COL_YELLOW, COL_BG);
                g.text(
                    2,
                    8,
                    &format!(
                        "New start: ({}, {}, {})  size ({}, {}, {})",
                        cursor_pos[0],
                        cursor_pos[1],
                        cursor_pos[2],
                        size[0] + 1,
                        size[1] + 1,
                        size[2] + 1
                    ),
                    COL_FG,
                    COL_BG,
                );
                g.text(
                    2,
                    11,
                    "Direction keys move, Enter selects, Esc cancels.",
                    COL_DIM,
                    COL_BG,
                );
            }
            ZoneMode::EditMenu { id, cursor: pick } => {
                g.text(
                    2,
                    5,
                    "What do you want to change:",
                    COL_YELLOW,
                    COL_BG,
                );
                let row = view.zones.iter().find(|z| z.id == *id);
                let options_label = if row
                    .is_some_and(|z| z.type_id == "LOOT_CUSTOM")
                {
                    "Edit filter"
                } else {
                    "Edit options"
                };
                let entries = [
                    ("Edit name", true),
                    ("Edit type", true),
                    (
                        options_label,
                        row.is_some_and(|z| z.has_options),
                    ),
                    (
                        "Edit position",
                        row.is_some_and(|z| !z.is_vehicle),
                    ),
                    (
                        "Move position",
                        row.is_some_and(|z| !z.is_vehicle),
                    ),
                ];
                for (i, (label, enabled)) in entries.iter().enumerate() {
                    let y = 6 + i;
                    let selected = i == *pick;
                    let bg = if selected { COL_HILITE_BG } else { COL_BG };
                    if selected {
                        g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
                    }
                    g.text(
                        2,
                        y,
                        &format!("{} {}", i + 1, label),
                        if !enabled {
                            COL_DIM
                        } else if selected {
                            COL_ACCENT
                        } else {
                            COL_FG
                        },
                        bg,
                    );
                }
            }
            ZoneMode::SaveConfirm => {
                g.text(
                    2,
                    6,
                    "Save changes? [y]es [n]o [q]uit",
                    COL_YELLOW,
                    COL_BG,
                );
            }
            ZoneMode::Normal => {
                let top = if cursor >= page {
                    cursor + 1 - page
                } else {
                    0
                };
                if rows.is_empty() {
                    g.text(2, 6, "No Zones defined.", COL_DIM, COL_BG);
                }
                for (i, r) in rows.iter().enumerate().skip(top).take(page) {
                    let y = 6 + (i - top);
                    if y >= layout.rows.saturating_sub(3) {
                        break;
                    }
                    let selected = i == cursor;
                    let bg = if selected { COL_HILITE_BG } else { COL_BG };
                    if selected {
                        g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
                    }
                    let marker = if selected { ">>" } else { "  " };
                    let personal = if r.personal { "P: " } else { "" };
                    let mut label = format!(
                        "{marker} {personal}{}  {} {}",
                        r.name, r.distance, r.direction
                    );
                    if !r.enabled {
                        label.push_str(" (disabled)");
                    }
                    if !r.displayed {
                        label.push_str(" (not shown)");
                    }
                    if r.is_vehicle {
                        label.push_str(" *");
                    }
                    let label: String =
                        label.chars().take(list_w).collect();
                    g.text(
                        2,
                        y,
                        &label,
                        if selected {
                            COL_ACCENT
                        } else if r.enabled {
                            COL_FG
                        } else {
                            COL_DIM
                        },
                        bg,
                    );
                }
                // Options pane: selected zone's type +
                // option descriptions + rect.
                if let Some(r) = rows.get(cursor) {
                    g.text(detail_x, 6, &r.type_name, COL_ACCENT, COL_BG);
                    let mut y = 7;
                    if r.has_options {
                        g.text(detail_x, y, "Options", COL_FG, COL_BG);
                        y += 1;
                        for (k, v) in &r.options {
                            g.text(
                                detail_x + 2,
                                y,
                                &format!("{k}: {v}"),
                                COL_FG,
                                COL_BG,
                            );
                            y += 1;
                        }
                    }
                    g.text(
                        detail_x,
                        y + 1,
                        &format!(
                            "Rect: ({}, {}, {}) - ({}, {}, {})",
                            r.start[0],
                            r.start[1],
                            r.start[2],
                            r.end[0],
                            r.end[1],
                            r.end[2]
                        ),
                        COL_DIM,
                        COL_BG,
                    );
                }
            }
        }
        if !self.zone_notice.is_empty() {
            let text: String =
                self.zone_notice.chars().take(layout.cols.saturating_sub(4)).collect();
            g.text(2, layout.rows.saturating_sub(2), &text, COL_YELLOW, COL_BG);
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "j/k move   Enter edit   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }


    fn render_missions(&mut self, view: &UiView, layout: &Layout) {
        let rows = self.mission_rows(view);
        let cursor = self.cursor.min(rows.len().saturating_sub(1));
        let objective_name = view
            .mission_objective
            .and_then(|id| view.missions.iter().find(|m| m.id == id))
            .map(|m| m.name.clone());
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Your missions", COL_ACCENT, COL_BG);
        g.text(
            2,
            2,
            &Self::tab_bar(&["ACTIVE", "COMPLETED", "FAILED"], self.mission_tab),
            COL_FG,
            COL_BG,
        );
        if let Some(name) = &objective_name {
            g.text(2, 3, &format!("Current objective: {name}"), COL_YELLOW, COL_BG);
        }
        let list_w = (layout.cols / 3).max(20);
        let detail_x = list_w + 4;
        let page = layout.rows.saturating_sub(7).max(1);
        let top = if cursor >= page { cursor + 1 - page } else { 0 };
        if rows.is_empty() {
            let empty = match self.mission_tab {
                1 => "You haven't completed any missions!",
                2 => "You haven't failed any missions!",
                _ => "You have no active missions!",
            };
            g.text(2, 5, empty, COL_DIM, COL_BG);
        }
        for (i, m) in rows.iter().enumerate().skip(top).take(page) {
            let y = 5 + (i - top);
            if y >= layout.rows.saturating_sub(1) {
                break;
            }
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
            }
            let marker = if selected { ">" } else { " " };
            let star = if view.mission_objective == Some(m.id) {
                " *"
            } else {
                ""
            };
            let label: String = format!("{marker} {}{star}", m.name)
                .chars()
                .take(list_w)
                .collect();
            g.text(2, y, &label, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        // Detail pane (mission_ui draw_selected_description
        // shape over the bounded record).
        if let Some(m) = rows.get(cursor) {
            let width = layout.cols.saturating_sub(detail_x + 2).max(10);
            let mut lines: Vec<String> = vec![format!("Mission: {}", m.name)];
            if !m.origin.is_empty() {
                lines.push(format!("Given by: {}", m.origin));
            }
            if !m.faction_name.is_empty() {
                lines.push(format!("Faction: {}", m.faction_name));
            }
            lines.push(String::new());
            lines.extend(Self::wrap_plain(&m.description, width));
            if !m.target.is_empty() {
                lines.push(String::new());
                lines.push(format!("Target: {}", m.target));
            }
            if !m.reward.is_empty() {
                lines.push(format!("Reward: {}", m.reward));
            }
            if let Some(deadline) = &m.deadline_label {
                if self.mission_tab == 0 {
                    lines.push(format!("Deadline: {deadline}"));
                }
            }
            if let Some(finished) = &m.finished_label {
                let verb = if self.mission_tab == 1 {
                    "Completed"
                } else {
                    "Failed at"
                };
                lines.push(format!("{verb}: {finished}"));
            }
            for (i, line) in lines.iter().enumerate() {
                let y = 5 + i;
                if y >= layout.rows.saturating_sub(1) {
                    break;
                }
                g.text(detail_x, y, line, COL_FG, COL_BG);
            }
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "Tab/h/l tabs   j/k move   Enter set objective   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    fn render_factions(&mut self, view: &UiView, layout: &Layout) {
        let cursor = self.cursor.min(view.factions.len().saturating_sub(1));
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Factions", COL_ACCENT, COL_BG);
        g.text(
            2,
            2,
            &Self::tab_bar(
                &[
                    "YOUR FACTION",
                    "YOUR FOLLOWERS",
                    "OTHER FACTIONS",
                    "LORE",
                    "CREATURES",
                ],
                self.faction_tab,
            ),
            COL_FG,
            COL_BG,
        );
        let list_w = (layout.cols / 3).max(20);
        let detail_x = list_w + 4;
        match self.faction_tab {
            0 => {
                g.text(2, 5, "You have no camps", COL_LIGHT_RED, COL_BG);
            }
            1 => {
                g.text(2, 5, "You have no followers", COL_LIGHT_RED, COL_BG);
            }
            2 => {
                if view.factions.is_empty() {
                    g.text(
                        2,
                        5,
                        "You don't know of any factions.",
                        COL_LIGHT_RED,
                        COL_BG,
                    );
                }
                let page = layout.rows.saturating_sub(7).max(1);
                let top = if cursor >= page { cursor + 1 - page } else { 0 };
                for (i, f) in view.factions.iter().enumerate().skip(top).take(page) {
                    let y = 5 + (i - top);
                    if y >= layout.rows.saturating_sub(1) {
                        break;
                    }
                    let selected = i == cursor;
                    let bg = if selected { COL_HILITE_BG } else { COL_BG };
                    if selected {
                        g.fill_bg(1, y, list_w, 1, COL_HILITE_BG);
                    }
                    let marker = if selected { ">" } else { " " };
                    g.text(
                        2,
                        y,
                        &format!("{marker} {}", f.name),
                        if selected { COL_ACCENT } else { COL_FG },
                        bg,
                    );
                }
                if let Some(f) = view.factions.get(cursor) {
                    let width = layout.cols.saturating_sub(detail_x + 2).max(10);
                    // faction::faction_display: attitude line
                    // + description. Opinion axes/size/power
                    // are real state shown under it (CDDA
                    // keeps them off this screen; the sim
                    // shows its bounded record — declared).
                    let mut lines = vec![
                        format!(
                            "Attitude to you:           {}",
                            crate::factions::fac_ranking_text(f.likes_u)
                        ),
                        String::new(),
                    ];
                    lines.extend(Self::wrap_plain(&f.description, width));
                    lines.push(String::new());
                    lines.push(format!(
                        "Likes: {}   Respects: {}   Trusts: {}",
                        f.likes_u, f.respects_u, f.trusts_u
                    ));
                    lines.push(format!("Size: {}   Power: {}", f.size, f.power));
                    for (i, line) in lines.iter().enumerate() {
                        let y = 5 + i;
                        if y >= layout.rows.saturating_sub(1) {
                            break;
                        }
                        g.text(detail_x, y, line, COL_LIGHT_GRAY, COL_BG);
                    }
                }
            }
            3 => {
                g.text(
                    2,
                    5,
                    "You haven't learned anything about the world.",
                    COL_LIGHT_RED,
                    COL_BG,
                );
            }
            _ => {
                let width = layout.cols.saturating_sub(4).max(10);
                let text = "You haven't recorded sightings of any creatures.  \
                            Taking photos can be a good way to keep track of them.";
                for (i, line) in Self::wrap_plain(text, width).iter().enumerate() {
                    g.text(2, 5 + i, line, COL_LIGHT_RED, COL_BG);
                }
            }
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "Tab/h/l tabs   j/k move   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    fn render_diary(&mut self, view: &UiView, layout: &Layout) {
        let empty = UiDiary {
            owner: String::new(),
            pages: Vec::new(),
            events: Vec::new(),
            kills: Vec::new(),
            total_kills: 0,
            crafts: 0,
            missions_completed: 0,
            missions_failed: 0,
            missions_active: 0,
            days_survived: 0,
        };
        let diary = view.diary.as_ref().unwrap_or(&empty);
        let page_idx = self.diary_page.min(diary.pages.len().saturating_sub(1));
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(
            2,
            1,
            &format!("{}'s Diary", diary.owner),
            COL_ACCENT,
            COL_BG,
        );
        g.text(
            2,
            2,
            "n New page, Enter Edit text, d Delete page, e Export diary, \
             v View achievements, scores, and kills",
            COL_DIM,
            COL_BG,
        );
        // Pages pane (left).
        let pages_w = (layout.cols / 4).max(18);
        let pane_name = ["pages", "changes", "text"][self.diary_pane.min(2)];
        g.text(
            2,
            3,
            &format!("pages: {}   [pane: {pane_name}]", diary.pages.len()),
            if self.diary_pane == 0 { COL_ACCENT } else { COL_DIM },
            COL_BG,
        );
        let page_rows = layout.rows.saturating_sub(9).max(1);
        let top = if page_idx >= page_rows {
            page_idx + 1 - page_rows
        } else {
            0
        };
        for (i, p) in diary.pages.iter().enumerate().skip(top).take(page_rows) {
            let y = 4 + (i - top);
            let selected = i == page_idx;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(1, y, pages_w, 1, COL_HILITE_BG);
            }
            let marker = if selected { ">" } else { " " };
            let label: String = format!("{marker} {}. {}", i + 1, p.date_label)
                .chars()
                .take(pages_w)
                .collect();
            g.text(2, y, &label, if selected { COL_ACCENT } else { COL_FG }, bg);
        }
        // Change list + page text (right), head text above.
        let x = pages_w + 4;
        let width = layout.cols.saturating_sub(x + 2).max(10);
        if let Some(page) = diary.pages.get(page_idx) {
            g.text(x, 3, &page.head, COL_YELLOW, COL_BG);
            let mut y = 4;
            g.text(
                x,
                y,
                "Changes:",
                if self.diary_pane == 1 { COL_ACCENT } else { COL_DIM },
                COL_BG,
            );
            y += 1;
            if page.changes.is_empty() {
                g.text(x + 2, y, "(no changes since last page)", COL_DIM, COL_BG);
                y += 1;
            }
            for (i, line) in page.changes.iter().enumerate() {
                if y >= layout.rows.saturating_sub(6) {
                    break;
                }
                let selected = self.diary_pane == 1 && i == self.diary_change;
                let bg = if selected { COL_HILITE_BG } else { COL_BG };
                if selected {
                    g.fill_bg(x, y, width, 1, COL_HILITE_BG);
                }
                g.text(x + 2, y, line, COL_FG, bg);
                y += 1;
            }
            y += 1;
            g.text(
                x,
                y,
                "Entry:",
                if self.diary_pane == 2 { COL_ACCENT } else { COL_DIM },
                COL_BG,
            );
            y += 1;
            let text = if let DiaryMode::Edit { buf, .. } = &self.diary_mode {
                format!("{buf}_")
            } else {
                page.text.clone()
            };
            let lines = Self::wrap_plain(&text, width);
            for line in lines.iter().skip(self.diary_scroll) {
                if y >= layout.rows.saturating_sub(4) {
                    break;
                }
                g.text(x + 2, y, line, COL_FG, COL_BG);
                y += 1;
            }
        } else {
            g.text(x, 3, "(no pages yet — press n for a new page)", COL_DIM, COL_BG);
        }
        // Recent recorded events (the sim's event log
        // under the page area; CDDA folds these into the
        // change list — declared presentation).
        let ey = layout.rows.saturating_sub(4);
        g.text(2, ey, "Recent events:", COL_DIM, COL_BG);
        for (i, (when, text)) in diary.events.iter().rev().take(2).enumerate() {
            let line: String = format!("{when}  {text}")
                .chars()
                .take(layout.cols.saturating_sub(4))
                .collect();
            g.text(2, ey + 1 + i, &line, COL_LIGHT_GRAY, COL_BG);
        }
        // Modal prompts.
        match &self.diary_mode {
            DiaryMode::ConfirmDelete { .. } => {
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(1, y, "Really delete Page? (y/n)", COL_YELLOW, COL_HILITE_BG);
            }
            DiaryMode::ConfirmExport => {
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(1, y, "Export Diary as .txt? (y/n)", COL_YELLOW, COL_HILITE_BG);
            }
            DiaryMode::Edit { .. } => {
                let y = layout.rows.saturating_sub(2);
                g.fill_bg(0, y, layout.cols, 1, COL_HILITE_BG);
                g.text(
                    1,
                    y,
                    "Editing page text — Enter save, Esc cancel",
                    COL_YELLOW,
                    COL_HILITE_BG,
                );
            }
            DiaryMode::Normal => {}
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "Tab/h/l panes   j/k move   n new   Enter edit   d delete   e export   v scores   Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
    }

    fn render_scores(&mut self, view: &UiView, layout: &Layout) {
        let g = &mut self.grid;
        g.clear(COL_BG);
        g.text_bold(2, 1, "Your scores", COL_ACCENT, COL_BG);
        g.text(
            2,
            2,
            &Self::tab_bar(
                &["ACHIEVEMENTS", "CONDUCTS", "SCORES", "KILLS"],
                self.scores_tab,
            ),
            COL_FG,
            COL_BG,
        );
        let diary = view.diary.as_ref();
        let mut lines: Vec<String> = Vec::new();
        match self.scores_tab {
            0 => {
                // No achievement state in the sim yet —
                // empty honestly (declared).
                lines.push("(no achievements recorded)".to_string());
            }
            1 => {
                lines.push("(no conducts recorded)".to_string());
            }
            2 => {
                if let Some(d) = diary {
                    lines.push(format!("Days survived: {}", d.days_survived));
                    lines.push(format!("Missions completed: {}", d.missions_completed));
                    lines.push(format!("Missions failed: {}", d.missions_failed));
                    lines.push(format!("Missions active: {}", d.missions_active));
                    lines.push(format!("Items crafted: {}", d.crafts));
                    lines.push(format!("Total kills: {}", d.total_kills));
                }
            }
            _ => {
                if let Some(d) = diary {
                    if d.kills.is_empty() {
                        lines.push("(no kills yet)".to_string());
                    }
                    for (name, count) in &d.kills {
                        lines.push(format!("{name}: {count}"));
                    }
                    lines.push(String::new());
                    lines.push(format!("Total kills: {}", d.total_kills));
                }
            }
        }
        for (i, line) in lines.iter().enumerate() {
            let y = 4 + i;
            if y >= layout.rows.saturating_sub(1) {
                break;
            }
            g.text(2, y, line, COL_FG, COL_BG);
        }
        if layout.rows >= 1 {
            g.text(
                2,
                layout.rows - 1,
                "Tab/h/l tabs   Esc/q back to diary",
                COL_DIM,
                COL_BG,
            );
        }
    }

    fn render_adv(&mut self, view: &UiView, layout: &Layout) {
        let mid = layout.cols / 2;
        let page = layout.rows.saturating_sub(7).max(1);
        let panes: [Vec<AdvRow>; 2] = [
            self.adv_display_rows(view, 0),
            self.adv_display_rows(view, 1),
        ];
        let cursors = self.adv_cursors;
        let focus = self.adv_focus;
        let favorites = self.item_favorites.clone();
        let subtitle = if !self.adv_notice.is_empty() {
            self.adv_notice.clone()
        } else if self.adv_filter.editing() {
            format!("Filter: {}_", self.adv_filter.effective())
        } else {
            let cat = if self.adv_category_mode {
                "   category selection"
            } else {
                ""
            };
            let filt = if self.adv_filter.effective().is_empty() {
                String::new()
            } else {
                format!("   Filter: {}", self.adv_filter.effective())
            };
            format!(
                "Sort: {}{cat}{filt}   Volume (L): {:.2}/{:.2}",
                self.adv_sort.label(),
                litres(view.volume_used_ml),
                litres(view.volume_capacity_ml)
            )
        };
        let qty_line = self.adv_qty.as_ref().map(|buf| {
            let max = self
                .adv_selected(view)
                .map_or(0, |r| r.row.count);
            format!("Move how many? {buf}_ (max {max})   Enter: move   Esc: cancel")
        });
        let detail = if self.adv_detail {
            self.adv_selected(view).map(|sel| {
                let r = &sel.row;
                let mut lines = vec![
                    r.name.clone(),
                    format!(
                        "Count: {}   Weight: {:.1} lbs   Volume: {:.2} L",
                        r.count,
                        lbs(r.weight_g * r.count as u64),
                        litres(r.volume_ml * r.count as u64)
                    ),
                ];
                if r.length_mm > 0 {
                    lines.push(format!(
                        "Length: {:.1} in",
                        r.length_mm as f64 / 25.4
                    ));
                }
                if !r.description.is_empty() {
                    lines.push(r.description.clone());
                }
                lines.extend(r.props.iter().cloned());
                if r.container_capacity_ml > 0 {
                    lines.push(format!(
                        "Contents: {} units (o examines, c opens)",
                        r.contents_units
                    ));
                }
                lines
            })
        } else {
            None
        };
        let g = &mut self.grid;
        g.clear(COL_BG);
        if layout.rows > 1 {
            g.text_bold(2, 1, "Advanced Inventory Manager", COL_ACCENT, COL_BG);
        }
        if layout.rows > 2 {
            let fg = if self.adv_notice.is_empty() {
                COL_DIM
            } else {
                COL_YELLOW
            };
            g.text(2, 2, &subtitle, fg, COL_BG);
        }
        for pane in 0..2 {
            let x0 = if pane == 0 { 2 } else { mid + 2 };
            let width = if pane == 0 {
                mid.saturating_sub(4)
            } else {
                layout.cols.saturating_sub(mid + 4)
            };
            let pv = &view.adv_panes[pane];
            let vol = match pv.capacity_ml {
                Some(cap) => format!(
                    "  {:.2}/{:.2} L",
                    litres(pv.used_ml),
                    litres(cap)
                ),
                None => format!("  {:.2} L", litres(pv.used_ml)),
            };
            let header = if pane == focus {
                format!("[{}]{vol}", pv.title)
            } else {
                format!(" {}{vol}", pv.title)
            };
            let header: String = header.chars().take(width.max(4)).collect();
            g.text_bold(x0, 3, &header, COL_PINK, COL_BG);
            let rows = &panes[pane];
            if rows.is_empty() {
                g.text(x0, 4, "(empty)", COL_DIM, COL_BG);
            }
            let cursor = cursors[pane].min(rows.len().saturating_sub(1));
            let top = if cursor >= page {
                cursor + 1 - page
            } else {
                0
            };
            for (i, adv) in rows.iter().enumerate().skip(top).take(page) {
                let y = 4 + (i - top);
                if y >= layout.rows.saturating_sub(2) {
                    break;
                }
                let r = &adv.row;
                let selected = pane == focus && i == cursor;
                let bg = if selected { COL_HILITE_BG } else { COL_BG };
                if selected {
                    g.fill_bg(x0 - 1, y, width + 2, 1, COL_HILITE_BG);
                }
                let mut line = String::new();
                if favorites.contains(&r.item_id) {
                    line.push_str("* ");
                }
                if r.damage > 0 {
                    line.push_str(crate::defs::DefRegistry::damage_indicator(
                        r.damage,
                    ));
                    line.push(' ');
                }
                line.push_str(&r.name);
                if r.count > 1 {
                    line.push_str(&format!(" x{}", r.count));
                }
                if r.worn {
                    line.push_str(" (worn)");
                }
                if r.wielded {
                    line.push_str(" (wielded)");
                }
                if r.container_capacity_ml > 0 && r.contents_units > 0 {
                    line.push_str(&format!(" [{} inside]", r.contents_units));
                }
                if r.auto_pickup {
                    line.push_str(" (auto-pickup)");
                }
                let wv = format!(
                    "{:.1} lbs {:.2} L",
                    lbs(r.weight_g * r.count as u64),
                    litres(r.volume_ml * r.count as u64)
                );
                let name_w = width.saturating_sub(wv.chars().count() + 3).max(4);
                let line: String = line.chars().take(name_w).collect();
                let marker = if selected { ">" } else { " " };
                let fg = if selected { COL_ACCENT } else { COL_FG };
                g.text(x0, y, &format!("{marker} {line}"), fg, bg);
                let wx = x0 + width.saturating_sub(wv.chars().count());
                g.text(wx, y, &wv, COL_DIM, bg);
            }
        }
        for y in 3..layout.rows.saturating_sub(2) {
            g.put(mid, y, '│', COL_DIM, COL_BG);
        }
        if let Some(line) = qty_line {
            let y = layout.rows.saturating_sub(3);
            g.text(2, y, &line, COL_YELLOW, COL_BG);
        }
        if layout.rows >= 2 {
            g.text(
                2,
                layout.rows - 2,
                "1-9 tiles  i inventory  a around  w worn  c container  x parent  d dragged  h/l/Tab pane",
                COL_DIM,
                COL_BG,
            );
            g.text(
                2,
                layout.rows - 1,
                "Enter move  M stack  , all  m some  s sort  * favorite  e examine  o contents  u unload  p auto-pickup  / filter  Esc/q close",
                COL_DIM,
                COL_BG,
            );
        }
        if let Some(lines) = detail {
            let w = (layout.cols * 2 / 3).max(20);
            let h = (lines.len() + 4).min(layout.rows.saturating_sub(2).max(4));
            let x0 = layout.cols.saturating_sub(w) / 2;
            let y0 = layout.rows.saturating_sub(h) / 2;
            g.fill_bg(x0, y0, w, h, COL_BG);
            g.border(x0, y0, w, h, COL_FG, COL_BG);
            for (i, line) in lines.iter().enumerate() {
                if i + 2 >= h - 1 {
                    break;
                }
                let text: String = line.chars().take(w.saturating_sub(4)).collect();
                if i == 0 {
                    g.text_bold(x0 + 2, y0 + 1 + i, &text, COL_ACCENT, COL_BG);
                } else {
                    g.text(x0 + 2, y0 + 1 + i, &text, COL_FG, COL_BG);
                }
            }
            g.text(x0 + 2, y0 + h - 2, "Esc/q: back", COL_DIM, COL_BG);
        }
    }

    /// Examine-contents overlay (slice 3): the container's
    /// contents with used/capacity, over Inventory or
    /// AdvancedInventory. Classic grid in both styles.
    fn render_contents_overlay(&mut self, view: &UiView, layout: &Layout) {
        let Some(contents) = &view.contents else {
            return;
        };
        let w = (layout.cols * 2 / 3).max(24);
        let h = (contents.rows.len() + 6).min(layout.rows.saturating_sub(2).max(6));
        let x0 = layout.cols.saturating_sub(w) / 2;
        let y0 = layout.rows.saturating_sub(h) / 2;
        let cursor = self
            .contents_cursor
            .min(contents.rows.len().saturating_sub(1));
        let g = &mut self.grid;
        g.fill_bg(x0, y0, w, h, COL_BG);
        g.border(x0, y0, w, h, COL_FG, COL_BG);
        g.text_bold(x0 + 2, y0 + 1, &contents.title, COL_ACCENT, COL_BG);
        g.text(
            x0 + 2,
            y0 + 2,
            &format!(
                "Volume (L): {:.2}/{:.2}",
                litres(contents.used_ml),
                litres(contents.capacity_ml)
            ),
            COL_DIM,
            COL_BG,
        );
        if contents.rows.is_empty() {
            g.text(x0 + 2, y0 + 4, "(empty)", COL_DIM, COL_BG);
        }
        for (i, r) in contents.rows.iter().enumerate() {
            let y = y0 + 4 + i;
            if y >= y0 + h - 2 {
                break;
            }
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(x0 + 1, y, w - 2, 1, COL_HILITE_BG);
            }
            let mut line = r.name.clone();
            if r.count > 1 {
                line.push_str(&format!(" x{}", r.count));
            }
            let wv = format!(
                "{:.1} lbs {:.2} L",
                lbs(r.weight_g * r.count as u64),
                litres(r.volume_ml * r.count as u64)
            );
            let marker = if selected { ">" } else { " " };
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(x0 + 2, y, &format!("{marker} {line}"), fg, bg);
            let wx = x0 + w - 2 - wv.chars().count();
            g.text(wx, y, &wv, COL_DIM, bg);
        }
        g.text(x0 + 2, y0 + h - 2, "Esc/q: back", COL_DIM, COL_BG);
    }

    /// Related recipes (slice 2): COMPONENTS / RESULTS
    /// sections; Enter jumps the crafting cursor.
    fn render_related(&mut self, _view: &UiView, layout: &Layout) {
        let rows: Vec<String> = self
            .related_rows
            .iter()
            .map(|r| {
                if r.recipe_idx.is_none() {
                    r.label.clone()
                } else {
                    format!("  {}", r.label)
                }
            })
            .collect();
        self.render_classic_list(
            layout,
            "Related recipes:",
            "Recipes producing its components, and recipes using its result",
            &rows,
            "(no related recipes)",
            "j/k move   Enter/click: jump to recipe   Esc/q: back",
        );
    }

    /// Click for the slice-1 list states (mouse parity):
    /// Help/ListItems click selects the row (full-frame
    /// geometry, rows from grid row 3); ActionMenu click
    /// executes the entry (pending request the world
    /// drains, the context-menu shape).
    fn apply_classic_click(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        let layout = self.layout();
        let col = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
        let row = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
        // Slice 8 manager click (mouse only).
        if self.state.is_manager() {
            return self.apply_manager_click(col, row, view);
        }
        // Slice 4 overmap click (CDDA SELECT): move the
        // cursor to the clicked cell. Mouse only; no
        // invented keyboard binding.
        if self.state == UiState::Overmap {
            if self.overmap_capturing() {
                return false;
            }
            let (map_w, map_h, _) = self.overmap_geometry(&layout);
            let (sx, sy) = self.overmap_scale();
            if col >= map_w || row < 1 || row > map_h {
                return false;
            }
            let origin = [
                self.overmap_cursor[0] - (map_w as i32 / sx) / 2,
                self.overmap_cursor[1] - (map_h as i32 / sy) / 2,
            ];
            let cell = [
                origin[0] + col as i32 / sx,
                origin[1] + (row as i32 - 1) / sy,
                self.overmap_cursor[2],
            ];
            if cell == self.overmap_cursor {
                return false;
            }
            self.overmap_cursor = cell;
            return true;
        }
        // Slice 3 advinv click (mouse parity): click a
        // pane row to focus/select it; click the selected
        // row to move a single item (world executes).
        if self.state == UiState::AdvancedInventory {
            if self.contents_for.is_some() || self.adv_detail {
                self.contents_for = None;
                self.adv_detail = false;
                return true;
            }
            if row < 4 {
                return false;
            }
            let pane = if col < layout.cols / 2 { 0 } else { 1 };
            let rows = self.adv_display_rows(view, pane);
            let page = layout.rows.saturating_sub(7).max(1);
            let cursor = self.adv_cursors[pane].min(rows.len().saturating_sub(1));
            let top = if cursor >= page { cursor + 1 - page } else { 0 };
            let idx = top + (row - 4);
            if idx >= rows.len() {
                return false;
            }
            if pane == self.adv_focus && idx == cursor {
                self.remaining_click = Some(RemainingClick::AdvMoveSingle);
                return true;
            }
            self.adv_focus = pane;
            self.adv_cursors[pane] = idx;
            return true;
        }
        if self.state == UiState::ActionMenu {
            let (t, l, b, r) = self.palette_window(&layout);
            if col < l || col > r || row < t + 3 || row >= b {
                return false;
            }
            let page = b.saturating_sub(t + 4).max(1);
            let idx = self.classic_list_top(page) + (row - (t + 3));
            if idx >= self.action_menu_rows().len() {
                return false;
            }
            self.cursor = idx;
            self.remaining_click = Some(RemainingClick::ActionMenuEntry(idx));
            return true;
        }
        // Slice 5 click (mouse only): missions/factions
        // list rows start at row 5 in the left pane;
        // clicking the selected ACTIVE mission sets the
        // objective (CDDA double-click/CONFIRM shape).
        if matches!(self.state, UiState::Missions | UiState::Factions) {
            let list_w = (layout.cols / 3).max(20);
            if row < 5 || col > list_w + 1 {
                return false;
            }
            let len = self.list_len(view);
            let page = layout.rows.saturating_sub(7).max(1);
            let cursor = self.cursor.min(len.saturating_sub(1));
            let top = if cursor >= page { cursor + 1 - page } else { 0 };
            let idx = top + (row - 5);
            if idx >= len {
                return false;
            }
            if idx == self.cursor && self.state == UiState::Missions && self.mission_tab == 0 {
                if let Some(m) = self.mission_rows(view).get(idx) {
                    self.remaining_click = Some(RemainingClick::MissionObjective(m.id));
                    return true;
                }
                return false;
            }
            if idx == self.cursor {
                return false;
            }
            self.cursor = idx;
            return true;
        }
        // Slice 5 diary click: select a page row.
        if self.state == UiState::Diary {
            if self.diary_capturing() || row < 4 {
                return false;
            }
            let pages = view.diary.as_ref().map_or(0, |d| d.pages.len());
            let pages_w = (layout.cols / 4).max(18);
            if col > pages_w + 1 {
                return false;
            }
            let page_rows = layout.rows.saturating_sub(9).max(1);
            let cur = self.diary_page.min(pages.saturating_sub(1));
            let top = if cur >= page_rows { cur + 1 - page_rows } else { 0 };
            let idx = top + (row - 4);
            if idx >= pages || idx == self.diary_page {
                return false;
            }
            self.diary_page = idx;
            self.diary_pane = 0;
            self.diary_change = 0;
            self.diary_scroll = 0;
            return true;
        }
        // Slice 6 click (mouse only): bionics/mutations/
        // sort list rows; clicking the selected bionic/
        // mutation activates it (CONFIRM shape), clicking
        // the selected armor toggles MOVE_ARMOR selection.
        if matches!(
            self.state,
            UiState::Bionics | UiState::Mutations | UiState::SortArmor | UiState::BodyStatus
        ) {
            if self.slice6_capturing() {
                return false;
            }
            let (list_top, list_w) = match self.state {
                UiState::Bionics => (6, (layout.cols / 2).max(30)),
                UiState::Mutations => (5, (layout.cols / 2).max(30)),
                UiState::SortArmor => (6, (layout.cols / 3).max(28)),
                _ => (3, (layout.cols / 3).max(24)),
            };
            if row < list_top || col > list_w + 1 {
                return false;
            }
            let len = self.list_len(view);
            let page = layout.rows.saturating_sub(9).max(1);
            let cursor = self.cursor.min(len.saturating_sub(1));
            let top = if cursor >= page { cursor + 1 - page } else { 0 };
            let idx = if self.state == UiState::BodyStatus {
                row - list_top
            } else {
                top + (row - list_top)
            };
            if idx >= len {
                return false;
            }
            if idx == self.cursor {
                return match self.state {
                    UiState::Bionics => {
                        match self.bionic_display_rows(view).get(idx) {
                            Some(r) => {
                                self.remaining_click =
                                    Some(RemainingClick::BionicToggle(r.index));
                                true
                            }
                            None => false,
                        }
                    }
                    UiState::Mutations => {
                        match self.mutation_display_rows(view).get(idx) {
                            Some(r) => {
                                self.remaining_click =
                                    Some(RemainingClick::MutationToggle(r.index));
                                true
                            }
                            None => false,
                        }
                    }
                    UiState::SortArmor => {
                        let rows = self.sort_display_rows(view);
                        self.sort_toggle_select(rows.get(idx))
                    }
                    _ => false,
                };
            }
            self.cursor = idx;
            return true;
        }
        // Slice 6 medical click: select column/row.
        if self.state == UiState::Medical {
            if row < 6 {
                return false;
            }
            let col_w = (layout.cols / 3).max(24);
            let col_idx = ((col.saturating_sub(2)) / col_w).min(2);
            let idx = row - 6;
            if idx >= self.medical_col_len(view, col_idx) {
                return false;
            }
            if col_idx == self.medical_col && idx == self.medical_cursors[col_idx] {
                return false;
            }
            self.medical_col = col_idx;
            self.medical_cursors[col_idx] = idx;
            return true;
        }
        // Slice 7 click (mouse only): construction/zones
        // list rows start at row 6; clicking the selected
        // row confirms (construction Enter shape / zones
        // edit menu). Modal modes capture clicks off.
        if matches!(self.state, UiState::Construction | UiState::Zones) {
            if self.slice7_capturing() {
                return false;
            }
            let list_w = (layout.cols / 2).max(30);
            if row < 6 || col > list_w + 1 {
                return false;
            }
            let len = self.list_len(view);
            let page = layout.rows.saturating_sub(9).max(1);
            let cursor = self.cursor.min(len.saturating_sub(1));
            let top = if cursor >= page { cursor + 1 - page } else { 0 };
            let idx = top + (row - 6);
            if idx >= len {
                return false;
            }
            if idx == self.cursor {
                self.remaining_click = Some(match self.state {
                    UiState::Construction => {
                        RemainingClick::ConstructionConfirm
                    }
                    _ => RemainingClick::ZoneEdit,
                });
                return true;
            }
            self.cursor = idx;
            return true;
        }
        let len = self.list_len(view);
        if len == 0 || row < 3 {
            return false;
        }
        let page = self.classic_page_rows();
        let idx = self.classic_list_top(page) + (row - 3);
        if idx >= len {
            return false;
        }
        if idx == self.cursor {
            // Slice 2 mouse parity: clicking the selected
            // row confirms it (CDDA SELECT on the selected
            // entry is CONFIRM) in the pick/jump lists.
            return match self.state {
                UiState::CompareSelect => self.compare_pick(view),
                UiState::RelatedRecipes => self.related_jump(view),
                UiState::RepairSelect => {
                    self.remaining_click = Some(RemainingClick::RepairConfirm);
                    true
                }
                _ => false,
            };
        }
        if self.state == UiState::RelatedRecipes
            && self.related_rows.get(idx).is_some_and(|r| r.recipe_idx.is_none())
        {
            return false; // section heading selects nothing
        }
        self.cursor = idx;
        true
    }

    /// The selector renderer (Pickup / Drop / DropAdjacent;
    /// Lane M1 behaviour, Parity P3 geometry): CDDA's
    /// inventory_selector windows — Pickup at rows 10..34,
    /// Multidrop at rows 8..36 on the 142×45 grid (the P0
    /// goldens), over the still-drawn sidebar. Each row
    /// carries its mark box — `[x]` when marked for the
    /// confirmed set, `[ ]` otherwise (CDDA's PICKUP context
    /// marks rows before confirming) — and its stack's
    /// weight/volume. Titles are CDDA's: "Pickup" (the P0
    /// run caught the M1 renderer's "Pick up") and
    /// "Multidrop" for both drop states. The hint lines
    /// carry the sim's real bindings in CDDA's hint-line
    /// shape. Drop's section row carries the
    /// "Items worn" heading plus the worn set's names (Lane
    /// M2 — heading-only before the worn model existed, map
    /// Dp3) beside "ITEMS TO DROP"; Pickup's carries "FLOOR"
    /// beside "ITEMS TO PICK UP".
    fn render_selector(&mut self, view: &UiView, layout: &Layout) {
        if self.modern_selectors() {
            return self.render_selector_modern(view, layout);
        }
        self.sel_ensure(view);
        let win = self.sel_base(view, layout);
        let (t, l, _b, _r) = win;
        let (title, section, empty_text) = match self.state {
            UiState::Pickup => ("Pickup", "ITEMS TO PICK UP", "(nothing here to pick up)"),
            _ => ("Multidrop", "ITEMS TO DROP", "(nothing carried)"),
        };
        {
            let g = &mut self.grid;
            g.text_bold(l + 2, t + 1, title, COL_ACCENT, COL_BG);
            match self.state {
                UiState::Pickup => {
                    g.text(
                        l + 2,
                        t + 2,
                        "Space mark   Right mark   Left unmark",
                        COL_DIM,
                        COL_BG,
                    );
                    g.text(
                        l + 2,
                        t + 3,
                        "Enter confirm   / filter   Esc cancel",
                        COL_DIM,
                        COL_BG,
                    );
                    g.text(l + 2, t + 5, "FLOOR", COL_PINK, COL_BG);
                }
                _ => {
                    g.text(
                        l + 2,
                        t + 2,
                        "To drop x items, type a number before selecting.",
                        COL_DIM,
                        COL_BG,
                    );
                    // The worn section heading plus the
                    // worn set's names (Lane M2 — heading
                    // only before the worn model existed,
                    // map Dp3). The names run along the
                    // section row, after the section label:
                    // the list area below belongs to the
                    // carried rows.
                    g.text(l + 2, t + 5, "Items worn", COL_PINK, COL_BG);
                    if !view.worn_names.is_empty() {
                        g.text(
                            l + 28,
                            t + 5,
                            &view.worn_names.join(", "),
                            COL_DIM,
                            COL_BG,
                        );
                    }
                }
            }
            g.text(l + 14, t + 5, section, COL_FG, COL_BG);
        }
        self.sel_header(view, win);
        self.sel_rows_draw(view, win, empty_text);
        let right = match self.state {
            UiState::Pickup => "< [;] hierarchy >",
            _ => "< [;] categories >",
        };
        self.sel_footer(win, right);
    }

    /// Look around (Lane P5): CDDA's `w_info` panel —
    /// sidebar-sized, full height, bordered, with
    /// "< Look around >" centered on its top border row
    /// (center_print, green inner text) and the tile-info
    /// lines (print_all_tile_info, first_line = 1) inside,
    /// wrapped to the panel's inner width so nothing spills
    /// into the terrain area. The world builds the lines
    /// (names, prose, concealment, features, move cost,
    /// lighting, occupants, items — each with its CDDA
    /// colour role); this renderer only wraps and colours.
    /// The footer is CDDA's own hint pair at the window's
    /// bottom rows (getmaxy-3 / getmaxy-2): the extended-
    /// description opener and the fast-scroll toggle (its
    /// colour brightens while fast scroll is on). CDDA has
    /// no "Cursor: (x, y, z)" heading — the cursor position
    /// is conveyed by the cursor on the map (the frame
    /// carries it as the look cursor for the engine).
    fn render_look(&mut self, view: &UiView, layout: &Layout) {
        let modern = self.modern_remaining();
        let state = self.state;
        let target_throw = self.target_throw;
        let look_fast_scroll = self.look_fast_scroll;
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
        // Lane M2's targeting state shares this renderer
        // with its own title (the same panel machinery;
        // CDDA's targeting overlay names the action the
        // same way).
        let title = match (state, modern) {
            (UiState::Targeting, true) if target_throw.is_some() => "< Throw (Modern) >",
            (UiState::Targeting, true) => "< Fire (Modern) >",
            (UiState::Targeting, false) if target_throw.is_some() => "< Throw >",
            (UiState::Targeting, false) => "< Fire >",
            (_, true) => "< Look around (Modern) >",
            (_, false) => "< Look around >",
        };
        let tx = sb + w.saturating_sub(title.len()) / 2;
        g.text(tx, 0, title, COL_GREEN, COL_BG);
        // Tile-info lines inside the panel, from row 1 (CDDA's
        // first_line), wrapped at the inner width (text starts
        // at sb+2, right border at sb+w-1). Bottom rows are
        // reserved for the hints, as in CDDA (last_line =
        // getmaxy-4), so content stops above them.
        let inner_w = w.saturating_sub(3).max(1);
        let last_content_row = layout.rows.saturating_sub(if modern { 6 } else { 4 });
        let mut row = 1usize;
        // Slice 6 Modern targeting: the real weapon/ammo/
        // mode/distance facts above the tile lines.
        if modern && state == UiState::Targeting {
            if let Some(t) = &view.target {
                let mut info: Vec<String> = Vec::new();
                if let Some(item) = &t.throw_item {
                    info.push(format!("Throwing: {item}"));
                }
                if let Some(gun) = &t.gun_name {
                    info.push(format!("Weapon: {gun}"));
                    for (name, n, sel) in &t.ammo {
                        info.push(format!(
                            "Ammo: {name} x{n}{}",
                            if *sel { " (selected)" } else { "" }
                        ));
                    }
                    info.push(format!("Mode: {}", t.mode));
                }
                info.push(format!(
                    "Distance: {}.{} / {} tiles{}",
                    t.distance_tenths / 10,
                    (t.distance_tenths % 10).abs(),
                    t.max_range,
                    if t.in_range { "" } else { " (out of range)" }
                ));
                for line in info {
                    if row > last_content_row { break; }
                    let fg = if line.contains("out of range") { COL_LIGHT_RED } else { COL_ACCENT };
                    g.text(sb + 2, row, &line, fg, COL_BG);
                    row += 1;
                }
                row += 1;
            }
        }
        // Slice 9 Classic targeting panel: CDDA
        // target_ui panel order — cursor range/targets,
        // firing mode + ammo, Recoil band, then the aim
        // rows (Steadiness, declared dispersion and hit
        // chance, Regular/Careful/Precise turns-to-fire).
        // Classic only: the Modern targeting grid above
        // is unchanged (interim rule).
        if !modern && state == UiState::Targeting {
            if let Some(t) = &view.target {
                let mut info: Vec<(String, [u8; 4])> = Vec::new();
                info.push((
                    format!(
                        "Range: {}/{}  Targets: {}",
                        (t.distance_tenths + 5) / 10,
                        t.max_range,
                        t.targets
                    ),
                    if t.in_range { COL_LIGHT_GRAY } else { COL_LIGHT_RED },
                ));
                if let Some(item) = &t.throw_item {
                    info.push((format!("Throwing: {item}"), COL_LIGHT_GRAY));
                } else {
                    info.push((format!("Firing mode: {}", t.mode), COL_LIGHT_GRAY));
                    for (name, n, sel) in &t.ammo {
                        if *sel {
                            info.push((format!("Ammo: {name} ({n})"), COL_LIGHT_GRAY));
                        }
                    }
                    if let Some(a) = &t.aim {
                        info.push((format!("Recoil: {}", a.recoil_word), COL_LIGHT_GRAY));
                        info.push((
                            format!("Steadiness: {}%", a.steadiness_pct),
                            COL_LIGHT_GRAY,
                        ));
                        info.push((
                            format!("Dispersion: {}", a.dispersion),
                            COL_LIGHT_GRAY,
                        ));
                        info.push((
                            format!("Hit chance: {}% ({})", a.hit_pct, a.confidence),
                            COL_LIGHT_GRAY,
                        ));
                        for (label, key, turns) in &a.aim_rows {
                            info.push((
                                format!("[{key}] {label} Aim | Turns to fire: {turns}"),
                                COL_LIGHT_GRAY,
                            ));
                        }
                    }
                }
                info.push((
                    format!(
                        "Snap-to-target: {}  Shift view: {}",
                        if t.snap_to_target { "on" } else { "off" },
                        if t.shifting_view { "on" } else { "off" }
                    ),
                    COL_DIM,
                ));
                for (line, fg) in info {
                    if row > last_content_row { break; }
                    g.text(sb + 2, row, &line, fg, COL_BG);
                    row += 1;
                }
                row += 1;
            }
        }
        'lines: for line in &view.look_lines {
            let fg = match line.kind {
                LookLineKind::Area => COL_YELLOW,
                LookLineKind::Name => COL_WHITE,
                LookLineKind::Body => COL_LIGHT_GRAY,
                LookLineKind::Warn => COL_LIGHT_RED,
            };
            let mut rest = line.text.as_str();
            loop {
                if row > last_content_row {
                    break 'lines;
                }
                if rest.chars().count() <= inner_w {
                    g.text(sb + 2, row, rest, fg, COL_BG);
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
                g.text(sb + 2, row, &head, fg, COL_BG);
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
        // Footer hints, CDDA's rows and wording (the LOOK
        // context's key letters + action names). The
        // fast-scroll line brightens while the toggle is on
        // (c_light_green vs c_green upstream).
        if layout.rows >= 4 && modern {
            // Mouse-first buttons (clickable in the grid
            // mirror; the Blitz document is primary).
            if state == UiState::Targeting {
                g.text(sb + 2, layout.rows - 3, "[Confirm target]", COL_LIGHT_GREEN, COL_BG);
                if target_throw.is_none() {
                    let mode = view.target.as_ref().map(|t| t.mode.as_str()).unwrap_or("Single");
                    g.text(
                        sb + 2,
                        layout.rows - 2,
                        &format!("[Switch ammo] [Mode: {mode}]"),
                        COL_GREEN,
                        COL_BG,
                    );
                } else {
                    g.text(sb + 2, layout.rows - 2, "[Cancel]", COL_GREEN, COL_BG);
                }
            } else {
                g.text(
                    sb + 2,
                    layout.rows - 3,
                    "[Extended description]",
                    COL_LIGHT_GREEN,
                    COL_BG,
                );
                g.text(sb + 2, layout.rows - 4, "[Blind throw]", COL_LIGHT_GREEN, COL_BG);
                let fs = if look_fast_scroll { "on" } else { "off" };
                g.text(
                    sb + 2,
                    layout.rows - 2,
                    &format!("[Fast scroll: {fs}] [Close]"),
                    COL_GREEN,
                    COL_BG,
                );
            }
        } else if layout.rows >= 4 {
            if state == UiState::Targeting {
                // Slice 9: CDDA draw_controls_list wording
                // for the TARGET context.
                if target_throw.is_none() {
                    g.text(
                        sb + 2,
                        layout.rows - 3,
                        "[Tab] Cycle targets; [f] to fire.",
                        COL_LIGHT_GREEN,
                        COL_BG,
                    );
                    g.text(
                        sb + 2,
                        layout.rows - 2,
                        "[.] steady aim. [,] stop aiming.",
                        COL_GREEN,
                        COL_BG,
                    );
                } else {
                    g.text(
                        sb + 2,
                        layout.rows - 3,
                        "[Tab] Cycle targets; [f] to throw.",
                        COL_LIGHT_GREEN,
                        COL_BG,
                    );
                    g.text(sb + 2, layout.rows - 2, "Esc - Cancel", COL_GREEN, COL_BG);
                }
            } else {
                g.text(
                    sb + 2,
                    layout.rows - 3,
                    "e - Show extended description",
                    COL_LIGHT_GREEN,
                    COL_BG,
                );
                let fs_col = if look_fast_scroll {
                    COL_LIGHT_GREEN
                } else {
                    COL_GREEN
                };
                g.text(sb + 2, layout.rows - 2, "f - Toggle fast scroll", fs_col, COL_BG);
            }
        }
    }

    /// The extended description (Lane P5): CDDA's
    /// full-screen tabbed text page — no border, the tab
    /// bar on row 0 (the selected tab hilite-filled), the
    /// selected tab's text from row 1, folded at the full
    /// grid width, `--` entries drawn as rules. The frame
    /// is opaque (COL_BG everywhere): the window covers
    /// the whole terminal upstream, so no terrain rect.
    fn render_extended_desc(&mut self, view: &UiView, layout: &Layout) {
        let lines = self.desc_display_lines(view);
        let scroll = self.desc_scroll;
        let active = self.desc_tab;
        let modern = self.modern_remaining();
        let g = &mut self.grid;
        g.clear(COL_CLEAR);
        g.fill_bg(0, 0, layout.cols, layout.rows, COL_BG);
        if modern {
            // Slice 6: title + plain clickable tab names
            // (no key letters), text below.
            g.text_bold(2, 0, "Extended description (Modern)", COL_ACCENT, COL_BG);
            for (tab, start, _end) in desc_tab_spans_modern() {
                let (fg, bg) = if tab == active {
                    (COL_BG, COL_ACCENT)
                } else {
                    (COL_FG, COL_BG)
                };
                g.text(start, 1, tab.name(), fg, bg);
            }
            let page = layout.rows.saturating_sub(3).max(1);
            for (i, line) in lines.iter().skip(scroll).take(page).enumerate() {
                g.text(2, 2 + i, line, COL_LIGHT_GRAY, COL_BG);
            }
            if layout.rows >= 1 {
                g.text(2, layout.rows - 1, "Esc: back to look", COL_DIM, COL_BG);
            }
            return;
        }
        let page = layout.rows.saturating_sub(1).max(1);
        // Tab bar.
        for (tab, start, _end) in desc_tab_spans() {
            let (fg, bg) = if tab == active {
                (COL_BG, COL_ACCENT)
            } else {
                (COL_FG, COL_BG)
            };
            g.text(start, 0, tab.title(), fg, bg);
        }
        // Text, scrolled by desc_scroll display lines.
        for (i, line) in lines.iter().skip(scroll).take(page).enumerate() {
            g.text(0, 1 + i, line, COL_LIGHT_GRAY, COL_BG);
        }
    }

    /// The selected tab's sub-menu items (Lane P6):
    /// main_menu.cpp's per-tab lists. Load and World list
    /// the sim's one scene as its one world, in CDDA's
    /// "Name (savecount)" shape; the World tab leads with
    /// "Create World", as upstream's does.
    pub fn menu_sub_items(&self, view: &UiView) -> Vec<String> {
        match self.cursor {
            TAB_NEW_GAME => NEW_GAME_ITEMS.iter().map(|s| s.to_string()).collect(),
            TAB_LOAD => vec![format!("{} (1)", view.scene_name)],
            TAB_WORLD => vec![
                "Create World".to_string(),
                format!("{} (1)", view.scene_name),
            ],
            TAB_SETTINGS => SETTINGS_ITEMS.iter().map(|s| s.to_string()).collect(),
            _ => Vec::new(),
        }
    }

    /// Switch the menu tab (hotkey / arrow / click): the
    /// sub-menu cursor and text scroll reset, as upstream's
    /// tab switch resets sel2 / sel_line.
    fn menu_goto_tab(&mut self, idx: usize) -> bool {
        if idx == self.cursor || idx >= MENU_TABS.len() {
            return false;
        }
        self.cursor = idx;
        self.sub_cursor = 0;
        self.menu_scroll = 0;
        true
    }

    /// Up/Down (and page keys) in the main menu: scroll the
    /// MOTD / Credits text pane, or move the sub-menu
    /// cursor (wrapping, as upstream's sel2 does).
    fn menu_scroll_or_sub(&mut self, delta: i32, view: &UiView) -> bool {
        match self.cursor {
            TAB_MOTD | TAB_CREDITS => {
                let text = if self.cursor == TAB_MOTD {
                    view.motd.as_deref()
                } else {
                    view.credits.as_deref()
                };
                let Some(text) = text else {
                    return false;
                };
                let base = if self.cursor == TAB_MOTD {
                    COL_LIGHT_RED
                } else {
                    COL_LIGHT_GRAY
                };
                let total = fold_cells(&tagged_cells(text, base), 78).len();
                let max = total.saturating_sub(22);
                let next = (self.menu_scroll as i32 + delta).clamp(0, max as i32) as usize;
                if next == self.menu_scroll {
                    return false;
                }
                self.menu_scroll = next;
                true
            }
            _ => {
                let len = self.menu_sub_items(view).len();
                if len == 0 {
                    return false;
                }
                let next = (self.sub_cursor as i32 + delta).rem_euclid(len as i32) as usize;
                if next == self.sub_cursor {
                    return false;
                }
                self.sub_cursor = next;
                true
            }
        }
    }

    /// MainMenu keys (Lane P6): Left/Right (and Tab) cycle
    /// the tabs with wrap — main_menu.cpp maps LEFT/RIGHT
    /// and PREV_TAB/NEXT_TAB alike; each tab's hotkey char
    /// selects it directly (`?` is Help's third hotkey);
    /// Up/Down scroll the text panes or move the sub-menu
    /// cursor. Enter and Esc do nothing: the entries are
    /// display-only in the sim (map M2, by design), and
    /// there is no game behind the entry screen for Esc to
    /// back into.
    fn apply_menu_key(&mut self, key_code: i32, view: &UiView) -> bool {
        match key_code {
            k if k == KEY_LEFT => {
                let n = MENU_TABS.len();
                return self.menu_goto_tab((self.cursor + n - 1) % n);
            }
            k if k == KEY_RIGHT || k == KEY_TAB => {
                return self.menu_goto_tab((self.cursor + 1) % MENU_TABS.len());
            }
            k if k == KEY_UP => return self.menu_scroll_or_sub(-1, view),
            k if k == KEY_DOWN => return self.menu_scroll_or_sub(1, view),
            k if k == KEY_ENTER => {
                // Slice 1: Enter on the Settings tab's
                // Options entry opens the Options screen
                // (Main Menu > Settings > Options >
                // Interface). Every other entry stays
                // display-only (map M2, by design).
                if self.cursor == TAB_SETTINGS && self.sub_cursor == 0 {
                    self.open(UiState::Options, None);
                    return true;
                }
                // Slice 8: Settings > Autopickup /
                // Safemode / Colors open the managers
                // (main_menu.cpp indices 2/3/4) with
                // origin-tracked return; the world
                // snapshots via mgr_open_pending.
                if self.cursor == TAB_SETTINGS {
                    let kind = match self.sub_cursor {
                        2 => Some(ManagerKind::AutoPickup),
                        3 => Some(ManagerKind::Safemode),
                        4 => Some(ManagerKind::Colors),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        let row = self.sub_cursor;
                        self.open_manager(kind, OptionsOrigin::MainMenu, row);
                        self.mgr_open_pending = Some(kind);
                        return true;
                    }
                }
                return false;
            }
            k if k == KEY_PAGE_UP => return self.menu_scroll_or_sub(-22, view),
            k if k == KEY_PAGE_DOWN => return self.menu_scroll_or_sub(22, view),
            _ => {}
        }
        if let Some(ch) = char::from_u32(key_code as u32) {
            let lc = ch.to_ascii_lowercase();
            if lc == '?' {
                return self.menu_goto_tab(TAB_HELP);
            }
            for (i, (_, hot)) in MENU_TABS.iter().enumerate() {
                if lc == *hot {
                    return self.menu_goto_tab(i);
                }
            }
        }
        false
    }

    /// MainMenu clicks (Lane P6): a click on a tab selects
    /// it (upstream's tab button map); a click on a
    /// sub-menu row moves the sub-menu cursor. Clicks never
    /// activate an entry (display-only, map M2).
    fn apply_menu_click(&mut self, x: i32, y: i32, view: &UiView) -> bool {
        let layout = self.layout();
        if self.modern_remaining() {
            let cx = (x.max(0) as usize) / (layout.cell_w as usize).max(1);
            let cy = (y.max(0) as usize) / (layout.cell_h as usize).max(1);
            if cy == 5 {
                for (i, &(tx, tw)) in Self::modern_menu_tab_spans(&layout).iter().enumerate() {
                    if cx >= tx && cx < tx + tw {
                        return self.menu_goto_tab(i);
                    }
                }
                return false;
            }
            let items = self.menu_sub_items(view);
            if cy >= 7 && cy < 7 + items.len() {
                let idx = cy - 7;
                let changed = idx != self.sub_cursor;
                self.sub_cursor = idx;
                // Mouse-first: clicking Settings > Options
                // opens it (Enter's path); other entries
                // stay display-only, as Classic.
                if self.cursor == TAB_SETTINGS && idx == 0 {
                    self.open(UiState::Options, None);
                    return true;
                }
                if self.cursor == TAB_SETTINGS {
                    let kind = match idx {
                        2 => Some(ManagerKind::AutoPickup),
                        3 => Some(ManagerKind::Safemode),
                        4 => Some(ManagerKind::Colors),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        self.open_manager(kind, OptionsOrigin::MainMenu, idx);
                        self.mgr_open_pending = Some(kind);
                        return true;
                    }
                }
                return changed;
            }
            return false;
        }
        let geom = menu_geom(&layout);
        let cx = (x.max(0) as usize) / (layout.cell_w as usize).max(1);
        let cy = (y.max(0) as usize) / (layout.cell_h as usize).max(1);
        if cy == geom.tab_row {
            for (i, &(tx, tw)) in geom.tabs.iter().enumerate() {
                if cx >= tx && cx < tx + tw {
                    return self.menu_goto_tab(i);
                }
            }
            return false;
        }
        let items = self.menu_sub_items(view);
        if !items.is_empty() {
            let (bx, by, bw, bh) = menu_sub_box(&geom, self.cursor, &items);
            if cx > bx && cx + 1 < bx + bw && cy > by && cy + 1 < by + bh {
                let idx = cy - by - 1;
                if idx < items.len() && idx != self.sub_cursor {
                    self.sub_cursor = idx;
                    return true;
                }
            }
        }
        false
    }

    /// Options screen rows (slice 1; video rows slice 2;
    /// keep/revert rows slice 4): the selectable rows'
    /// grid rows — the two style radios, the three
    /// per-menu override rows (Inventory / Crafting /
    /// Character), the Video section's Window mode /
    /// Resolution rows (heading on row 18), then the
    /// Keep / Revert rows (prompt on row 21) that exist
    /// only while a confirm is pending. Shared by the
    /// renderer, the key handler's cursor math, and the
    /// click hit-test, so the three can never disagree
    /// about which row is which. The cursor indexes the
    /// live prefix (`options_row_count`).
    const OPTIONS_SELECT_ROWS: [usize; 9] = [5, 8, 14, 15, 16, 19, 20, 22, 23];

    /// How many Options rows are live right now: 7, or 9
    /// while a keep/revert confirm is pending (slice 4).
    fn options_row_count(&self) -> usize {
        if self.video.as_ref().is_some_and(|v| v.pending_confirm) {
            9
        } else {
            7
        }
    }

    /// Options keys (slice 1; video rows slice 2;
    /// keep/revert slice 4): Up/Down (or j/k) move
    /// between the two style radios, the three per-menu
    /// override rows, the two Video rows and — while a
    /// confirm is pending — the Keep/Revert rows; Enter
    /// selects a radio, cycles an override/Video row
    /// forward (Left cycles it back, Right forward), or
    /// answers Keep/Revert; the radios also answer
    /// Left/Right directly (Left = Classic, Right =
    /// Modern). No new bindings (keyboard parity). Esc /
    /// `q` return to the MainMenu Settings tab — while a
    /// confirm is pending that neither keeps nor reverts:
    /// the engine countdown runs regardless of screen,
    /// and the rows are there on return. Pure UI — no
    /// turn; the style flips the moment it is selected,
    /// a video pick applies on the engine's echo.
    fn apply_options_key(&mut self, key_code: i32) -> bool {
        match key_code {
            k if k == KEY_ESCAPE => return self.options_back(),
            k if k == KEY_UP => return self.options_move(-1),
            k if k == KEY_DOWN => return self.options_move(1),
            k if k == KEY_LEFT => return self.options_set_left(),
            k if k == KEY_RIGHT => return self.options_set_right(),
            k if k == KEY_ENTER => return self.options_activate(),
            _ => {}
        }
        let Some(ch) = char::from_u32(key_code as u32) else {
            return false;
        };
        // CDDA OPTIONS: QUIT is Esc/q (Space is QUIT there
        // too, so it must not activate). Slice 1's invented
        // `t` back, `w` up, Space activate removed
        // 2026-12-09 (keyboard = CDDA only).
        match ch {
            'q' => self.options_back(),
            'k' => self.options_move(-1),
            'j' => self.options_move(1),
            _ => false,
        }
    }

    /// Leave Options for the MainMenu Settings tab, with
    /// the sub-menu cursor back on the Options entry it
    /// came from (the `open` reset would land on MOTD).
    fn options_back(&mut self) -> bool {
        match self.options_origin {
            OptionsOrigin::Gameplay => {
                self.state = UiState::Gameplay;
            }
            OptionsOrigin::MainMenu => {
                self.state = UiState::MainMenu;
                self.cursor = TAB_SETTINGS;
                self.sub_cursor = 0;
            }
        }
        true
    }

    /// Move the Options cursor, wrapping (like the main
    /// menu's sub-menu cursor).
    fn options_move(&mut self, delta: i32) -> bool {
        let n = self.options_row_count() as i32;
        self.cursor = (self.cursor as i32 + delta).rem_euclid(n) as usize;
        true
    }

    /// The override row under the cursor, if the cursor
    /// is on one (rows 2..5 are Inventory / Crafting /
    /// Character, in `MenuId::ALL` order).
    fn options_override_menu(&self) -> Option<MenuId> {
        match self.cursor {
            2 => Some(MenuId::Inventory),
            3 => Some(MenuId::Crafting),
            4 => Some(MenuId::Character),
            _ => None,
        }
    }

    /// Cycle a per-menu override: Default -> Modern ->
    /// Classic -> Default (forward), reversed backward.
    fn options_cycle_override(&mut self, menu: MenuId, forward: bool) -> bool {
        let next = match (self.menu_override(menu), forward) {
            (None, true) => Some(MenuStyle::Modern),
            (Some(MenuStyle::Modern), true) => Some(MenuStyle::Classic),
            (Some(MenuStyle::Classic), true) => None,
            (None, false) => Some(MenuStyle::Classic),
            (Some(MenuStyle::Classic), false) => Some(MenuStyle::Modern),
            (Some(MenuStyle::Modern), false) => None,
        };
        self.set_menu_override(menu, next);
        true
    }

    /// Cycle a Video row (slice 2): queue the pick as a
    /// `VideoSettingsRequest` for the next publish. The
    /// holder is NOT touched — the row keeps showing the
    /// confirmed value until the engine's echo lands
    /// (plan §2.1). Returns false (no request, no change)
    /// when the row is disabled: no echo yet, or the
    /// resolution row in Borderless (D2: borderless has
    /// no resolution of its own). The cursor can still
    /// land on a disabled row; it just cannot cycle it.
    fn options_cycle_video(&mut self, forward: bool) -> bool {
        let Some(video) = &self.video else {
            return false;
        };
        let request = match self.cursor {
            5 => video.request(video.cycled_mode(forward), video.resolution),
            6 => {
                if video.mode == WindowMode::Borderless {
                    return false;
                }
                video.request(video.mode, video.cycled_resolution(forward))
            }
            _ => return false,
        };
        self.pending_video_request = Some(request);
        true
    }

    /// Answer the pending keep/revert confirm (slice 4):
    /// queue the Keep/Revert request for the next publish.
    /// The holder is NOT touched — the rows stay until the
    /// engine's echo says the confirm resolved (kept,
    /// reverted, or timed out). Enter, Left, Right and
    /// click all answer the row under the cursor (the
    /// override rows' shape); no new bindings.
    fn options_answer_confirm(&mut self) -> bool {
        let Some(video) = &self.video else {
            return false;
        };
        if !video.pending_confirm {
            return false;
        }
        let kind = match self.cursor {
            7 => VideoRequestKind::Keep,
            8 => VideoRequestKind::Revert,
            _ => return false,
        };
        self.pending_video_request = Some(video.confirm_request(kind));
        true
    }

    /// Enter on the cursor row: select the radio's style,
    /// cycle the override row forward, cycle a Video row
    /// forward (the override rows' shape), or answer
    /// Keep/Revert while a confirm is pending.
    fn options_activate(&mut self) -> bool {
        if let Some(menu) = self.options_override_menu() {
            return self.options_cycle_override(menu, true);
        }
        if self.cursor >= 7 {
            return self.options_answer_confirm();
        }
        if self.cursor >= 5 {
            return self.options_cycle_video(true);
        }
        let style = if self.cursor == 0 {
            MenuStyle::Modern
        } else {
            MenuStyle::Classic
        };
        if style == self.menu_style {
            return false;
        }
        self.set_menu_style(style);
        true
    }

    /// Left on the cursor row: Classic for a radio, cycle
    /// back for an override or Video row.
    fn options_set_left(&mut self) -> bool {
        if let Some(menu) = self.options_override_menu() {
            return self.options_cycle_override(menu, false);
        }
        if self.cursor >= 7 {
            return self.options_answer_confirm();
        }
        if self.cursor >= 5 {
            return self.options_cycle_video(false);
        }
        if self.menu_style == MenuStyle::Classic {
            return false;
        }
        self.set_menu_style(MenuStyle::Classic);
        true
    }

    /// Right on the cursor row: Modern for a radio, cycle
    /// forward for an override or Video row.
    fn options_set_right(&mut self) -> bool {
        if let Some(menu) = self.options_override_menu() {
            return self.options_cycle_override(menu, true);
        }
        if self.cursor >= 7 {
            return self.options_answer_confirm();
        }
        if self.cursor >= 5 {
            return self.options_cycle_video(true);
        }
        if self.menu_style == MenuStyle::Modern {
            return false;
        }
        self.set_menu_style(MenuStyle::Modern);
        true
    }

    /// Options clicks (slice 1; video rows slice 2): a
    /// click on a radio row selects that style; a click
    /// on an override or Video row cycles it forward. A
    /// click that only moves the cursor still counts as
    /// a change (the highlight moves), so it returns
    /// true.
    fn apply_options_click(&mut self, x: i32, y: i32) -> bool {
        let layout = self.layout();
        let col = (x.max(0) as usize) / layout.cell_w.max(1) as usize;
        let row = (y.max(0) as usize) / layout.cell_h.max(1) as usize;
        if col < 2 || col >= layout.cols.saturating_sub(2) {
            return false;
        }
        // Only the live prefix: Keep/Revert grid rows are
        // inert while no confirm is pending (slice 4).
        let Some(idx) = Self::OPTIONS_SELECT_ROWS[..self.options_row_count()]
            .iter()
            .position(|&r| r == row)
        else {
            return false;
        };
        let moved = idx != self.cursor;
        self.cursor = idx;
        moved || self.options_activate()
    }

    /// Modern main-menu tab spans (grid mirror): labels
    /// spread across the width from col 2, no hotkey
    /// highlighting (mouse-first).
    fn modern_menu_tab_spans(layout: &Layout) -> Vec<(usize, usize)> {
        let total: usize = MENU_TABS.iter().map(|(l, _)| l.chars().count() + 2).sum();
        let gap = layout.cols.saturating_sub(total) / (MENU_TABS.len() + 1);
        let mut col = gap.max(1);
        let mut spans = Vec::new();
        for (label, _) in MENU_TABS {
            let w = label.chars().count() + 2;
            spans.push((col, w));
            col += w + gap;
        }
        spans
    }

    /// MainMenu Modern mirror (slice 6): same tabs, same
    /// sub-items, same text panes, same display-only
    /// entries — Settings > Options still reaches the
    /// Options screen (click or Enter). Classic untouched.
    fn render_menu_modern(&mut self, view: &UiView, layout: &Layout) {
        let items = self.menu_sub_items(view);
        let spans = Self::modern_menu_tab_spans(layout);
        let cursor = self.cursor;
        let sub = self.sub_cursor;
        let scroll = self.menu_scroll;
        let g = &mut self.grid;
        g.clear(COL_BG);
        let title = "Cataclysm: Dark Days Ahead (Modern)";
        let tx = layout.cols.saturating_sub(title.len()) / 2;
        g.text_bold(tx, 2, title, COL_LIGHT_CYAN, COL_BG);
        let vx = layout.cols.saturating_sub(MENU_VERSION.len()) / 2;
        g.text(vx, 3, MENU_VERSION, COL_LIGHT_BLUE, COL_BG);
        for (i, ((label, _), &(x, w))) in MENU_TABS.iter().zip(spans.iter()).enumerate() {
            let selected = i == cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(x, 5, w, 1, COL_HILITE_BG);
            }
            let fg = if selected { COL_ACCENT } else { COL_FG };
            g.text(x + 1, 5, label, fg, bg);
        }
        match cursor {
            TAB_MOTD | TAB_CREDITS => {
                let text = if cursor == TAB_MOTD { view.motd.as_deref() } else { view.credits.as_deref() };
                let base = if cursor == TAB_MOTD { COL_LIGHT_RED } else { COL_LIGHT_GRAY };
                match text {
                    None => { g.text(4, 7, "(not imported in this defs build)", COL_DIM, COL_BG); }
                    Some(text) => {
                        let w = layout.cols.saturating_sub(8).clamp(20, 100);
                        let folded = fold_cells(&tagged_cells(text, base), w);
                        let page = layout.rows.saturating_sub(10).max(1);
                        for (i, line) in folded.iter().skip(scroll).take(page).enumerate() {
                            draw_cells(g, 4, 7 + i, line, COL_BG);
                        }
                    }
                }
            }
            _ => {
                let x = (layout.cols / 2).saturating_sub(16).min(layout.cols.saturating_sub(20));
                for (i, item) in items.iter().enumerate() {
                    let y = 7 + i;
                    if y + 2 >= layout.rows { break; }
                    let selected = i == sub;
                    let bg = if selected { COL_HILITE_BG } else { COL_BG };
                    if selected {
                        g.fill_bg(x, y, 36.min(layout.cols.saturating_sub(x)), 1, COL_HILITE_BG);
                    }
                    let fg = if selected { COL_ACCENT } else { COL_FG };
                    g.text(x + 2, y, item, fg, bg);
                }
                if cursor == TAB_NEW_GAME {
                    let hint = NEW_GAME_HINTS[sub.min(NEW_GAME_HINTS.len() - 1)];
                    g.text(4, layout.rows.saturating_sub(3), hint, COL_YELLOW, COL_BG);
                }
            }
        }
        if let Some(tip) = &view.tip {
            let line = format!("Tip of the day: {tip}");
            let tx = layout.cols.saturating_sub(line.chars().count()) / 2;
            if layout.rows >= 2 {
                g.text(tx, layout.rows - 2, &line, COL_LIGHT_CYAN, COL_BG);
            }
        }
    }

    /// The main menu (Lane P6): CDDA 0.I-1's opening screen
    /// (main_menu.cpp print_menu) at the sim's grid size —
    /// the ASCII title art from the defs meta (data-driven:
    /// `data/title/en.title`), the version line, the
    /// selected tab's pane (MOTD / Credits text box, or the
    /// sub-menu box floating above the tab bar), the rule
    /// above the 9-tab bar, the bugs line (or the New Game
    /// hint), and the tip of the day. Entries remain
    /// display-only (map M2/M6, by design).
    fn render_menu(&mut self, view: &UiView, layout: &Layout) {
        if self.modern_remaining() {
            return self.render_menu_modern(view, layout);
        }
        let geom = menu_geom(layout);
        {
            let g = &mut self.grid;
            g.clear(COL_BG);
            // Title art: drawn from the window's top row at
            // the centred 80-wide offset, colour tags
            // interpreted. Fallback when the defs predate
            // the import: CDDA's own alt text for a missing
            // title file.
            let title_rows = if view.title_art.is_empty() {
                let line = "Cataclysm: Dark Days Ahead";
                let tx = geom.win_x + geom.win_w.saturating_sub(line.len()) / 2;
                g.text(tx, geom.win_y, line, COL_LIGHT_CYAN, COL_BG);
                1
            } else {
                let tx = geom.win_x + geom.win_w.saturating_sub(80) / 2;
                for (i, line) in view.title_art.iter().enumerate() {
                    let cells = tagged_cells(line, COL_WHITE);
                    draw_cells(g, tx, geom.win_y + i, &cells, COL_BG);
                }
                view.title_art.len()
            };
            // Version line: one blank row under the art,
            // centred in the window, light blue.
            let version_row = geom.win_y + title_rows + 1;
            let vx = geom.win_x + geom.win_w.saturating_sub(MENU_VERSION.len()) / 2;
            g.text(vx, version_row, MENU_VERSION, COL_LIGHT_BLUE, COL_BG);
        }
        // Tab content.
        match self.cursor {
            TAB_MOTD => self.render_menu_text_pane(
                &geom,
                "MOTD",
                view.motd.as_deref(),
                COL_LIGHT_RED,
            ),
            TAB_CREDITS => self.render_menu_text_pane(
                &geom,
                "Credits",
                view.credits.as_deref(),
                COL_LIGHT_GRAY,
            ),
            _ => {
                let items = self.menu_sub_items(view);
                if !items.is_empty() {
                    self.render_menu_sub_box(&geom, &items);
                }
            }
        }
        let g = &mut self.grid;
        // The rule above the tab bar.
        for x in geom.win_x..geom.win_x + geom.win_w {
            g.put(x, geom.line_row, '─', COL_DIM, COL_BG);
        }
        // Tab bar: [Label] with the hotkey letter in yellow;
        // the selected tab is hilite-filled.
        for (i, (label, hot)) in MENU_TABS.iter().enumerate() {
            let (tx, tw) = geom.tabs[i];
            let selected = i == self.cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(tx, geom.tab_row, tw, 1, COL_HILITE_BG);
            }
            g.put(tx, geom.tab_row, '[', COL_FG, bg);
            let hot_idx = label
                .chars()
                .position(|c| c.to_ascii_lowercase() == *hot);
            for (j, c) in label.chars().enumerate() {
                let fg = if Some(j) == hot_idx {
                    COL_YELLOW
                } else {
                    COL_FG
                };
                g.put(tx + 1 + j, geom.tab_row, c, fg, bg);
            }
            g.put(tx + tw - 1, geom.tab_row, ']', COL_FG, bg);
        }
        // Bugs line, or the selected New Game item's hint
        // in yellow (print_menu's swap).
        let (line, color) = if self.cursor == TAB_NEW_GAME {
            (
                NEW_GAME_HINTS[self.sub_cursor.min(NEW_GAME_HINTS.len() - 1)],
                COL_YELLOW,
            )
        } else {
            (
                "Bugs? Suggestions? Use links in MOTD to report them.",
                COL_LIGHT_RED,
            )
        };
        let bx = geom.win_x + geom.win_w.saturating_sub(line.len()) / 2;
        g.text(bx, geom.bugs_row, line, color, COL_BG);
        // Tip of the day, light cyan, centred.
        if let Some(tip) = &view.tip {
            let line = format!("Tip of the day: {tip}");
            let tx = geom.win_x + geom.win_w.saturating_sub(line.len()) / 2;
            g.text(tx, geom.tip_row, &line, COL_LIGHT_CYAN, COL_BG);
        }
    }

    /// The MOTD / Credits text pane (display_text): an
    /// 80x24 bordered box, horizontally centred on the
    /// grid, its top at the menu window's top; the title
    /// rides the top border; the text folds at 78 with its
    /// colour tags interpreted, scrolled by `menu_scroll`.
    fn render_menu_text_pane(
        &mut self,
        geom: &MenuGeom,
        title: &str,
        text: Option<&str>,
        base: [u8; 4],
    ) {
        let layout = self.layout();
        let pw = 80.min(layout.cols);
        let ph = 24.min(layout.rows);
        let px = (layout.cols - pw) / 2;
        let py = geom.win_y;
        let g = &mut self.grid;
        for y in py..py + ph {
            for x in px..px + pw {
                g.put(x, y, ' ', COL_BG, COL_BG);
            }
        }
        g.border(px, py, pw, ph, COL_DIM, COL_BG);
        g.text_bold(px + 2, py, title, COL_FG, COL_BG);
        let Some(text) = text else {
            g.text(px + 2, py + 2, "(not imported in this defs build)", COL_DIM, COL_BG);
            return;
        };
        let folded = fold_cells(&tagged_cells(text, base), pw - 2);
        let start = self.menu_scroll.min(folded.len());
        for (i, line) in folded[start..].iter().enumerate() {
            if i + 1 >= ph - 1 {
                break;
            }
            draw_cells(g, px + 1, py + 1 + i, line, COL_BG);
        }
    }

    /// The sub-menu box (print_menu's sub_opts): a bordered
    /// box floating above the tab bar at the selected tab's
    /// left edge, sized to its items; the cursor row is
    /// hilite-filled. Item colour follows upstream: yellow
    /// for New Game / Settings / "Create World", white for
    /// world entries.
    fn render_menu_sub_box(&mut self, geom: &MenuGeom, items: &[String]) {
        let (bx, by, bw, bh) = menu_sub_box(geom, self.cursor, items);
        let g = &mut self.grid;
        for y in by..by + bh {
            for x in bx..bx + bw {
                g.put(x, y, ' ', COL_BG, COL_BG);
            }
        }
        g.border(bx, by, bw, bh, COL_DIM, COL_BG);
        for (i, item) in items.iter().enumerate() {
            let y = by + 1 + i;
            let selected = i == self.sub_cursor;
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            if selected {
                g.fill_bg(bx + 1, y, bw - 2, 1, COL_HILITE_BG);
            }
            let fg = match self.cursor {
                TAB_NEW_GAME | TAB_SETTINGS => COL_YELLOW,
                TAB_WORLD if i == 0 => COL_YELLOW,
                _ => COL_WHITE,
            };
            g.text(bx + 2, y, item, fg, bg);
        }
    }

    /// The Options screen (slice 1, mockup 05): Main Menu
    /// > Settings > Options > Interface. A full-frame
    /// panel — title, the "Menu style" radio pair (with
    /// the mockup's one-line description under each), the
    /// "Applies immediately" note, and the per-menu
    /// override rows (one per `MenuId`, showing the
    /// effective style, tagged "(default)" while no
    /// override is set). The cursor row is hilite-filled,
    /// like the main menu's sub-menu box. The screen is
    /// style-neutral — it is new, with no Classic version
    /// (MNU-04 is a new capability, not a Classic one) —
    /// so it renders identically in both styles, which is
    /// what lets a Classic user reach the switch at all.
    /// The mockup's "Default for new players: Modern"
    /// line is NOT rendered: D4 is still Joey's to call,
    /// and the default stays Classic until he calls it.
    fn render_options(&mut self, _view: &UiView, layout: &Layout) {
        let rows = layout.rows;
        let cols = layout.cols;
        // Row text is computed before the grid borrow:
        // the radio marks and override lines read the
        // style state, which the grid borrow would block.
        let cursor = self.cursor;
        let global = self.menu_style;
        let mark = |style: MenuStyle| if global == style { "(*)" } else { "( )" };
        let modern_line = format!(
            "{} Modern  -  search, tabs, preview, command palette",
            mark(MenuStyle::Modern)
        );
        let classic_line = format!(
            "{} Classic  -  menus exactly as in CDDA 0.I-1",
            mark(MenuStyle::Classic)
        );
        let override_lines: Vec<String> = MenuId::ALL
            .iter()
            .map(|menu| match self.menu_override(*menu) {
                Some(style) => format!("{}: {}", menu.name(), style.name()),
                None => format!("{}: Default ({})", menu.name(), global.name()),
            })
            .collect();
        // Video rows (slice 2): same texts as the MenuView
        // rows. Disabled rows (no echo yet; resolution in
        // Borderless) render dim.
        let video_lines: Vec<String> = self
            .video_row_texts()
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        let video_disabled = [
            self.video.is_none(),
            self.video
                .as_ref()
                .is_none_or(|v| v.mode == WindowMode::Borderless),
        ];
        // Keep/revert confirm (slice 4): prompt line on
        // row 21, Keep/Revert rows below it, only while
        // the echo says a confirm is pending.
        let confirm_line = self.video.as_ref().and_then(|v| v.confirm_text());
        let row_count = self.options_row_count();
        let g = &mut self.grid;
        g.clear(COL_BG);
        let lx = 2usize;
        let put = |g: &mut CellGrid, y: usize, text: &str, fg: [u8; 4]| {
            if y < rows {
                g.text(lx, y, text, fg, COL_BG);
            }
        };
        // The title is bold like the other full-frame
        // screens' titles.
        if rows > 1 {
            g.text_bold(lx, 1, "Options / Interface", COL_ACCENT, COL_BG);
        }
        if rows > 3 {
            g.text_bold(lx, 3, "Menu style", COL_FG, COL_BG);
        }
        // Selectable rows (see OPTIONS_SELECT_ROWS): the
        // cursor row is hilite-filled before its text.
        for (i, &y) in Self::OPTIONS_SELECT_ROWS[..row_count].iter().enumerate() {
            if y >= rows {
                continue;
            }
            let selected = i == cursor;
            if selected {
                g.fill_bg(lx, y, cols.saturating_sub(lx + 2), 1, COL_HILITE_BG);
            }
            let bg = if selected { COL_HILITE_BG } else { COL_BG };
            match i {
                0 => g.text(lx, y, &modern_line, COL_FG, bg),
                1 => g.text(lx, y, &classic_line, COL_FG, bg),
                2..=4 => g.text(lx + 2, y, &override_lines[i - 2], COL_FG, bg),
                5..=6 => {
                    let fg = if video_disabled[i - 5] { COL_DIM } else { COL_FG };
                    g.text(lx + 2, y, &video_lines[i - 5], fg, bg)
                }
                7 => g.text(lx + 2, y, "Keep", COL_FG, bg),
                _ => g.text(lx + 2, y, "Revert", COL_FG, bg),
            };
        }
        if let Some(line) = &confirm_line {
            put(g, 21, line, COL_ACCENT);
        }
        put(g, 6, "Same actions as Classic. Nothing removed.", COL_DIM);
        put(
            g,
            9,
            "Parity layout, hotkeys and footers unchanged.",
            COL_DIM,
        );
        put(g, 11, "Applies immediately. No restart.", COL_FG);
        if rows > 13 {
            g.text_bold(lx, 13, "Per-menu override:", COL_FG, COL_BG);
        }
        if rows > 18 {
            g.text_bold(lx, 18, "Video", COL_FG, COL_BG);
        }
        if rows >= 1 && cols >= 4 {
            g.text(
                1,
                rows - 1,
                "j/k move   Enter: select   t: Settings   Esc: back",
                COL_DIM,
                COL_BG,
            );
        }
    }
}

/// Main-menu geometry (Lane P6), shared by the renderer
/// and the click hit-test: main_menu.cpp's init_windows /
/// print_menu at the sim's grid size. The window is
/// FULL_SCREEN (80x24) grown by half the surplus in each
/// axis (less a cell), centred; the tab bar sits 3 rows
/// above the window's bottom, spread by print_menu's
/// spacing arithmetic.
struct MenuGeom {
    win_x: usize,
    win_y: usize,
    win_w: usize,
    /// (first column, width incl. brackets) per tab.
    tabs: Vec<(usize, usize)>,
    tab_row: usize,
    line_row: usize,
    bugs_row: usize,
    tip_row: usize,
}

fn menu_geom(layout: &Layout) -> MenuGeom {
    let extra_w = ((layout.cols as i32 - 80) / 2 - 1).max(0) as usize;
    let extra_h = ((layout.rows as i32 - 24) / 2 - 1).max(0) as usize;
    let win_w = (80 + extra_w).min(layout.cols);
    let win_h = (24 + extra_h).min(layout.rows);
    let win_x = (layout.cols - win_w) / 2;
    let win_y = (layout.rows - win_h) / 2;
    // print_menu's tab spread: menu_length counts each
    // label plus its brackets and hotkey column; the free
    // space divides into (tabs + 1) spacings, the remainder
    // centred.
    let menu_length: usize = MENU_TABS
        .iter()
        .map(|(label, _)| label.chars().count() + 3)
        .sum();
    let free = win_w.saturating_sub(menu_length);
    let spacing = free / (MENU_TABS.len() + 1);
    let adj = free.saturating_sub(spacing * (MENU_TABS.len() + 1)) / 2;
    let mut x = win_x + adj + spacing;
    let mut tabs = Vec::new();
    for (label, _) in MENU_TABS {
        let w = label.chars().count() + 2;
        tabs.push((x, w));
        x += w + spacing;
    }
    let tab_row = win_y + win_h - 3;
    MenuGeom {
        win_x,
        win_y,
        win_w,
        tabs,
        tab_row,
        line_row: tab_row - 1,
        bugs_row: tab_row + 1,
        tip_row: tab_row + 2,
    }
}

/// A tab's sub-menu box: (x, y, w, h) — at the tab's left
/// edge, its bottom edge two rows above the tab row,
/// sized to the widest item plus padding (print_menu's
/// sub-window placement).
fn menu_sub_box(
    geom: &MenuGeom,
    tab: usize,
    items: &[String],
) -> (usize, usize, usize, usize) {
    let w = items
        .iter()
        .map(|s| s.chars().count())
        .max()
        .unwrap_or(0)
        + 4;
    let h = items.len() + 2;
    let x = geom.tabs[tab].0;
    let bottom = geom.tab_row - 2;
    (x, bottom + 1 - h, w, h)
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
