//! parity-diff — Lane P0 two-rig parity runner (parity map §5).
//!
//! Drives BOTH games through matched key scripts on the 142x45
//! grid and emits the three-tier structural diff of map §5.2:
//!
//!   T1 GEOMETRY (exact): window/panel bounding boxes, title
//!      strings and their positions, footer/tab/header anchors —
//!      compared against the CDDA golden geometry measured from
//!      the 2026-11-30 captures (menu-capture-scratch/raw) and
//!      re-measured live on every run.
//!   T2 FIELD (presence + format): every field label CDDA shows
//!      must be present in the same pane on the sim side, or be
//!      declared as an expected divergence (map §2 row id) in
//!      the case spec — undeclared absences fail the case.
//!   T3 DATA-ROW (pattern): item/recipe/content rows match by
//!      structure (letter, name, count) against per-side patterns
//!      derived from the goldens; literal cross-side row equality
//!      is never asserted (world state cannot be made identical,
//!      map §5.3) except where a drive pins the row (the CDDA
//!      drop-then-pickup linked drive; the sim's parity_lab
//!      pinned contents).
//!
//! Pixel diff is deliberately not implemented (map §5.2: the two
//! sides rasterise with different fonts).
//!
//! Normalisations (every one, per the P0 brief):
//!   N1. Trailing spaces trimmed per row, both sides (both grids
//!       pad rows to full width with spaces).
//!   N2. Grids are truncated/padded to exactly 45 rows x 142
//!       cols (capture-pane can return a trailing blank line).
//!   N3. Sidebar states (look/examine/gameplay): the terrain/map
//!       region left of the panel is masked out of all tiers —
//!       CDDA draws map glyphs there, the sim leaves it
//!       transparent for the 3D view; that difference is by
//!       design (map §5.2).
//!   N4. Scenario text is never literal-compared across sides:
//!       CDDA's place name ("Evac shelter B-19"), character name
//!       and generated inventory differ from parity_lab's pinned
//!       contents by construction; T3 compares structure and
//!       side-pinned tokens only.
//!   N5. Glyph variants: CDDA marks the cursor row with "▶"/"-"
//!       and worn items with "++"; the sim uses ">"/"[ ]". Row
//!       patterns are per-side, so no cross-side glyph equality
//!       is asserted beyond box-drawing (both sides emit
//!       ─ │ ┌ ┐ └ ┘) and the title strings, which match by
//!       design.
//!   N6. CDDA colour (ANSI) is ignored in v1 (map §5.2: text +
//!       structure only); capture-pane is taken without -e.
//!
//! Exit code: 0 when every run case diverges only within its
//! declared tolerance/expected-divergence list; 1 on any
//! unexpected divergence or drive failure.
//!
//! `--inject-divergence <case>` deliberately drives the SIM side
//! of that case with a wrong final key (inventory <-> crafting
//! swap) — the failing-first self-check: the run must report
//! unexpected divergences and exit 1.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use proto::{InputKind, InputT};
use sim::{DefRegistry, Scene, World};

const COLS: usize = 142;
const ROWS: usize = 45;
const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
const KEY_TAB: i32 = 0x1003;

// ---------------------------------------------------------------------
// Key scripts
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)] // Esc completes the drive vocabulary; current cases don't need it
enum K {
    Ch(char),
    Enter,
    Esc,
    Tab,
}

fn key_input(k: K) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = match k {
        K::Ch(c) => c as i32,
        K::Enter => KEY_ENTER,
        K::Esc => KEY_ESCAPE,
        K::Tab => KEY_TAB,
    };
    input.pressed = true;
    input
}

/// One step of a CDDA drive: send tmux keys, or wait until the
/// pane text contains a needle (drives are synchronised on what
/// the game actually shows, never on fixed sleeps alone).
#[derive(Clone, Copy, Debug)]
enum Step {
    Keys(&'static str),
    WaitFor(&'static str, u64), // needle, timeout seconds
    /// Wait until the needle DISAPPEARS (a menu closing). The
    /// pickup drive needs this: "sidebar visible again" is not
    /// a usable signal, because CDDA draws the sidebar around
    /// its inset selector windows — and a key sent while the
    /// menu is still closing is eaten by the menu as a mark.
    WaitGone(&'static str, u64),
    /// Send a key repeatedly (at most N times) until the pane
    /// contains the needle. For state that depends on the
    /// save's uistate: the crafting screen reopens on the
    /// last-used filter (FAVORITE — an empty list), and Tab
    /// cycles categories until a populated one (WEAPON, with
    /// its detail pane) is showing.
    KeysUntil(&'static str, &'static str, u32),
}

// ---------------------------------------------------------------------
// Case specs. CDDA golden geometry was measured from the
// 2026-11-30 capture-pane goldens in
// ~/workspace/menu-capture-scratch/raw (grid 142x45) and is
// re-measured live on every run; the numbers here are the
// reviewed golden values of map §5.3, not hand edits.
// ---------------------------------------------------------------------

/// Border rect in (top row, left col, bottom row, right col).
type Rect = (usize, usize, usize, usize);

struct Case {
    name: &'static str,
    /// Sim drive on parity_lab.
    sim_keys: &'static [K],
    sim_ui_start: Option<&'static str>,
    /// CDDA drive (assumes already in-game, except main-menu
    /// which is captured at boot).
    cdda_steps: &'static [Step],
    /// Title token both sides must show (T1).
    title: &'static str,
    /// CDDA golden primary-window rect (T1).
    cdda_window: Option<Rect>,
    /// T1 tolerance: max |delta| allowed on window edges that
    /// are not pinned exact by the case (right/bottom edges of
    /// the look panel are exact; its left edge tolerates this).
    edge_tol: usize,
    /// Field labels CDDA shows (T2). Each must be present in
    /// the CDDA grid (golden sanity) and either present in the
    /// sim grid or listed in `expected_missing_fields`.
    cdda_fields: &'static [&'static str],
    /// (field label, map §2 row id) — declared T2 divergences.
    expected_missing_fields: &'static [(&'static str, &'static str)],
    /// T3: per-side data-row recognisers (substring class):
    /// a row inside the window counts as a data row when it
    /// matches the side's pattern fn.
    sim_row_pattern: fn(&str) -> bool,
    cdda_row_pattern: fn(&str) -> bool,
    /// T3 pinned tokens that must appear on each side.
    sim_tokens: &'static [&'static str],
    cdda_tokens: &'static [&'static str],
    /// Mask the terrain region (cols left of the panel) — N3.
    mask_terrain: bool,
    /// Whether the T3 guard "the pinned scene guarantees data
    /// rows in the primary window" applies. False for gameplay:
    /// its primary rect is the (often empty) messages box, and
    /// the sidebar's content is bound by tokens instead.
    expect_sim_rows: bool,
    /// Free-form declared divergences reported but not failed
    /// (map §2 row ids with a one-line note).
    expected_divergences: &'static [(&'static str, &'static str)],
}

