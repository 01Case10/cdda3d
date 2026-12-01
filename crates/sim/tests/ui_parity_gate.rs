//! Lane P0 UI parity gates (parity map §5.4): drive the pinned
//! `parity_lab` scene through every implemented menu and assert
//! the sim's text grid (`World::ui_grid().row_strings()` — the
//! pre-rasterisation model, map §5.2) against the CDDA 0.I-1
//! structure measured from the reviewed captures
//! (~/workspace/your_files/menu-captures-2026-11-30/ and the
//! capture-pane goldens they were taken from).
//!
//! Two classes of test live here:
//!
//! - **Live** — structure that already matches CDDA's geometry
//!   class (full-frame selectors, full-height right-side look
//!   panel, centred panel titles) plus the parity_lab content
//!   pins. These bind today and regress loudly.
//! - **`#[ignore]`d** — assertions encoding parity that lands in
//!   lanes P2–P6 (map §6.1). Each carries the lane that
//!   un-ignores it. They are real test bodies: when the lane
//!   lands, deleting the `#[ignore]` line is the whole change.
//!
//! Naming note: map §5.4 calls this suite `parity_gate.rs`, but
//! that filename is already taken by the S1 snapshot-parity
//! suite (a different gate: sim Snapshot vs proto fixtures).
//! This file is the UI parity gate the map specifies; the scene
//! header and tools/parity-diff both reference it by this name.
//!
//! The CDDA-side live comparison is NOT here — cargo tests never
//! depend on tmux or the CDDA install. That half is
//! tools/parity-diff (map §5.4), run on demand.
//!
//! Known un-gated parity item: the sidebar minimap (map S5,
//! D5=A pulls it into P2) has no text-grid oracle yet — CDDA's
//! minimap is glyph art whose content depends on overmap data
//! the sim doesn't have; it gets a gate when P2 designs its
//! rendering.

use std::path::PathBuf;

use proto::{InputKind, InputT};
use sim::{DefRegistry, Kind, Scene, World};

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.toml"))
}

const KEY_ENTER: i32 = 0x1002;
const KEY_TAB: i32 = 0x1003;

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}

fn tab_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_TAB;
    input.pressed = true;
    input
}

fn enter_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_ENTER;
    input.pressed = true;
    input
}

fn build_lab(ui_start: Option<&str>) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    if let Some(s) = ui_start {
        scene.ui_start = Some(s.to_string());
    }
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    (world, reg)
}

/// Drive a char-key script (the parity_lab header's standard
/// drives) and return the resulting grid rows.
fn drive(world: &mut World, reg: &DefRegistry, keys: &str) -> Vec<String> {
    for c in keys.chars() {
        world.apply_input(reg, &key_input(c));
    }
    world.ui_grid().row_strings()
}

fn contains(rows: &[String], token: &str) -> bool {
    rows.iter().any(|r| r.contains(token))
}

fn row_of(rows: &[String], token: &str) -> Option<usize> {
    rows.iter().position(|r| r.contains(token))
}

/// Border rects as (top, left, bottom, right), pairing each
/// ┌...┐ top edge with the next └...┘ sharing its columns —
/// the same measurement tools/parity-diff makes.
fn border_rects(rows: &[String]) -> Vec<(usize, usize, usize, usize)> {
    let mut tops = Vec::new();
    let mut bots = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        let chars: Vec<char> = row.chars().collect();
        if let (Some(l), Some(r)) = (
            chars.iter().position(|&c| c == '┌'),
            chars.iter().rposition(|&c| c == '┐'),
        ) {
            if r > l + 4 {
                tops.push((y, l, r));
            }
        }
        if let (Some(l), Some(r)) = (
            chars.iter().position(|&c| c == '└'),
            chars.iter().rposition(|&c| c == '┘'),
        ) {
            if r > l + 4 {
                bots.push((y, l, r));
            }
        }
    }
    let mut rects = Vec::new();
    for &(ty, l, r) in &tops {
        if let Some(&(by, _, _)) = bots.iter().find(|&&(by, bl, br)| by > ty && bl == l && br == r)
        {
            rects.push((ty, l, by, r));
        }
    }
    rects
}

fn primary_rect(rows: &[String]) -> Option<(usize, usize, usize, usize)> {
    border_rects(rows)
        .into_iter()
        .max_by_key(|&(t, l, b, r)| (b - t) * (r - l))
}

