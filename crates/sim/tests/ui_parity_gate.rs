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
//!   class (inset inventory-family windows since Lane P3,
//!   full-height right-side look panel, centred panel titles)
//!   plus the parity_lab content pins. These bind today and
//!   regress loudly.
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
//! The sidebar minimap (map S5, D5=A) still has no text-grid
//! *parity* oracle — CDDA's minimap is glyph art whose content
//! depends on overmap data the sim doesn't have. Lane P2 built
//! the sim's minimap from its own tile memory and gates it
//! *structurally* instead (see `sidebar_minimap_structure_and_
//! tracking` below): rect, player marker, known glyphs from
//! the pinned scene, unseen tiles blank, window tracking.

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
    // Lane P5 re-derivation: the panel's content is CDDA's
    // print_all_tile_info shape now — bare capitalised tile
    // names, not the pre-P5 "Terrain: X" / "Furniture: X"
    // labels; the footer is CDDA's own hint pair.
    assert!(contains(&rows, "Floor"));
    assert!(contains(&rows, "Table"));
    assert!(
        rows[42].contains("e - Show extended description"),
        "CDDA's extended-description hint on row maxy-3"
    );
    assert!(
        rows[43].contains("f - Toggle fast scroll"),
        "CDDA's fast-scroll hint on row maxy-2"
    );
}

#[test]
fn selectors_are_inset_windows_like_cdda() {
    // Lane P3 re-derivation (was `selectors_are_full_frame_
    // like_cdda`): the P0 harness measured CDDA's real
    // inventory_selector windows on the 142×45 grid — they
    // are INSET windows over the still-drawn map/sidebar,
    // not the full-frame takeovers the pre-P3 sim rendered
    // (map I9/P-geo/Dp-geo). The goldens: inventory rows
    // 10..34 cols 10..130; pickup rows 10..34 full width;
    // multidrop rows 8..36 full width. Titles are CDDA's:
    // "Pickup" (P0 caught the old "Pick up") and "Multidrop"
    // (the old title was "Drop").
    for (keys, title, rect) in [
        ("i", "Inventory", (10, 10, 34, 130)),
        ("hg", "Pickup", (10, 0, 34, 141)),
        ("d", "Multidrop", (8, 0, 36, 141)),
    ] {
        let (mut world, reg) = build_lab(None);
        let rows = drive(&mut world, &reg, keys);
        assert_eq!(
            primary_rect(&rows),
            Some(rect),
            "{title}: selector window must be CDDA's inset rect"
        );
        assert!(contains(&rows, title), "{title}: title present");
    }
}

#[test]
fn inventory_rows_spell_the_pinned_carried_set() {
    // Lane P3 re-derivation: the rows are no longer the flat
    // carried list with `a)`-style row letters — CDDA groups
    // by category (map I1), so the display order is the
    // category table's sort order (Guns, Ammo, Tools, Books,
    // Food, Clothing, Spare Parts) with carried order inside
    // each group, and each row leads with its invlet (no
    // parenthesis — CDDA's selector row shape). The pinned
    // SET is unchanged; what's asserted is each stack's row
    // under its category heading, in group order.
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "i");
    // Group order is the category table's sort_rank order:
    // Guns -23, Ammo -21, Tools -19, Food -18, Manuals -16
    // (the baking book's explicit category), Spare parts 8,
    // Clothing 19.
    let expect = [
        ("Guns", "a Glock carry pistol"),
        ("Ammo", "b 9x19mm"),
        ("Tools", "c screwdriver"),
        ("Food", "d cracker × 2"),
        ("Manuals", "e The Baker's Companion"),
        ("Spare parts", "f rock × 3"),
        ("Clothing", "g t-shirt"),
        ("Clothing", "h backpack"),
    ];
    let mut last = 0;
    for (heading, token) in expect {
        let h = row_of(&rows, heading)
            .unwrap_or_else(|| panic!("category heading {heading:?} present"));
        let at = row_of(&rows, token).unwrap_or_else(|| panic!("inventory row {token:?} present"));
        assert!(h <= at, "heading {heading:?} precedes its row {token:?}");
        assert!(at >= last, "groups stay in category order at {token:?}");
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
    // Lane P6: CDDA's dialog is untitled; its footer carries
    // the filter affordance instead.
    assert!(contains(&rows, "to filter"), "log footer present");
    assert!(
        contains(&rows, "You pick up the hammer."),
        "the pickup the drive just made is in the log"
    );
}

#[test]
fn gameplay_sidebar_shows_the_pinned_status() {
    // Lane P2 re-derivation: the pre-P2 sidebar (title line,
    // single-pool "HP: %", "Pos:" line, invented key hints)
    // is exactly what map S1/S9/S-title said to remove. The
    // pinned status is now CDDA's panel content.
    let (mut world, reg) = build_lab(None);
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "L ARM"), "S1 body-part grid");
    assert!(contains(&rows, "Place: parity_lab"), "S4 place header (scene name)");
    assert!(
        !contains(&rows, "Cataclysm: Sim"),
        "S-title: CDDA's sidebar has no title line"
    );
    assert!(!contains(&rows, "HP:"), "S1: the single-pool HP line is gone");
    assert!(!contains(&rows, "Pos:"), "the invented Pos line is gone");
    assert!(
        !contains(&rows, "i: inventory"),
        "S9: CDDA's sidebar carries no key-hint list"
    );
}