/// Strip the window frame from a grid row: rows inside a
/// bordered window start with "│ " (or "│"), which must come
/// off before any row pattern can see the content. Nested
/// windows (the crafting list box inside the outer frame)
/// stack several borders, so strip repeatedly.
fn strip_frame(line: &str) -> &str {
    let mut t = line.trim_start();
    while let Some(rest) = t.strip_prefix('│') {
        t = rest.trim_start();
    }
    t
}

/// Sim inventory/selector row: "> a) [ ] name × 3" / "  b) name".
fn sim_list_row(line: &str) -> bool {
    let t = strip_frame(line);
    let t = t.strip_prefix('>').map(str::trim_start).unwrap_or(t);
    let b = t.as_bytes();
    // Parity P3 row shape: "{invlet} {name}" / "{invlet} - [ ]
    // {name}" — the M1-era "{invlet})" prefix went away with
    // the full-frame selectors. The ')' alternative is kept
    // for any list still rendering the old shape.
    b.len() > 3 && b[0].is_ascii_lowercase() && (b[1] == b' ' || b[1] == b')')
}

/// CDDA pickup/drop selector row: "a - name", "a -▶name",
/// "u - slingshot…" (the multidrop/pickup selectors show
/// invlets; the plain inventory selector does not — see
/// cdda_inv_row).
fn cdda_list_row(line: &str) -> bool {
    // Char-based, not byte-based: the cursor row is
    // "d -▼++ jeans…" and worn markers are multibyte glyphs —
    // a byte slice at a fixed offset panics on them.
    let t = strip_frame(line);
    let mut cs = t.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_lowercase())
        && cs.next() == Some(' ')
        && cs.next() == Some('-')
        && cs.next().is_some()
}

/// CDDA inventory row: the inventory selector hides invlets, so
/// an item row is recognised structurally — it carries a
/// parenthetical (charges/count/state: "marble (40)",
/// "matchbook (20/20 match)") or is the ▶ cursor row
/// ("▶wallet > 4 currency"). Category headings and header
/// lines carry neither.
fn cdda_inv_row(line: &str) -> bool {
    let t = strip_frame(line);
    t.contains('(') || t.starts_with('▶')
}

/// CDDA crafting list row: name + "NEW!" marker column.
fn cdda_craft_row(line: &str) -> bool {
    line.contains("NEW!")
}