// ---------------------------------------------------------------------
// Scene pin: the header list is the contract (map §5.3).
// ---------------------------------------------------------------------

#[test]
fn parity_lab_contents_match_the_header_list() {
    let (mut world, reg) = build_lab(None);

    // Carried set, in file order (inventory row order).
    let carried: Vec<(String, u16)> = world
        .carried_items()
        .iter()
        .map(|&(id, n)| {
            (
                reg.string_of(Kind::Item, id).unwrap_or("<unknown>").to_string(),
                n,
            )
        })
        .collect();
    assert_eq!(
        carried,
        vec![
            ("glock_19".to_string(), 1),
            ("9mm".to_string(), 12),
            ("screwdriver".to_string(), 1),
            ("baking_book".to_string(), 1),
            ("crackers".to_string(), 2),
            ("tshirt".to_string(), 1),
            ("backpack".to_string(), 1),
            ("rock".to_string(), 3),
        ],
        "carried set must equal the parity_lab header list"
    );

    // Snapshot-level pins: ground stacks + the zombie.
    let snap = world.snapshot(&reg);
    let mut stacks: Vec<(String, u16)> = Vec::new();
    for b in snap.blocks.as_ref().unwrap() {
        for (top, count) in b
            .top_item
            .as_ref()
            .unwrap()
            .iter()
            .zip(b.item_count.as_ref().unwrap().iter())
        {
            if *top != 0 {
                stacks.push((
                    reg.string_of(Kind::Item, *top).unwrap_or("<unknown>").to_string(),
                    *count,
                ));
            }
        }
    }
    for want in [
        ("rock", 5u16),
        ("apple", 2),
        ("9mm", 20),
        ("hammer", 1),
        ("stick", 3),
    ] {
        assert!(
            stacks.contains(&(want.0.to_string(), want.1)),
            "ground stack {} x{} from the header list must be in the snapshot; got {stacks:?}",
            want.0,
            want.1
        );
    }
    let ent_types: Vec<String> = snap
        .entities
        .as_ref()
        .unwrap()
        .iter()
        .map(|e| {
            reg.string_of(Kind::Monster, e.type_def)
                .unwrap_or("<unknown>")
                .to_string()
        })
        .collect();
    assert!(
        ent_types.iter().any(|t| t == "mon_zombie"),
        "the one creature (mon_zombie) must be in the snapshot; got {ent_types:?}"
    );
}

// ---------------------------------------------------------------------
// Live geometry/content gates (structure that matches today).
// ---------------------------------------------------------------------

#[test]
fn look_panel_geometry_is_cddas_sidebar_class() {
    let (mut world, reg) = build_lab(None);
    // Standard drive: walk to (5,5), look, cursor onto the table.
    let rows = drive(&mut world, &reg, "hhhkkk;k");
    // CDDA golden: rows 0..44, cols 98..141 — a full-height panel
    // on the right edge. The sim panel is the same class: full
    // height, right edge on the grid edge, within 4 cols on the
    // left edge (the tolerance tools/parity-diff declares).
    let rect = primary_rect(&rows).expect("look panel has a border rect");
    assert_eq!(rect.0, 0, "panel top on row 0: {rect:?}");
    assert_eq!(rect.2, 44, "panel bottom on row 44: {rect:?}");
    assert_eq!(rect.3, 141, "panel right edge on col 141: {rect:?}");
    assert!(
        rect.1.abs_diff(98) <= 4,
        "panel left edge within 4 of CDDA's 98: {rect:?}"
    );
    // Centred title in the top border, as CDDA draws it.
    // (char column, not byte offset — the border glyphs are
    // multi-byte in UTF-8.)
    let title_byte = rows[0].find("< Look around >").expect("look title present");
    let title_col = rows[0][..title_byte].chars().count();
    assert!(
        title_col > rect.1 && title_col < rect.3,
        "title sits inside the top border"
    );
    assert!(contains(&rows, "Terrain: floor"));
    assert!(contains(&rows, "Furniture: table"));
    assert!(
        rows[43].contains("Esc/q: back"),
        "footer hint on the panel's last row"
    );
}

#[test]
fn selectors_are_full_frame_like_cdda() {
    // Inventory, pickup, drop all open as full-frame windows in
    // the sim today (the geometry class map §1.5 records; the
    // CDDA inset refinement is I9, gated in P3 below).
    for (keys, title) in [("i", "Inventory"), ("hg", "Pick up"), ("d", "Drop")] {
        let (mut world, reg) = build_lab(None);
        let rows = drive(&mut world, &reg, keys);
        assert_eq!(
            primary_rect(&rows),
            Some((0, 0, 44, 141)),
            "{title}: selector window must be the full 142x45 frame"
        );
        assert!(contains(&rows, title), "{title}: title present");
    }
}

