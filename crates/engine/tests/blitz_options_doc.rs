//! Slice 1B — Blitz integration, REDO of slice 1 (Joey 2026-12-07).
//!
//! Slice 1 is NOT done: the text-grid Options screen in menu-slice1 is
//! interim/fallback only. This slice IS the redo. Its acceptance is the
//! slice-1 gate (T-MNU) proven THROUGH the Blitz document and its input
//! forwarding — toggle flips the style, applies immediately, same cursor
//! row kept, persists for the session, per-menu overrides work, Classic
//! grid byte-identical — while the grid-path T-MNU keeps passing as the
//! fallback's proof (see `menu_equivalence_gate.rs`, untouched here).
//!
//! Status: the document half is proven here. The render half (Vello onto
//! the engine's wgpu device, composite after the 3D pass) is NO-GO on
//! this branch — current Blitz needs wgpu 30, the engine is on wgpu 24
//! (see `docs/blitz-slice-1b-go-no-go.md`). A failed go/no-go now means
//! slice 1 is BLOCKED and needs Joey's decision, not "fall back and move
//! on". Nothing here works around that: no second device, no wgpu change,
//! no `blitz-paint`/`anyrender` in the graph.
//!
//! What this file proves, headlessly and without wgpu:
//! - Step 1: a `blitz-dom` document builds from LIVE sim Options state
//!   (`options_html(&Ui)` mirrors `Ui::render_options`; stylesheet is
//!   the real asset `crates/engine/assets/menus/options.css`). No
//!   Dioxus, no webview, no window.
//! - Layout + hover + hit-test via `blitz-test-harness`: `pump()` runs
//!   style resolution and layout; `layout_rect` gives real boxes;
//!   `move_mouse_to` moves `hovered()`; `hit(x, y)` resolves a click
//!   point to the element.
//! - Input forwarding (prototype of the engine-side layer that will
//!   live in `client.rs` on the wgpu-30 retry): a Blitz click hit-tests
//!   the document, resolves to an Options row, and the sim receives the
//!   SAME `InputKind::MouseButton` input the grid menu's click on that
//!   row would have sent (`apply_options_click`, same rules path, same
//!   zero turn cost). Keyboard events fall through to the sim unchanged
//!   — the Options document has no text inputs to consume them.

use std::path::PathBuf;

use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_test_harness::{mouse_pointer_event, Harness};
use blitz_traits::events::UiEvent;
use blitz_traits::node_id::NodeId;
use keyboard_types::{Key, NamedKey};
use proto::{InputKind, InputT};
use sim::ui::{MenuId, MenuStyle, Ui};
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;

const OPTIONS_CSS: &str = include_str!("../assets/menus/options.css");

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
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

fn esc_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = KEY_ESCAPE;
    input.pressed = true;
    input
}

fn mouse_input(x: i32, y: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::MouseButton;
    input.mouse_x = x;
    input.mouse_y = y;
    input.pressed = true;
    input
}

/// Build the Options document's HTML from the live `Ui` state.
/// Same model as `render_options`: two radios, three override rows,
/// cursor index 0..5 (0 = Modern radio, 1 = Classic radio,
/// 2..4 = Inventory / Crafting / Character overrides).
fn options_html(ui: &Ui) -> String {
    let global = ui.menu_style();
    let mark = |style: MenuStyle| if global == style { "(*)" } else { "( )" };
    let sel = |row: usize| if ui.cursor() == row { " selected" } else { "" };
    let overrides: Vec<String> = MenuId::ALL
        .iter()
        .enumerate()
        .map(|(i, menu)| {
            let line = match ui.menu_override(*menu) {
                Some(style) => format!("{}: {}", menu.name(), style.name()),
                None => format!("{}: Default ({})", menu.name(), global.name()),
            };
            format!(
                r#"<div class="override-row{}" id="ov-{}">{}</div>"#,
                sel(i + 2),
                menu.name().to_ascii_lowercase(),
                line
            )
        })
        .collect();
    format!(
        r#"<!DOCTYPE html>
<html><head><style>{OPTIONS_CSS}</style></head>
<body><main id="options">
  <h1>Options / Interface</h1>
  <section id="menu-style"><h2>Menu style</h2>
    <div class="radio{}" id="modern-radio">{} Modern - search, tabs, preview, command palette</div>
    <p class="desc">Same actions as Classic. Nothing removed.</p>
    <div class="radio{}" id="classic-radio">{} Classic - menus exactly as in CDDA 0.I-1</div>
    <p class="desc">Parity layout, hotkeys and footers unchanged.</p>
    <p class="note">Applies immediately. No restart.</p>
  </section>
  <section id="overrides"><h2>Per-menu override:</h2>
{}
  </section>
  <footer>j/k move   Enter: select   t: Settings   Esc: back</footer>
</main></body></html>"#,
        sel(0),
        mark(MenuStyle::Modern),
        sel(1),
        mark(MenuStyle::Classic),
        overrides.join("\n"),
    )
}