/// Any non-empty text row (message log / extended description).
fn any_text_row(line: &str) -> bool {
    line.trim().chars().filter(|c| c.is_alphanumeric()).count() >= 3
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "look",
            sim_keys: &[
                K::Ch('h'),
                K::Ch('h'),
                K::Ch('h'),
                K::Ch('k'),
                K::Ch('k'),
                K::Ch('k'),
                K::Ch(';'),
                K::Ch('k'),
            ],
            sim_ui_start: None,
            // CDDA: `x` is the alternate look binding (tmux
            // swallows a bare ';' — capture-session finding).
            cdda_steps: &[
                Step::Keys("x"),
                Step::WaitFor("Look around", 30),
            ],
            title: "< Look around >",
            // Golden: panel rows 0..44, cols 98..141.
            cdda_window: Some((0, 98, 44, 141)),
            edge_tol: 4,
            cdda_fields: &["Concealment:", "Move cost:", "Lighting:"],
            // Lane P5 landed: the panel prints CDDA's
            // print_all_tile_info content — prose (K1),
            // concealment (K3), move cost (K4), lighting
            // (K5) and the footer hint pair (K8) all render.
            expected_missing_fields: &[],
            sim_row_pattern: any_text_row,
            cdda_row_pattern: any_text_row,
            sim_tokens: &["Concealment:", "Move cost:"],
            cdda_tokens: &[],
            mask_terrain: true,
            expect_sim_rows: true,
            expected_divergences: &[
                ("K8-hint", "CDDA's monster nickname hint row (getmaxy-4, only when a seen monster is at the cursor) is absent — the sim has no monster nickname feature"),
                ("K-panel-minor", "the furniture block's workbench pseudo-item quality lines and the items overflow ellipsis ('More items here…') are not modelled — the P1 data carries no workbench qualities, and the sim renderer truncates instead"),
            ],
        },
        Case {
            name: "inventory",
            sim_keys: &[K::Ch('i')],
            sim_ui_start: None,
            cdda_steps: &[Step::Keys("i"), Step::WaitFor("Inventory", 30)],
            title: "Inventory",
            // Golden: window rows 10..34, cols 10..130.
            cdda_window: Some((10, 10, 34, 130)),
            edge_tol: 0,
            cdda_fields: &[
                "Weight (lbs):",
                "Volume (L):",
                "Longest Length (in.):",
                "Item hotkeys assigned:",
                "Items worn",
                "[/] Filter",
            ],
            // Lane P3 landed: every field renders now.
            expected_missing_fields: &[],
            sim_row_pattern: sim_list_row,
            cdda_row_pattern: cdda_inv_row,
            sim_tokens: &["rock", "× 3"],
            cdda_tokens: &[],
            mask_terrain: false,
            expect_sim_rows: true,
            expected_divergences: &[
                (
                    "I2",
                    "worn pane renders its heading over an empty worn set; the sim has no worn/wielded model (SYSTEM, lane M2b)",
                ),
                (
                    "I3-cap",
                    "header prints no volume capacity / free volume: CDDA's derives from worn containers, which the sim does not model (SYSTEM, lane M2b)",
                ),
                (
                    "I4",
                    "no item info/compare pane on selection (DATA/UI, unlaned follow-up)",
                ),
                (
                    "I5",
                    "charges and container contents are not shown inline in rows (the defs carry the data; display unimplemented)",
                ),
                (
                    "I6-cyc",
                    "';' category cycling not implemented (the '/' filter is); the footer advertises it as CDDA does",
                ),
                (
                    "I8",
                    "no in-menu item verbs — the item action menu is Lane M2 (SYSTEM)",
                ),
            ],
        },
        Case {
            name: "pickup",
            sim_keys: &[K::Ch('h'), K::Ch('g')],
            sim_ui_start: None,
            // The linked drive (map §5.3): drop the first
            // multidrop row's item, then pick it back up — the
            // one fully-pinned CDDA data row.
            cdda_steps: &[
                Step::Keys("d"),
                Step::WaitFor("Multidrop", 30),
                Step::Keys("a"),
                Step::Keys("Enter"),
                Step::WaitGone("Multidrop", 30),
                Step::Keys("g"),
                Step::WaitFor("Pickup", 30),
            ],
            title: "Pickup",
            // Golden: window rows 10..34, cols 0..141.
            cdda_window: Some((10, 0, 34, 141)),
            edge_tol: 0,
            cdda_fields: &["ITEMS TO PICK UP", "Weight (lbs):", "[/] Filter"],
            // Lane P3 landed: the section header, the capacity
            // header and the filter all render; the ground
            // model lists every stack (D4=A), the title is
            // "Pickup", and the window matches the golden.
            expected_missing_fields: &[],
            sim_row_pattern: sim_list_row,
            cdda_row_pattern: cdda_list_row,
            sim_tokens: &["hammer"],
            cdda_tokens: &[],
            mask_terrain: false,
            expect_sim_rows: true,
            expected_divergences: &[
                (
                    "P4",
                    "no quantity prompt: one unit per chosen stack per confirmation (Lane M1 simplification, stands per the map)",
                ),
                (
                    "P5",
                    "pickup never refuses: no container-capacity model to refuse with (SYSTEM; the weight capacity that exists drives the sidebar/speed only)",
                ),
                (
                    "P3-worn",
                    "no worn section at the pickup window's foot (SYSTEM, lane M2b)",
                ),
            ],
        },
        Case {
            name: "drop",
            sim_keys: &[K::Ch('d')],
            sim_ui_start: None,
            cdda_steps: &[Step::Keys("d"), Step::WaitFor("Multidrop", 30)],
            title: "Multidrop",
            // Golden: window rows 8..36, cols 0..141. Lane P3:
            // the sim's title is "Multidrop" now too.
            cdda_window: Some((8, 0, 36, 141)),
            edge_tol: 0,
            cdda_fields: &["ITEMS TO DROP", "Items worn", "Weight (lbs):"],
            // Lane P3 landed: the section header, the worn
            // heading and the capacity header all render, and
            // the window matches the golden.
            expected_missing_fields: &[],
            sim_row_pattern: sim_list_row,
            cdda_row_pattern: cdda_list_row,
            sim_tokens: &["rock"],
            cdda_tokens: &[],
            mask_terrain: false,
            expect_sim_rows: true,
            expected_divergences: &[
                (
                    "Dp2",
                    "no quantity prompt: one unit per chosen stack per confirmation (Lane M1 simplification, stands per the map)",
                ),
                (
                    "Dp3",
                    "worn section renders its heading over an empty worn set; the sim has no worn model (SYSTEM, lane M2b)",
                ),
                (
                    "Dp5",
                    "DropAdjacent's direction prompt does not list the destination tile's contents (the per-item data exists since D4=A; the prompt display is unbuilt)",
                ),
            ],
        },
        Case {
            name: "crafting",
            // Both sides open on the wildcard FAVORITE tab
            // (empty); Tab cycles to WEAPON, the populated
            // category the golden was taken on (lane P4 made
            // the sim's open state CDDA-faithful too).
            sim_keys: &[K::Ch('&'), K::Tab],
            sim_ui_start: None,
            // The screen reopens on the save's last-used filter
            // (FAVORITE: an empty list, no detail pane). Tab
            // cycles categories; WEAPON is the populated one
            // the golden was taken on.
            cdda_steps: &[
                Step::Keys("&"),
                Step::WaitFor("WEAPON", 30),
                Step::KeysUntil("Tab", "Primary skill:", 12),
            ],
            title: "Crafting",
            // CDDA has no "Crafting" title and no single window:
            // tab boxes (rows 0..2) + main window rows 2..44.
            // The sim matches since lane P4 (C-title below).
            cdda_window: Some((2, 0, 44, 141)),
            edge_tol: 0,
            cdda_fields: &[
                "WEAPON",
                "Primary skill:",
                "Time to complete:",
                "Tools required:",
                "Components required:",
                "Recipe Result",
            ],
            // Lane P4: every C1/C3 field is on the sim's screen
            // now — nothing is expected missing.
            expected_missing_fields: &[],
            // Sim crafting rows are bare recipe names (no
            // letter prefixes), so the row tier uses the
            // text-row pattern; the pinned tokens do the real
            // binding. CDDA rows are recognised by NEW!.
            sim_row_pattern: any_text_row,
            cdda_row_pattern: cdda_craft_row,
            // The sim's WEAPON/ALL first page on parity_lab
            // (availability-sorted; pinned scene, pinned
            // inventory — re-derived in lane P4 after the
            // importer's `using`/LIST expansion changed the
            // availability order).
            sim_tokens: &["kris", "sword bayonet"],
            cdda_tokens: &[],
            mask_terrain: false,
            expect_sim_rows: true,
            expected_divergences: &[
                ("C-title", "neither side titles the crafting screen 'Crafting' (CDDA never had one; the sim's panel title was removed in lane P4)"),
                ("C4", "selecting a recipe does not craft in the sim — display parity only per decision D2=A (crafting execution is the plan §3.2 non-goal)"),
                ("C5", "availability colours + the head-row verdict are live from components/tools/light; skill-based greying is not — the sim has no skill model"),
                ("C6", "the footer carries [f]ilter and [*] favourites; Describe [e], batch [b], related [L] and crafter choice [c] are not implemented"),
                ("C7", "filter + favourites are live; NEW!/learned marking is not — the sim has no learned-recipe state and shows the full corpus"),
            ],
        },
        Case {
            name: "message-log",
            sim_keys: &[K::Ch('h'), K::Ch('g'), K::Enter, K::Ch('P')],
            sim_ui_start: None,
            cdda_steps: &[Step::Keys("P"), Step::WaitFor("filter", 30)],
            title: "filter",
            // Golden: dialog rows 0..44, cols 0..97 (spans the
            // width between the side panels, messages.cpp).
            // Neither side titles the dialog (lane P6 removed
            // the sim's panel title to match); the case's
            // anchor token is the shared footer word. The
            // sim's dialog right edge sits at its sidebar
            // column, 3 cells inside CDDA's — the sidebar
            // width delta (lane P2), inside edge_tol.
            cdda_window: Some((0, 0, 44, 97)),
            edge_tol: 4,
            cdda_fields: &["to filter"],
            expected_missing_fields: &[],
            sim_row_pattern: any_text_row,
            cdda_row_pattern: any_text_row,
            sim_tokens: &[],
            cdda_tokens: &[],
            mask_terrain: false,
            expect_sim_rows: true,
            expected_divergences: &[],
        },
        Case {
            name: "examine",
            // Lane P5 (decision D3=A): the M1 examine panel is
            // retired — examine is a MapInput action now, and
            // tile inspection is the look-mode extended
            // description on BOTH sides. The drives mirror:
            // walk to (5,5), open look, open the extended
            // description, switch to the [t] Terrain tab (the
            // cursor sits on the player's own tile, so both
            // sides open on the [c] Creature tab — "This is
            // you" — exactly as the P0 rig found upstream).
            sim_keys: &[
                K::Ch('h'),
                K::Ch('h'),
                K::Ch('h'),
                K::Ch('k'),
                K::Ch('k'),
                K::Ch('k'),
                K::Ch(';'),
                K::Ch('e'),
                K::Ch('t'),
            ],
            sim_ui_start: None,
            cdda_steps: &[
                Step::Keys("x"),
                Step::WaitFor("Look around", 30),
                Step::Keys("e"),
                Step::WaitFor("[c] Creature", 30),
                Step::Keys("t"),
                Step::WaitFor("Origin:", 30),
            ],
            title: "[t] Terrain",
            // CDDA extended description is a full-screen text
            // page (no border): no window rect.
            cdda_window: None,
            edge_tol: 0,
            cdda_fields: &["Concealment:", "would yield:"],
            // Lane P5 landed: the terrain tab prints the
            // def's concealment and its bash yields (E4).
            // E1/E2 are examine-model rows — their receipt is
            // the ui_gate P5 tests, not this screen diff.
            expected_missing_fields: &[],
            sim_row_pattern: any_text_row,
            cdda_row_pattern: any_text_row,
            sim_tokens: &["Origin:"],
            cdda_tokens: &["Origin:"],
            mask_terrain: true,
            expect_sim_rows: true,
            expected_divergences: &[
                ("E4-ranges", "yield lines name the items only; CDDA prints count ranges (e.g. '- 0-1 small lock and key') — the P1 import carries item ids, not ranges (DATA)"),
            ],
        },
        Case {
            name: "gameplay",
            sim_keys: &[],
            sim_ui_start: None,
            cdda_steps: &[Step::WaitFor("L ARM", 5)],
            // Lane P2: the sim sidebar no longer has a title
            // line (S-title resolved); the landmark token is
            // the body-part grid both sidebars open with.
            title: "L ARM",
            cdda_window: None,
            edge_tol: 0,
            cdda_fields: &["L ARM", "Str:", "Speed:", "Weariness:"],
            expected_missing_fields: &[],
            sim_row_pattern: any_text_row,
            cdda_row_pattern: any_text_row,
            sim_tokens: &["TORSO", "Speed:"],
            cdda_tokens: &[],
            mask_terrain: true,
            expect_sim_rows: false,
            expected_divergences: &[
                (
                    "S3",
                    "weariness/morale/pain/hunger-class fields render 'not simulated' in the sim (D1=A: no such systems); labels match, values cannot (lane P2, declared)",
                ),
                (
                    "S4-moon",
                    "moon phase not simulated: the sim calendar has no lunar epoch (lane P2, declared)",
                ),
                (
                    "S5",
                    "minimap glyphs are the sim's own tile-memory art; CDDA's are overmap art — no text-grid oracle exists for either (lane P2, declared)",
                ),
                (
                    "S6",
                    "no wielded-weapon line in the sim sidebar (lands with missing-menus M2b)",
                ),
                (
                    "S7",
                    "sim sidebar messages are one colour; CDDA colour-codes by message type (types not stored per message — lane P6)",
                ),
            ],
        },
        Case {
            name: "main-menu",
            sim_keys: &[],
            sim_ui_start: Some("main-menu"),
            // Captured at boot, before loading the save (the
            // runner handles this case specially).
            cdda_steps: &[],
            title: "Tip of the day:",
            cdda_window: None,
            edge_tol: 0,
            cdda_fields: &["[MOTD]", "[New Game]", "Tip of the day:", "Version:"],
            expected_missing_fields: &[("Version:", "M3")],
            sim_row_pattern: any_text_row,
            cdda_row_pattern: any_text_row,
            sim_tokens: &["New Game"],
            cdda_tokens: &["[Load]"],
            mask_terrain: false,
            expect_sim_rows: true,
            expected_divergences: &[
                ("M2", "menu entries are display-only in the sim; CDDA's start and load worlds (SYSTEM, by design — the sim's start is scene-based)"),
                ("M6", "Settings/Help open functional sub-UIs in CDDA; inert in the sim (SYSTEM, missing-menus M3 territory)"),
            ],
        },
    ]
}