#[test]
fn inventory_rows_spell_the_pinned_carried_set() {
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "i");
    // Display names from the real defs, in carried order.
    let expect = [
        "a) Glock",
        "b) 9x19mm",
        "c) screwdriver",
        "d) The Baker's Companion",
        "e) cracker × 2",
        "f) t-shirt",
        "g) backpack",
        "h) rock × 3",
    ];
    let mut last = 0;
    for token in expect {
        let at = row_of(&rows, token).unwrap_or_else(|| panic!("inventory row {token:?} present"));
        assert!(at >= last, "inventory rows stay in carried order at {token:?}");
        last = at;
    }
}

#[test]
fn pickup_lists_the_hammer_on_the_players_tile() {
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "hg");
    assert!(contains(&rows, "[ ] hammer"), "pickup row for the pinned hammer stack");
}

#[test]
fn message_log_records_the_pickup_line() {
    let (mut world, reg) = build_lab(None);
    drive(&mut world, &reg, "hg");
    world.apply_input(&reg, &enter_input());
    let rows = drive(&mut world, &reg, "P");
    assert!(contains(&rows, "Message log"), "log title present");
    assert!(
        contains(&rows, "You pick up the hammer."),
        "the pickup the drive just made is in the log"
    );
}

#[test]
fn gameplay_sidebar_shows_the_pinned_status() {
    let (mut world, reg) = build_lab(None);
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "Cataclysm: Sim"));
    assert!(contains(&rows, "HP:"));
    assert!(contains(&rows, "Pos: (8, 8, 0)"), "player starts at the pinned tile");
}

#[test]
fn main_menu_lists_the_five_entries() {
    let (mut world, reg) = build_lab(Some("main-menu"));
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "CATACLYSM"));
    for entry in ["New Game", "Load Game", "Options", "Help", "Quit"] {
        assert!(contains(&rows, entry), "main-menu entry {entry}");
    }
    // The menu box is centred, not full-frame (its parity with
    // CDDA's tab bar is P6, gated below).
    let rect = primary_rect(&rows).expect("menu box rect");
    assert!(rect.1 > 0 && rect.3 < 141, "menu box is inset: {rect:?}");
}

// ---------------------------------------------------------------------
// Ignored gates: parity that lands in P2–P6. Each names its lane.
// ---------------------------------------------------------------------

/// Lane P3 (data: P1). CDDA groups inventory under category
/// headings with a weight/volume/length header and a worn pane
/// (map I1–I3).
#[test]
#[ignore = "lane P3: inventory category grouping, header totals, worn pane"]
fn inventory_category_grouping_header_and_worn_pane() {
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "i");
    assert!(contains(&rows, "Weight (lbs):"), "I3 header total");
    assert!(contains(&rows, "Volume (L):"), "I3 header total");
    assert!(contains(&rows, "Items worn"), "I2 worn pane");
    // A category heading line (Guns) above the glock row.
    let guns = row_of(&rows, "Guns").expect("I1 category heading");
    let glock = row_of(&rows, "Glock").expect("glock row");
    assert!(guns < glock, "heading precedes its items");
}

/// Lane P3. CDDA's inventory window is inset over the still-drawn
/// sidebar/map (map I9); the sim clears the full frame.
#[test]
#[ignore = "lane P3: inventory selector inset over the sidebar (I9)"]
fn inventory_window_inset_over_sidebar() {
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "i");
    let rect = primary_rect(&rows).expect("selector rect");
    assert_ne!(rect, (0, 0, 44, 141), "CDDA's window is inset (golden: 10,10,34,130)");
    assert!(contains(&rows, "L ARM"), "sidebar stays drawn around the window");
}

/// Lane P4 (data: P1) — LANDED. CDDA crafting has category
/// tabs and a per-recipe detail pane (map C1/C3). CDDA opens
/// on the wildcard tab's FAVORITE subtab (empty until the
/// player favourites something); Tab cycles the category to
/// WEAPON, whose CSC_ALL list + detail pane are asserted.
#[test]
fn crafting_tabs_and_detail_pane() {
    let (mut world, reg) = build_lab(None);
    drive(&mut world, &reg, "&");
    world.apply_input(&reg, &tab_input());
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "WEAPON"), "C1 category tab");
    assert!(contains(&rows, "Primary skill:"), "C3 detail field");
    assert!(contains(&rows, "Time to complete:"), "C3 detail field");
    assert!(contains(&rows, "Components required:"), "C3 detail field");
}