fn build_options_document(ui: &Ui) -> HtmlDocument {
    HtmlDocument::from_html(&options_html(ui), DocumentConfig::default())
}

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    // NOTE: this test lives in crates/engine, but the scenes live in
    // crates/sim/scenes — unlike the sim tests, CARGO_MANIFEST_DIR
    // here is NOT the sim crate (one level up, not two).
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../sim/scenes/{name}.toml"))
}

/// Drive a world to the Options screen: main menu, `t` Settings tab,
/// Enter on the Options entry. Returns the world in UiState::Options.
fn open_options() -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.apply_input(&reg, &key_input('t'));
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::Options,
        "t + Enter opens the Options screen"
    );
    (world, reg)
}

/// The document contains the real rows for the live state.
fn assert_options_rows(doc: &HtmlDocument, global: MenuStyle) {
    assert!(
        doc.query_selector("#options").unwrap().is_some(),
        "options root"
    );
    assert!(
        doc.query_selector("#menu-style").unwrap().is_some(),
        "menu style section"
    );
    assert!(
        doc.query_selector("#modern-radio").unwrap().is_some(),
        "modern radio"
    );
    assert!(
        doc.query_selector("#classic-radio").unwrap().is_some(),
        "classic radio"
    );
    assert!(
        doc.query_selector("#overrides").unwrap().is_some(),
        "overrides section"
    );
    let rows = doc.query_selector_all(".override-row").unwrap();
    assert_eq!(rows.len(), 3, "three per-menu override rows");
    let root = doc.query_selector("#options").unwrap().unwrap();
    let html = doc.get_node(root).unwrap().outer_html();
    for token in [
        "Menu style",
        "Modern - search, tabs, preview, command palette",
        "Classic - menus exactly as in CDDA 0.I-1",
        "Applies immediately. No restart.",
        "Per-menu override:",
        "j/k move",
    ] {
        assert!(html.contains(token), "document text contains {token:?}");
    }
    // The override rows track the live global style.
    for name in ["Inventory", "Crafting", "Character"] {
        let token = format!("{name}: Default ({})", global.name());
        assert!(
            html.contains(&token),
            "override row tracks the global style: {token}"
        );
    }
}

#[test]
fn blitz_options_document_from_live_state() {
    let (world, _reg) = open_options();
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic);
    let doc = build_options_document(&world.ui);
    assert_options_rows(&doc, MenuStyle::Classic);
    // The Classic radio is marked selected; the Modern one is not.
    let html = doc
        .get_node(doc.query_selector("#options").unwrap().unwrap())
        .unwrap()
        .outer_html();
    assert!(
        html.contains("(*) Classic"),
        "Classic radio marked selected in the document"
    );
    assert!(
        html.contains("( ) Modern"),
        "Modern radio marked unselected in the document"
    );
}