#[test]
fn main_menu_shows_the_nine_tabs() {
    let (mut world, reg) = build_lab(Some("main-menu"));
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    // Lane P6: the five-entry list is now CDDA's 9-tab bar.
    for tab in [
        "[MOTD]",
        "[New Game]",
        "[Load]",
        "[World]",
        "[Tutorial Game]",
        "[Settings]",
        "[Help]",
        "[Credits]",
        "[Quit]",
    ] {
        assert!(contains(&rows, tab), "main-menu tab {tab}");
    }
    // The default tab's MOTD pane is a centred box, not
    // full-frame.
    let rect = primary_rect(&rows).expect("MOTD pane rect");
    assert!(rect.1 > 0 && rect.3 < 141, "MOTD pane is inset: {rect:?}");
}

// ---------------------------------------------------------------------
// Ignored gates: parity that lands in P2–P6. Each names its lane.
// ---------------------------------------------------------------------

/// Lane P3 (data: P1) — LANDED. CDDA groups inventory under
/// category headings with a weight/volume/length header and
/// a worn pane (map I1–I3). The worn pane renders its
/// heading over an empty worn set (no worn model — I2's
/// substance is Lane M2b).
#[test]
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

/// Lane P3 — LANDED. CDDA's inventory window is inset over
/// the still-drawn sidebar/map (map I9).
#[test]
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
fn place_name_in_header() {
    let (mut world, reg) = build_lab(None);
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(
        rows.iter().any(|r| r.contains("parity_lab") || r.contains("Parity")),
        "S4: a place name heads the sidebar (scene-named, as scenes are authored)"
    );
}

// ---------------------------------------------------------------------
// Lane P2 model gates: the sidebar's numbers are real sim
// state (decision D1=A), so they are asserted at the World
// level as well as on the grid.
// ---------------------------------------------------------------------

#[test]
fn sidebar_damage_lands_on_one_part_and_aggregate_follows() {
    use sim::world::{BP_HEAD, BP_TORSO};
    let (mut world, reg) = build_lab(None);
    let pid = world.player_id.expect("lab has a player");
    assert_eq!(world.player_parts, [100; 6], "parts start full");
    assert_eq!(world.player_speed(&reg), 100, "baseline avatar, light load");
    // One 30-point hit: exactly one part loses 30 (the
    // HIT_PART_WEIGHTS draw), the aggregate pool becomes the
    // parts' mean, and the wire frac follows the aggregate.
    assert!(!world.damage_entity(&reg, pid, 30), "the player never dies (no death state)");
    let hurt: Vec<i32> = world.player_parts.iter().copied().filter(|&h| h != 100).collect();
    assert_eq!(hurt, vec![70], "exactly one part took the hit: {:?}", world.player_parts);
    assert_eq!(world.current_hp(pid), 95, "aggregate = mean of parts (570/6)");
    // Head/torso at 0 is CDDA's death shape; the sim has no
    // death path, so the aggregate simply follows the parts
    // (and can never reach the floor while limbs are whole).
    world.player_parts[BP_HEAD] = 0;
    world.player_parts[BP_TORSO] = 0;
    world.refresh_player_aggregate(&reg);
    let sum: i32 = world.player_parts.iter().sum();
    assert_eq!(
        world.current_hp(pid),
        ((sum + 3) / 6).clamp(sim::world::PLAYER_HP_FLOOR, sim::world::PLAYER_MAX_HP),
        "aggregate = clamped mean of the parts"
    );
    assert!(world.current_hp(pid) > 0, "no death: the avatar persists");
}

#[test]
fn sidebar_speed_derives_from_legs_and_load() {
    use sim::world::{BP_L_LEG, BP_R_LEG};
    let (mut world, reg) = build_lab(None);
    // Legs: both at 0 -> (200 - 0)/8 = 25 penalty.
    world.player_parts[BP_L_LEG] = 0;
    world.player_parts[BP_R_LEG] = 0;
    assert_eq!(world.player_speed(&reg), 75, "leg penalty from real part state");
    world.player_parts[BP_L_LEG] = 100;
    world.player_parts[BP_R_LEG] = 100;
    assert_eq!(world.player_speed(&reg), 100, "healed legs restore baseline");
    // Load: stack rocks (657 g each in the P1 data) past the
    // Str-8 capacity (45 kg) and the speed must fall; the
    // sidebar must spell the same derived number.
    let rock = reg.id_of(Kind::Item, "rock");
    assert_ne!(rock, 0);
    for _ in 0..80 {
        world.carried_add(rock);
    }
    assert!(
        world.carried_weight_g(&reg) > world.weight_capacity_g(),
        "the load is genuinely over capacity ({} > {})",
        world.carried_weight_g(&reg),
        world.weight_capacity_g()
    );
    let speed = world.player_speed(&reg);
    assert!(speed < 100, "overweight slows the avatar: {speed}");
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(
        contains(&rows, &format!("Speed: {speed}")),
        "sidebar spells the derived speed"
    );
    assert!(contains(&rows, "Weight :"), "carried-weight line present");
}