/// Lane P5 (data: P1). CDDA's look panel prints the def's prose
/// description, concealment, and the numeric move cost (map
/// K1/K3/K4).
#[test]
#[ignore = "lane P5: look prose description, concealment, move cost"]
fn look_prose_concealment_and_move_cost() {
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "hhhkkk;k");
    assert!(contains(&rows, "Move cost:"), "K4 (move_cost is already in defs)");
    assert!(contains(&rows, "Concealment:"), "K3");
    assert!(
        rows.iter().any(|r| r.len() > 60 && !r.contains('│')),
        "K1: a prose paragraph line from the tile's description"
    );
}

/// Lane P5 (decision D3=A). CDDA has no examine panel for plain
/// furniture: `e` auto-selects the sole valid examine target and
/// plain furniture (the locker) has no examine action at all
/// (map E1/E2). Today the sim opens its panel for any tile.
#[test]
#[ignore = "lane P5: CDDA examine model (examine_action target set, D3=A)"]
fn examine_plain_furniture_opens_no_panel() {
    let (mut world, reg) = build_lab(None);
    // Walk to beside the locker at (10,3): from (8,8) go
    // k k k k (to (8,4)) then l l (to (10,4)), examine north.
    drive(&mut world, &reg, "kkkkll");
    world.apply_input(&reg, &key_input('e'));
    let rows = drive(&mut world, &reg, "k");
    assert!(
        !contains(&rows, "< Examine >"),
        "E2: plain furniture has no examine action in CDDA"
    );
}

/// Lane P2 (decision D1=A). CDDA's sidebar carries the body-part
/// HP grid and the stat block (map S1/S2).
#[test]
#[ignore = "lane P2: sidebar body-part HP grid + stat block (D1=A)"]
fn sidebar_body_parts_and_stats() {
    let (mut world, reg) = build_lab(None);
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "L ARM"), "S1 body-part grid");
    assert!(contains(&rows, "Str:"), "S2 stat block");
    assert!(contains(&rows, "Speed:"), "S2 stat block");
}

/// Lane P2. CDDA's header shows the place name (map S4/K7).
#[test]
#[ignore = "lane P2: sidebar/look place-name header"]
fn place_name_in_header() {
    let (mut world, reg) = build_lab(None);
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("parity_lab") || r.contains("Parity")),
        "S4: a place name heads the sidebar (scene-named, as scenes are authored)"
    );
}

/// Lane P6. CDDA log lines are timestamped and the dialog has a
/// filter (map L1/L3).
#[test]
#[ignore = "lane P6: message-log timestamps + filter"]
fn message_log_timestamps_and_filter() {
    let (mut world, reg) = build_lab(None);
    drive(&mut world, &reg, "hg");
    world.apply_input(&reg, &enter_input());
    let rows = drive(&mut world, &reg, "P");
    assert!(contains(&rows, "filter"), "L3 filter affordance in the dialog");
    assert!(
        rows.iter().any(|r| r.contains("You pick up the hammer.") && r.chars().filter(|c| *c == ':').count() >= 1),
        "L1: the pickup line carries a game-time timestamp"
    );
}

/// Lane P6. CDDA's main menu is a 9-tab bar with MOTD and a tip
/// of the day (map M1/M4/M5).
#[test]
#[ignore = "lane P6: main-menu tab bar, MOTD, tip of the day"]
fn main_menu_tab_bar_motd_and_tip() {
    let (mut world, reg) = build_lab(Some("main-menu"));
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "[MOTD]"), "M1 tab");
    assert!(contains(&rows, "[New Game]"), "M1 tab");
    assert!(contains(&rows, "Tip of the day:"), "M5 tip line");
}

/// Lane P3 (data: P1). CDDA pickup rows carry weight/volume and
/// the selector has a capacity header (map P2).
#[test]
#[ignore = "lane P3: pickup weight/volume columns + capacity header"]
fn pickup_weight_volume_columns() {
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "hg");
    assert!(contains(&rows, "Weight (lbs):"), "P2 capacity header");
    assert!(contains(&rows, "ITEMS TO PICK UP"), "P3 selector section header");
}