#[test]
fn blitz_options_document_tracks_style_flip() {
    let (mut world, reg) = open_options();
    // Cursor starts on the Modern radio (row 0); Enter flips the style
    // in the sim, exactly as the grid menu's key path does.
    assert_eq!(world.ui.cursor(), 0, "Options cursor starts on Modern radio");
    world.apply_input(&reg, &enter_input());
    assert_eq!(
        world.ui.menu_style(),
        MenuStyle::Modern,
        "Enter on the Modern radio flips the style in the sim"
    );
    // Rebuilding the document from the flipped state tracks the flip.
    let doc = build_options_document(&world.ui);
    assert_options_rows(&doc, MenuStyle::Modern);
    let html = doc
        .get_node(doc.query_selector("#options").unwrap().unwrap())
        .unwrap()
        .outer_html();
    assert!(
        html.contains("(*) Modern"),
        "Modern radio marked selected after the flip"
    );
    assert!(
        html.contains("( ) Classic"),
        "Classic radio marked unselected after the flip"
    );
    assert!(
        html.contains("Inventory: Default (Modern)"),
        "override rows track the flipped global"
    );
}

// ---------------------------------------------------------------------
// Input-forwarding prototype (slice 1B redo).
//
// The engine-side layer (client.rs on the wgpu-30 retry) will do exactly
// this: a Blitz pointer event hit-tests the document; the hit element
// maps to an Options row; the sim receives the SAME MouseButton input the
// grid menu's click on that row would have sent. Keyboard events fall
// through to the sim unchanged — the Options document has no text inputs
// to consume them. Blitz is a renderer, not a second rules engine.
// ---------------------------------------------------------------------

/// Document selectors for the five selectable Options rows, in cursor
/// order (0 = Modern radio, 1 = Classic radio, 2..4 = overrides).
const OPTIONS_ROW_SELECTORS: [&str; 5] = [
    "#modern-radio",
    "#classic-radio",
    "#ov-inventory",
    "#ov-crafting",
    "#ov-character",
];

/// The grid rows those five rows live on — must match
/// `Ui::OPTIONS_SELECT_ROWS` ([5, 8, 14, 15, 16]). The forwarding layer
/// translates a document hit into the grid click for that row.
const OPTIONS_GRID_ROWS: [usize; 5] = [5, 8, 14, 15, 16];

/// Map a hit node to the Options row it belongs to. A hit can land on a
/// text node inside the row, so walk up to the row element.
fn blitz_hit_row(harness: &Harness, mut node: NodeId) -> Option<usize> {
    for _ in 0..4 {
        for (i, sel) in OPTIONS_ROW_SELECTORS.iter().enumerate() {
            if harness.query(sel) == Some(node) {
                return Some(i);
            }
        }
        let doc = harness.base();
        let parent = doc.get_node(node)?.parent_node()?.id;
        drop(doc);
        node = parent;
    }
    None
}

/// Forward a Blitz click at document point (x, y) to the sim: the click
/// goes through the document's real event pipeline first (and must
/// dispatch a `click` DOM event), then the hit element resolves to an
/// Options row and the sim receives the grid menu's click input for
/// that row. Returns the row index, or None if the point hit no row.
fn forward_blitz_click(
    world: &mut World,
    reg: &DefRegistry,
    harness: &mut Harness,
    x: f32,
    y: f32,
) -> Option<usize> {
    let ev = mouse_pointer_event(x, y);
    let recorded = harness.dispatch_recorded([
        UiEvent::PointerDown(ev.clone()),
        UiEvent::PointerUp(ev),
    ]);
    harness.pump();
    assert!(
        recorded.iter().any(|e| e == "click"),
        "document dispatches a click DOM event, got {recorded:?}"
    );
    let hit = harness.hit(x, y)?;
    let row = blitz_hit_row(harness, hit.node_id)?;
    let layout = world.ui.layout();
    let px = 5 * layout.cell_w as i32;
    let py = OPTIONS_GRID_ROWS[row] as i32 * layout.cell_h as i32
        + layout.cell_h as i32 / 2;
    world.apply_input(reg, &mouse_input(px, py));
    Some(row)
}