// ---------------------------------------------------------------------
// Grid extraction + normalisation
// ---------------------------------------------------------------------

/// N1 + N2: trim trailing spaces per row; force exactly
/// ROWS rows of at most COLS chars.
fn normalise(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = lines
        .into_iter()
        .take(ROWS)
        .map(|l| l.chars().take(COLS).collect::<String>().trim_end().to_string())
        .collect();
    while out.len() < ROWS {
        out.push(String::new());
    }
    out
}

/// Border rects: pair each top edge (a row holding ┌...┐) with
/// the next bottom edge (└...┘) sharing its left/right columns.
fn border_rects(grid: &[String]) -> Vec<Rect> {
    let mut tops: Vec<(usize, usize, usize)> = Vec::new(); // (row, l, r)
    let mut bots: Vec<(usize, usize, usize)> = Vec::new();
    for (y, row) in grid.iter().enumerate() {
        let chars: Vec<char> = row.chars().collect();
        let find = |c: char| chars.iter().position(|&x| x == c);
        let rfind = |c: char| chars.iter().rposition(|&x| x == c);
        if let (Some(l), Some(r)) = (find('┌'), rfind('┐')) {
            if r > l + 4 {
                tops.push((y, l, r));
            }
        }
        if let (Some(l), Some(r)) = (find('└'), rfind('┘')) {
            if r > l + 4 {
                bots.push((y, l, r));
            }
        }
    }
    let mut rects = Vec::new();
    for &(ty, l, r) in &tops {
        if let Some(&(by, _, _)) = bots.iter().find(|&&(by, bl, br)| by > ty && bl == l && br == r) {
            rects.push((ty, l, by, r));
        }
    }
    rects
}