#[test]
fn scene_stats_and_place_keys_reach_the_sidebar() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let text = std::fs::read_to_string(scene_path("parity_lab")).expect("scene file reads");
    let text = text.replacen(
        "name = \"parity_lab\"",
        "name = \"parity_lab\"\nplace = \"Parity Test Site\"\nstats = [10, 9, 8, 7]",
        1,
    );
    let scene = Scene::parse(&text).expect("scene with place/stats parses");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "Place: Parity Test Site"), "authored place name heads the sidebar");
    assert!(contains(&rows, "Str: 10"), "scene stats reach the stat block");
    assert!(contains(&rows, "Dex: 9"));
    assert!(contains(&rows, "Per: 7"));
    // Capacity follows Str (13 kg + 10 x 4 kg = 53 kg = 116.8
    // lbs — CDDA's own sidebar number for a Str-10 survivor).
    assert_eq!(world.weight_capacity_g(), 53_000);
    assert!(contains(&rows, "116.8 lbs"), "capacity line spells CDDA's figure");
}

/// The minimap's structural gate (map S5): no text-grid
/// parity oracle exists for glyph art, so this pins the
/// panel's structure against the pinned scene instead —
/// rect, centred `@`, glyphs for tiles the player can see,
/// blank for the never-seen, and window tracking on a step.
#[test]
fn sidebar_minimap_structure_and_tracking() {
    let (mut world, reg) = build_lab(None);
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    let char_at = |rows: &[String], x: usize, y: usize| -> char {
        rows[y].chars().nth(x).unwrap_or(' ')
    };
    // Sidebar left edge from the Place line; the minimap
    // block is cols sb+32..sb+46, rows 11..17 (CDDA's
    // placement beside the header lines).
    let place_row = row_of(&rows, "Place:").expect("place line");
    let sb = rows[place_row].find("Place:").expect("place col");
    assert_eq!(place_row, 11, "header block starts at the pinned row");
    let (cx, cy) = (sb + 39, 14);
    assert_eq!(char_at(&rows, cx, cy), '@', "player marker centred in the minimap");
    // The closed door on the player's own tile row +2 south:
    // tile (8,10) -> centre col, row 16.
    assert_eq!(char_at(&rows, cx, 16), '+', "door glyph south of the player");
    // The room's south wall (y=10) flanks the door: '#' at
    // tile (5,10) -> col cx-3, row 16.
    assert_eq!(char_at(&rows, cx - 3, 16), '#', "wall glyph in the minimap");
    // The tree at (20,8) is outside the room and has never
    // been seen: no forest glyph anywhere in the block.
    let mut block = String::new();
    for y in 11..=17 {
        for x in sb + 32..=sb + 46 {
            block.push(char_at(&rows, x, y));
        }
    }
    assert!(!block.contains('F'), "unseen tiles stay blank (no tree glyph): {block:?}");
    assert!(block.contains('@') && block.contains('#'), "minimap block is populated");
    // Step east and republish (gameplay turns send Deltas;
    // the UI frame republishes on refresh, the contract every
    // gameplay-grid assertion here uses): the window tracks —
    // the door glyph moves one column west relative to the
    // (still centred) '@'.
    drive(&mut world, &reg, "l");
    assert_eq!(world.player_pos(), Some([9, 8, 0]), "the step landed");
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert_eq!(char_at(&rows, cx, cy), '@', "player marker stays centred after a step");
    assert_eq!(char_at(&rows, cx - 1, 16), '+', "door glyph tracked one tile west");
}

/// Lane P6. CDDA log lines are timestamped and the dialog has a
/// filter (map L1/L3).
#[test]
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
fn main_menu_tab_bar_motd_and_tip() {
    let (mut world, reg) = build_lab(Some("main-menu"));
    world.refresh_ui(&reg).expect("refresh publishes");
    let rows = world.ui_grid().row_strings();
    assert!(contains(&rows, "[MOTD]"), "M1 tab");
    assert!(contains(&rows, "[New Game]"), "M1 tab");
    assert!(contains(&rows, "Tip of the day:"), "M5 tip line");
}

/// Lane P3 (data: P1) — LANDED. CDDA pickup rows carry
/// weight/volume and the selector has a capacity header
/// (map P2).
#[test]
fn pickup_weight_volume_columns() {
    let (mut world, reg) = build_lab(None);
    let rows = drive(&mut world, &reg, "hg");
    assert!(contains(&rows, "Weight (lbs):"), "P2 capacity header");
    assert!(contains(&rows, "ITEMS TO PICK UP"), "P3 selector section header");
}