/// Forward a Blitz key event to the sim unchanged: the key goes to the
/// document first (nothing on this screen consumes keys), then the sim
/// receives the same key input the winit path would have built.
fn forward_blitz_key(
    world: &mut World,
    reg: &DefRegistry,
    harness: &mut Harness,
    key: Key,
) -> bool {
    harness.press(key.clone());
    let input = match &key {
        Key::Character(s) if s.len() == 1 => key_input(s.chars().next().unwrap()),
        Key::Named(NamedKey::Enter) => enter_input(),
        Key::Named(NamedKey::Escape) => esc_input(),
        _ => return false,
    };
    world.apply_input(reg, &input);
    true
}

/// The slice-1 gate (T-MNU) driven THROUGH the Blitz document:
/// layout is real, hover follows the mouse, a click on the Modern radio
/// flips the style, override rows cycle, keys keep working, and the
/// style persists — same assertions as `t_mnu_menu_style_control`,
/// with the document as the input surface instead of the grid.
#[test]
fn blitz_options_hover_click_drive_sim() {
    let (mut world, reg) = open_options();
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic);
    let mut harness = Harness::from_html(&options_html(&world.ui));

    // (a) Layout is real: boxes exist, stacked in document order.
    let modern = harness.layout_rect("#modern-radio");
    let classic = harness.layout_rect("#classic-radio");
    let inv = harness.layout_rect("#ov-inventory");
    assert!(
        modern.width > 0.0 && modern.height > 0.0,
        "Modern radio has a box: {modern:?}"
    );
    assert!(
        classic.y > modern.y,
        "Classic radio below Modern: {modern:?} vs {classic:?}"
    );
    assert!(
        inv.y > classic.y,
        "override rows below the radios: {classic:?} vs {inv:?}"
    );
    assert!(
        harness.text_content("#modern-radio").contains("Modern"),
        "radio text is the live row text"
    );

    // (b) Hover follows the mouse in the document.
    let (mx, my) = harness.center_of("#modern-radio");
    harness.move_mouse_to(mx, my);
    assert_eq!(
        harness.hovered(),
        harness.query("#modern-radio"),
        "hover lands on the Modern radio"
    );
    let (cx, cy) = harness.center_of("#ov-crafting");
    harness.move_mouse_to(cx, cy);
    assert_eq!(
        harness.hovered(),
        harness.query("#ov-crafting"),
        "hover moves to the Crafting override"
    );

    // (c) Click on the Modern radio, through the document, flips the style.
    let row = forward_blitz_click(&mut world, &reg, &mut harness, mx, my);
    assert_eq!(row, Some(0), "click hit the Modern radio row");
    assert_eq!(
        world.ui.menu_style(),
        MenuStyle::Modern,
        "Blitz click flips the style in the sim (same world effect as Enter)"
    );
    assert_eq!(world.ui.cursor(), 0, "cursor row kept across the toggle");
    let doc = build_options_document(&world.ui);
    assert_options_rows(&doc, MenuStyle::Modern);

    // (d) Override cycle via clicks. The grid click rule: a click on a
    // different row only moves the cursor; a second click on the same
    // row activates it — the forwarding inherits this exactly.
    let mut harness = Harness::from_html(&options_html(&world.ui));
    let (ix, iy) = harness.center_of("#ov-inventory");
    let row = forward_blitz_click(&mut world, &reg, &mut harness, ix, iy);
    assert_eq!(row, Some(2), "click hit the Inventory override row");
    assert_eq!(world.ui.cursor(), 2, "first click moves the cursor");
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        None,
        "first click does not cycle the override"
    );
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, ix, iy),
        Some(2),
        "second click still hits the Inventory override row"
    );
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        Some(MenuStyle::Modern),
        "second click cycles the override to Modern"
    );
    // Override wins over the global: flip the global to Classic and the
    // Inventory override still renders Modern.
    let (kx, ky) = harness.center_of("#classic-radio");
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, kx, ky),
        Some(1),
        "click hits the Classic radio row"
    );
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, kx, ky),
        Some(1),
        "second click still hits the Classic radio row"
    );
    assert_eq!(
        world.ui.menu_style(),
        MenuStyle::Classic,
        "clicking the Classic radio flips the global back"
    );
    assert_eq!(
        world.ui.effective_menu_style(MenuId::Inventory),
        MenuStyle::Modern,
        "override wins over the global"
    );
    let doc = build_options_document(&world.ui);
    let html = doc
        .get_node(doc.query_selector("#options").unwrap().unwrap())
        .unwrap()
        .outer_html();
    assert!(
        html.contains("Inventory: Modern"),
        "document shows the winning override, not the global: {html}"
    );
    // Finish the cycle: Modern -> Classic -> Default.
    let mut harness = Harness::from_html(&options_html(&world.ui));
    let (ix, iy) = harness.center_of("#ov-inventory");
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, ix, iy),
        Some(2),
        "click hits the Inventory override row"
    );
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, ix, iy),
        Some(2),
        "second click still hits the Inventory override row"
    );
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        Some(MenuStyle::Classic),
        "override cycles to Classic"
    );
    // Finish the cycle: one more click on the same row activates
    // immediately (the cursor is already there) — Classic -> Default.
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, ix, iy),
        Some(2),
        "click still hits the Inventory override row"
    );
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        None,
        "override cycles back to Default"
    );
    assert_eq!(
        world.ui.effective_menu_style(MenuId::Inventory),
        MenuStyle::Classic,
        "Default override follows the global again"
    );

    // (e) Keyboard through the document: 'j' moves the cursor, Esc
    // backs out to the MainMenu Settings tab.
    let mut harness = Harness::from_html(&options_html(&world.ui));
    let before = world.ui.cursor();
    assert!(
        forward_blitz_key(&mut world, &reg, &mut harness, Key::Character("j".into())),
        "'j' forwards to the sim"
    );
    assert_eq!(
        world.ui.cursor(),
        (before + 1) % 5,
        "'j' moves the Options cursor"
    );
    assert!(
        forward_blitz_key(
            &mut world,
            &reg,
            &mut harness,
            Key::Named(NamedKey::Escape)
        ),
        "Esc forwards to the sim"
    );
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::MainMenu,
        "Esc backs out of Options"
    );

    // (f) The style persists for the session: reopen Options and the
    // document still shows the flipped state (global Classic, no
    // overrides — the state the clicks above left it in).
    world.apply_input(&reg, &key_input('t'));
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::Options);
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic);
    let doc = build_options_document(&world.ui);
    assert_options_rows(&doc, MenuStyle::Classic);
}