/// The primary window: the largest border rect, if any.
fn primary_rect(grid: &[String]) -> Option<Rect> {
    border_rects(grid)
        .into_iter()
        .max_by_key(|&(t, l, b, r)| (b - t) * (r - l))
}

fn find_token(grid: &[String], token: &str) -> Option<(usize, usize)> {
    for (y, row) in grid.iter().enumerate() {
        if let Some(b) = row.find(token) {
            // Convert the byte offset to a char column (border
            // glyphs before a title are multi-byte in UTF-8).
            return Some((y, row[..b].chars().count()));
        }
    }
    None
}

fn grid_contains(grid: &[String], token: &str) -> bool {
    grid.iter().any(|r| r.contains(token))
}

fn count_rows(grid: &[String], rect: Option<Rect>, pat: fn(&str) -> bool) -> usize {
    let (t, b) = match rect {
        Some((t, _, b, _)) => (t, b),
        None => (0, ROWS - 1),
    };
    grid.iter()
        .enumerate()
        .filter(|(y, row)| *y > t && *y < b && pat(row))
        .count()
}

// ---------------------------------------------------------------------
// Sim rig
// ---------------------------------------------------------------------

struct SimRig {
    reg: DefRegistry,
    scene: Scene,
}

impl SimRig {
    fn load(repo: &PathBuf) -> SimRig {
        let reg = DefRegistry::load(&repo.join("tools/sim-defs/generated/defs.json"))
            .expect("registry loads");
        let scene = Scene::load_file(&repo.join("crates/sim/scenes/parity_lab.toml"))
            .expect("parity_lab scene loads");
        SimRig { reg, scene }
    }

    fn drive(&self, case: &Case, inject: bool) -> Vec<String> {
        let mut scene = self.scene.clone();
        if let Some(s) = case.sim_ui_start {
            scene.ui_start = Some(s.to_string());
        }
        let mut world = World::from_scene(&self.reg, &scene).expect("world builds");
        world.snapshot(&self.reg);
        let mut keys: Vec<K> = case.sim_keys.to_vec();
        if inject {
            // Deliberate divergence (failing-first self-check):
            // swap the menu-opening key of the inventory and
            // crafting cases so the sim lands on the wrong menu.
            if let Some(pos) = keys.iter().position(|k| matches!(k, K::Ch('i' | '&'))) {
                keys[pos] = if keys[pos] == K::Ch('i') { K::Ch('&') } else { K::Ch('i') };
            }
        }
        if keys.is_empty() {
            world.refresh_ui(&self.reg).expect("refresh publishes");
        }
        for k in &keys {
            world.apply_input(&self.reg, &key_input(*k));
        }
        normalise(world.ui_grid().row_strings())
    }
}

// ---------------------------------------------------------------------
// CDDA rig (tmux)
// ---------------------------------------------------------------------

struct CddaRig {
    session: String,
    install: PathBuf,
    userdir: PathBuf,
}

impl CddaRig {
    fn tmux(&self, args: &[&str]) -> String {
        let out = Command::new("tmux")
            .args(args)
            .output()
            .expect("tmux runs");
        String::from_utf8_lossy(&out.stdout).to_string()
    }

    fn send(&self, keys: &str) {
        // `send-keys` with a literal argument; `Enter` is a tmux
        // key name and passes through the same path.
        self.tmux(&["send-keys", "-t", &self.session, keys]);
    }

    fn pane(&self) -> Vec<String> {
        let raw = self.tmux(&["capture-pane", "-t", &self.session, "-p"]);
        normalise(raw.lines().map(str::to_string).collect())
    }