/// Classic is untouched by a Blitz round-trip: flip Modern via the
/// document and back to Classic, and the grid the sim publishes for the
/// Options screen is byte-identical to a fresh world's. (The Classic
/// inventory byte-identical assertion lives in grid-path T-MNU; this is
/// the Blitz side of the same guarantee.)
#[test]
fn blitz_options_classic_untouched_by_blitz_roundtrip() {
    let (mut world, reg) = open_options();
    let mut harness = Harness::from_html(&options_html(&world.ui));
    let (mx, my) = harness.center_of("#modern-radio");
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, mx, my),
        Some(0),
        "click hits the Modern radio row"
    );
    assert_eq!(world.ui.menu_style(), MenuStyle::Modern);
    let (kx, ky) = harness.center_of("#classic-radio");
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, kx, ky),
        Some(1),
        "click hits the Classic radio row"
    );
    assert_eq!(
        forward_blitz_click(&mut world, &reg, &mut harness, kx, ky),
        Some(1),
        "second click still hits the Classic radio row"
    );
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic);
    let rows_after = world.ui_grid().row_strings();

    let (fresh, _) = open_options();
    let rows_fresh = fresh.ui_grid().row_strings();
    assert_eq!(
        rows_after, rows_fresh,
        "Blitz round-trip leaves the published grid byte-identical"
    );
    // And the untouched world never saw Blitz at all: same grid again
    // from a second fresh world (guards against the first comparison
    // passing by both sides being equally dirty).
    let (fresh2, _) = open_options();
    assert_eq!(
        rows_after,
        fresh2.ui_grid().row_strings(),
        "grid is a pure function of sim state, not of Blitz"
    );
}