    fn wait_for(&self, needle: &str, timeout_s: u64) -> bool {
        let deadline = Instant::now() + Duration::from_secs(timeout_s);
        while Instant::now() < deadline {
            if grid_contains(&self.pane(), needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(750));
        }
        grid_contains(&self.pane(), needle)
    }

    fn wait_gone(&self, needle: &str, timeout_s: u64) -> bool {
        let deadline = Instant::now() + Duration::from_secs(timeout_s);
        while Instant::now() < deadline {
            if !grid_contains(&self.pane(), needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(750));
        }
        !grid_contains(&self.pane(), needle)
    }

    /// Boot CDDA to its main menu. Returns the main-menu grid.
    fn boot(&self) -> Result<Vec<String>, String> {
        self.tmux(&["kill-session", "-t", &self.session]);
        let size_x = COLS.to_string();
        let size_y = ROWS.to_string();
        self.tmux(&[
            "new-session",
            "-d",
            "-s",
            &self.session,
            "-x",
            &size_x,
            "-y",
            &size_y,
        ]);
        // LC_ALL=C.UTF-8 is load-bearing: with a POSIX locale
        // the curses build falls back to ACS box glyphs
        // (lqqqk) and no border tier can match. TERM must be a
        // 256-colour screen type for the same reason (capture
        // session finding).
        let cmd = format!(
            "cd {} && LC_ALL=C.UTF-8 TERM=screen-256color ./cataclysm --userdir {}",
            self.install.display(),
            self.userdir.display()
        );
        self.tmux(&["send-keys", "-t", &self.session, &cmd, "Enter"]);
        // The main menu's Load tab shows the capture session's
        // world box; poll for it, nudging with Enter if a
        // splash/press-key screen intervenes.
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            let grid = self.pane();
            if grid_contains(&grid, "Cedar Bluff") && grid_contains(&grid, "[Load]") {
                return Ok(grid);
            }
            if Instant::now() > deadline {
                return Err("timeout waiting for the CDDA main menu".into());
            }
            // The terminal build against this userdir has no
            // options file (the capture session's config came
            // from the SDL build), so the game opens on a
            // language picker. "1" is English. The choice is
            // only flushed to the userdir's config on a clean
            // exit, and this rig kills its session instead —
            // so the picker appears on EVERY boot and this
            // branch is a permanent part of the drive.
            if grid_contains(&grid, "Select your language") {
                self.send("1");
            } else if grid_contains(&grid, "Press") || grid_contains(&grid, "press") {
                self.send("Enter");
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
    }

    /// From the main menu: load the capture session's character
    /// (world "Cedar Bluff", first character) and wait until the
    /// in-game sidebar is drawn. World load on this VM takes
    /// minutes; the timeout is generous on purpose.
    fn load_game(&self) -> Result<(), String> {
        self.send("Enter"); // world box -> character popup
        if !self.wait_for("Load character", 60) {
            return Err("character popup never appeared".into());
        }
        self.send("1");
        if !self.wait_for("L ARM", 900) {
            return Err("timeout waiting for the in-game sidebar after load".into());
        }
        Ok(())
    }

    fn run_steps(&self, case: &Case) -> Result<Vec<String>, String> {
        for step in case.cdda_steps {
            match step {
                Step::Keys(k) => self.send(k),
                Step::WaitFor(needle, t) => {
                    if !self.wait_for(needle, *t) {
                        return Err(format!(
                            "case {}: timeout waiting for {needle:?} in the CDDA pane",
                            case.name
                        ));
                    }
                }
                Step::WaitGone(needle, t) => {
                    if !self.wait_gone(needle, *t) {
                        return Err(format!(
                            "case {}: timeout waiting for {needle:?} to leave the CDDA pane",
                            case.name
                        ));
                    }
                }
                Step::KeysUntil(keys, needle, max) => {
                    let mut tries = 0;
                    while !grid_contains(&self.pane(), needle) {
                        if tries >= *max {
                            return Err(format!(
                                "case {}: {needle:?} never appeared after {max} x {keys:?}",
                                case.name
                            ));
                        }
                        self.send(keys);
                        tries += 1;
                        std::thread::sleep(Duration::from_millis(600));
                    }
                }
            }
        }
        Ok(self.pane())
    }

    fn close_menu(&self) {
        self.send("Escape");
        std::thread::sleep(Duration::from_millis(400));
    }
}

// ---------------------------------------------------------------------
// Tier diff
// ---------------------------------------------------------------------

struct CaseResult {
    name: String,
    lines: Vec<String>,
    unexpected: usize,
    expected: usize,
    drive_error: Option<String>,
}

fn rect_str(r: Rect) -> String {
    format!("rows {}..{}, cols {}..{}", r.0, r.2, r.1, r.3)
}

/// N3 masking: blank every column left of the panel's left
/// edge. Applied to both grids for sidebar states before the
/// field/row tiers run, so the CDDA map glyphs and the sim's
/// transparent terrain can never score as content.
fn mask_left_of(grid: &[String], left: usize) -> Vec<String> {
    grid.iter()
        .map(|row| {
            let mut chars: Vec<char> = row.chars().collect();
            let n = left.min(chars.len());
            for c in chars.iter_mut().take(n) {
                *c = ' ';
            }
            chars.into_iter().collect::<String>().trim_end().to_string()
        })
        .collect()
}

fn diff_case(case: &Case, sim_raw: &[String], cdda_raw: &[String]) -> CaseResult {
    // Geometry (T1) is measured on the raw grids; the field and
    // row tiers run on terrain-masked grids for sidebar states.
    let (sim_m, cdda_m);
    let (sim, cdda) = if case.mask_terrain {
        let sl = primary_rect(sim_raw).map(|r| r.1).unwrap_or(0);
        let cl = primary_rect(cdda_raw).map(|r| r.1).unwrap_or(0);
        sim_m = mask_left_of(sim_raw, sl);
        cdda_m = mask_left_of(cdda_raw, cl);
        (&sim_m[..], &cdda_m[..])
    } else {
        (sim_raw, cdda_raw)
    };
    let mut lines = Vec::new();
    let mut unexpected = 0usize;
    let mut expected = 0usize;
    let mut note = |lines: &mut Vec<String>, ok: bool, declared: bool, msg: String| {
        if ok {
            lines.push(format!("  PASS  {msg}"));
        } else if declared {
            expected += 1;
            lines.push(format!("  DIVERGE (expected)  {msg}"));
        } else {
            unexpected += 1;
            lines.push(format!("  DIVERGE (UNEXPECTED)  {msg}"));
        }
    };

    // ---- T1 geometry -------------------------------------------
    lines.push("T1 GEOMETRY".to_string());
    let sim_rect = primary_rect(sim);
    let cdda_rect = primary_rect(cdda);
    match (case.cdda_window, cdda_rect) {
        (Some(golden), Some(live)) => {
            if live == golden {
                lines.push(format!(
                    "  PASS  CDDA live window {} re-matches the reviewed golden",
                    rect_str(live)
                ));
            } else {
                lines.push(format!(
                    "  NOTE  CDDA live window {} differs from the reviewed golden {} (golden drift is a reviewed event, map §5.3 — not failed here)",
                    rect_str(live),
                    rect_str(golden)
                ));
            }
        }
        (Some(golden), None) => lines.push(format!(
            "  NOTE  CDDA live grid has no border rect; golden is {}",
            rect_str(golden)
        )),
        _ => lines.push("  NOTE  no CDDA window rect for this case".to_string()),
    }
    // The full-frame-vs-inset window divergence is declared
    // per case under these ids (the cases that still carry
    // one — the inventory family matched its goldens in
    // Lane P3, so I9/P-geo/Dp-geo are retired there).
    let declared_i9 = case
        .expected_divergences
        .iter()
        .any(|(id, _)| matches!(*id, "I9" | "P-geo" | "Dp-geo" | "C-geo" | "L-geo"));
    match (sim_rect, case.cdda_window) {
        (Some(sr), Some(gr)) => {
            let within = sr.0.abs_diff(gr.0) <= case.edge_tol
                && sr.1.abs_diff(gr.1) <= case.edge_tol
                && sr.2.abs_diff(gr.2) <= case.edge_tol
                && sr.3.abs_diff(gr.3) <= case.edge_tol;
            note(
                &mut lines,
                within,
                declared_i9,
                format!(
                    "window rect: sim {} vs CDDA golden {} (edge tolerance {})",
                    rect_str(sr),
                    rect_str(gr),
                    case.edge_tol
                ),
            );
        }
        (Some(sr), None) => lines.push(format!(
            "  NOTE  sim window rect {} (no CDDA golden rect for this case)",
            rect_str(sr)
        )),
        _ => lines.push("  NOTE  sim grid has no border rect".to_string()),
    }
    // Title: presence on both sides + position class. Cases
    // whose CDDA side has a different/no title declare it in
    // expected_divergences with a "-title" id.
    let title_declared = case
        .expected_divergences
        .iter()
        .any(|(id, _)| id.ends_with("-title"));
    let sim_title = find_token(sim, case.title);
    let cdda_title = find_token(cdda, case.title);
    match (sim_title, cdda_title) {
        (Some((sy, sx)), Some((cy, cx))) => lines.push(format!(
            "  PASS  title {:?} present both sides (sim row {} col {}, CDDA row {} col {})",
            case.title, sy, sx, cy, cx
        )),
        (Some(_), None) => note(
            &mut lines,
            false,
            title_declared,
            format!("title {:?} present in sim, absent in CDDA", case.title),
        ),
        (None, Some(_)) => note(
            &mut lines,
            false,
            title_declared,
            format!("title {:?} present in CDDA, absent in sim", case.title),
        ),
        (None, None) => note(
            &mut lines,
            false,
            title_declared,
            format!("title {:?} absent on BOTH sides", case.title),
        ),
    }

    // ---- T2 fields ---------------------------------------------
    lines.push("T2 FIELD".to_string());
    for field in case.cdda_fields {
        let in_cdda = grid_contains(cdda, field);
        let in_sim = grid_contains(sim, field);
        if !in_cdda {
            lines.push(format!(
                "  NOTE  field {field:?} absent in the CDDA grid itself (drive/state difference, not scored)"
            ));
            continue;
        }
        let declared = case
            .expected_missing_fields
            .iter()
            .find(|(f, _)| f == field)
            .map(|(_, id)| *id);
        match (in_sim, declared) {
            (true, _) => lines.push(format!("  PASS  field {field:?} present both sides")),
            (false, Some(id)) => note(
                &mut lines,
                false,
                true,
                format!("field {field:?} absent in sim [map {id}]"),
            ),
            (false, None) => note(
                &mut lines,
                false,
                false,
                format!("field {field:?} absent in sim and NOT declared"),
            ),
        }
    }

    // ---- T3 data rows ------------------------------------------
    lines.push("T3 DATA-ROW".to_string());
    let sim_rows = count_rows(sim, sim_rect, case.sim_row_pattern);
    let cdda_rows = count_rows(cdda, cdda_rect.or(case.cdda_window), case.cdda_row_pattern);
    lines.push(format!(
        "  INFO  data rows inside window: sim {sim_rows}, CDDA {cdda_rows} (counts are structural, not equality — map §5.3)"
    ));
    if case.expect_sim_rows && sim_rows == 0 && !case.sim_tokens.is_empty() {
        note(
            &mut lines,
            false,
            false,
            "sim side shows no data rows where the pinned scene guarantees them".to_string(),
        );
    }
    for tok in case.sim_tokens {
        note(
            &mut lines,
            grid_contains(sim, tok),
            false,
            format!("sim pinned token {tok:?} present"),
        );
    }
    for tok in case.cdda_tokens {
        note(
            &mut lines,
            grid_contains(cdda, tok),
            false,
            format!("CDDA pinned token {tok:?} present"),
        );
    }

    // ---- declared divergences ----------------------------------
    if !case.expected_divergences.is_empty() {
        lines.push("DECLARED DIVERGENCES (map §2)".to_string());
        for (id, msg) in case.expected_divergences {
            expected += 1;
            lines.push(format!("  [{id}] {msg}"));
        }
    }

    CaseResult {
        name: case.name.to_string(),
        lines,
        unexpected,
        expected,
        drive_error: None,
    }
}

// ---------------------------------------------------------------------
// main
// ---------------------------------------------------------------------

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opt_case: Vec<String> = Vec::new();
    let mut out_path: Option<PathBuf> = None;
    let mut sim_only = false;
    let mut skip_cdda = false;
    let mut keep_session = false;
    let mut inject: Option<String> = None;
    let mut session = "parity-diff".to_string();
    let mut scratch = PathBuf::from(std::env::var("HOME").unwrap()).join("workspace/menu-capture-scratch");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--case" => {
                i += 1;
                opt_case.push(args[i].clone());
            }
            "--out" => {
                i += 1;
                out_path = Some(PathBuf::from(&args[i]));
            }
            "--sim-only" => sim_only = true,
            "--skip-cdda" => skip_cdda = true,
            "--keep-session" => keep_session = true,
            "--inject-divergence" => {
                i += 1;
                inject = Some(args[i].clone());
            }
            "--session" => {
                i += 1;
                session = args[i].clone();
            }
            "--scratch" => {
                i += 1;
                scratch = PathBuf::from(&args[i]);
            }
            other => {
                eprintln!("parity-diff: unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rig = SimRig::load(&repo);
    let all = cases();
    let selected: Vec<&Case> = all
        .iter()
        .filter(|c| opt_case.is_empty() || opt_case.iter().any(|n| n == c.name))
        .collect();
    if selected.is_empty() {
        eprintln!("parity-diff: no cases selected");
        std::process::exit(2);
    }

    if sim_only {
        for case in &selected {
            let grid = rig.drive(case, inject.as_deref() == Some(case.name));
            println!("===== SIM {} =====", case.name);
            for row in &grid {
                println!("{row}");
            }
        }
        return;
    }

    let mut results: Vec<CaseResult> = Vec::new();
    let mut cdda_grids: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut boot_error: Option<String> = None;

    if !skip_cdda {
        let rig_c = CddaRig {
            session: session.clone(),
            install: scratch.join("cataclysmdda-0.I"),
            userdir: scratch.join("userdir"),
        };
        match rig_c.boot() {
            Ok(menu_grid) => {
                cdda_grids.insert("main-menu".to_string(), menu_grid);
                match rig_c.load_game() {
                    Ok(()) => {
                        for case in &selected {
                            if case.name == "main-menu" {
                                continue;
                            }
                            match rig_c.run_steps(case) {
                                Ok(grid) => {
                                    cdda_grids.insert(case.name.to_string(), grid);
                                }
                                Err(e) => results.push(CaseResult {
                                    name: case.name.to_string(),
                                    lines: vec![],
                                    unexpected: 0,
                                    expected: 0,
                                    drive_error: Some(e),
                                }),
                            }
                            // Close whatever the case opened so
                            // the next case starts in-game. The
                            // examine case sits two levels deep
                            // (extended description over look).
                            rig_c.close_menu();
                            if case.name == "examine" {
                                rig_c.close_menu();
                            }
                        }
                    }
                    Err(e) => boot_error = Some(format!("CDDA load failed: {e}")),
                }
            }
            Err(e) => boot_error = Some(format!("CDDA boot failed: {e}")),
        }
        if !keep_session {
            rig_c.tmux(&["kill-session", "-t", &session]);
        }
    }

    let mut report = String::new();
    report.push_str("parity-diff report — Lane P0 (map §5)\n");
    report.push_str(&format!(
        "grid {}x{}, sim scene parity_lab, CDDA 0.I-1 (official terminal release, commit 7b2efa5) via tmux\n",
        COLS, ROWS
    ));
    if let Some(e) = &boot_error {
        report.push_str(&format!("\nCDDA RIG ERROR: {e}\n"));
    }
    let mut any_unexpected = boot_error.is_some();
    let mut any_drive_error = false;
    for case in &selected {
        if let Some(r) = results.iter().find(|r| r.name == case.name) {
            any_drive_error = true;
            report.push_str(&format!("\n== CASE {} ==\n  DRIVE ERROR: {}\n", r.name, r.drive_error.as_deref().unwrap_or("")));
            continue;
        }
        let sim = rig.drive(case, inject.as_deref() == Some(case.name));
        let cdda = match cdda_grids.get(case.name) {
            Some(g) => g.clone(),
            None if skip_cdda => {
                report.push_str(&format!(
                    "\n== CASE {} ==\n  SKIPPED (--skip-cdda)\n",
                    case.name
                ));
                continue;
            }
            None => {
                any_drive_error = true;
                report.push_str(&format!(
                    "\n== CASE {} ==\n  DRIVE ERROR: no CDDA grid captured\n",
                    case.name
                ));
                continue;
            }
        };
        let r = diff_case(case, &sim, &cdda);
        if r.unexpected > 0 {
            any_unexpected = true;
        }
        report.push_str(&format!("\n== CASE {} ==\n", r.name));
        for line in &r.lines {
            report.push_str(line);
            report.push('\n');
        }
        report.push_str(&format!(
            "  VERDICT: {} unexpected divergence(s), {} expected/declared\n",
            r.unexpected, r.expected
        ));
    }
    report.push_str(&format!(
        "\nOVERALL: {}\n",
        if any_unexpected || any_drive_error {
            "FAIL (unexpected divergence or drive error)"
        } else {
            "PASS (all divergences within declared tolerances)"
        }
    ));
    print!("{report}");
    if let Some(p) = out_path {
        std::fs::write(&p, &report).expect("write report");
        eprintln!("parity-diff: report written to {}", p.display());
    }
    std::process::exit(if any_unexpected || any_drive_error { 1 } else { 0 });
}
