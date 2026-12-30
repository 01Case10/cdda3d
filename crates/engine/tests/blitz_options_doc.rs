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
//! Status: RETRY on wgpu 30 (see `docs/blitz-slice-1b-go-no-go.md` §8).
//! The document half is proven here; the render half now lands too —
//! `blitz-paint` + `anyrender_vello_gpu` render the document onto the
//! engine's own wgpu device (`engine::blitz_menu::BlitzMenuRenderer`)
//! and the texture composites after the 3D pass through the ui-share
//! `UiPass::draw_view`. No second device, no wgpu change.
//!
//! What this file proves, headlessly:
//! - Step 1: a `blitz-dom` document builds from LIVE sim Options state
//!   (`engine::blitz_menu::options_html` mirrors `Ui::render_options`;
//!   stylesheet is the real asset `crates/engine/assets/menus/options.css`).
//!   No Dioxus, no webview, no window.
//! - Layout + hover + hit-test via `blitz-test-harness`: `pump()` runs
//!   style resolution and layout; `layout_rect` gives real boxes;
//!   `move_mouse_to` moves `hovered()`; `hit(x, y)` resolves a click
//!   point to the element.
//! - Input forwarding: a Blitz click hit-tests the document, resolves
//!   to an Options row, and the sim receives the SAME
//!   `InputKind::MouseButton` input the grid menu's click on that row
//!   would have sent (`apply_options_click`, same rules path, same zero
//!   turn cost). Keyboard events fall through to the sim unchanged —
//!   the Options document has no text inputs to consume them. The
//!   production forwarding in `engine::blitz_menu` is exercised
//!   directly in `blitz_options_lib_click_forwarding`.
//! - Step 2/3 (retry): `blitz_options_renders_to_texture` renders the
//!   document on a lavapipe device and reads back real pixels — panel
//!   background, text colors, transparent surround (the 3D world shows
//!   through where the panel is not).

use std::path::PathBuf;

use blitz_html::HtmlDocument;
use blitz_test_harness::{mouse_pointer_event, Harness};
use blitz_traits::events::UiEvent;
use blitz_traits::node_id::NodeId;
use engine::blitz_menu;
use keyboard_types::{Key, NamedKey};
use proto::{
    InputKind, InputT, MessageT, VideoRequestKind, VideoResolutionT, VideoSettingsRequestT,
    VideoStateT, WindowMode,
};
use sim::ui::{MenuId, MenuStyle};
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;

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
    // Three override rows; the nine video rows and the
    // Modern UI (real game) row (F0) carry their own
    // class since slice 3 templated the Video section.
    let rows = doc.query_selector_all(".override-row").unwrap();
    assert_eq!(rows.len(), 3, "three override rows");
    let video_rows = doc.query_selector_all(".video-row").unwrap();
    assert_eq!(video_rows.len(), 10, "nine video rows + Modern UI row");
    assert!(
        doc.query_selector("#ui-publish").unwrap().is_some(),
        "Modern UI (real game) row"
    );
    assert!(
        doc.query_selector("#video").unwrap().is_some(),
        "video section"
    );
    assert!(
        doc.query_selector("#video-mode").unwrap().is_some(),
        "video mode row"
    );
    assert!(
        doc.query_selector("#video-resolution").unwrap().is_some(),
        "video resolution row"
    );
    assert!(
        doc.query_selector("#video-ao").unwrap().is_some(),
        "video ambient occlusion row"
    );
    assert!(
        doc.query_selector("#video-aa").unwrap().is_some(),
        "video anti-aliasing row"
    );
    assert!(
        doc.query_selector("#video-live-emitters").unwrap().is_some(),
        "video live light emitters row"
    );
    assert!(
        doc.query_selector("#video-first-person").unwrap().is_some(),
        "video first person row"
    );
    assert!(
        doc.query_selector("#video-show-held-item").unwrap().is_some(),
        "video show held item row"
    );
    assert!(
        doc.query_selector("#video-control-scheme").unwrap().is_some(),
        "video control scheme row"
    );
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
    let doc = blitz_menu::build_options_document(&world.ui, 800, 600);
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
    let doc = blitz_menu::build_options_document(&world.ui, 800, 600);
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

/// Map a hit node to the Options row it belongs to. A hit can land on a
/// text node inside the row, so walk up to the row element. Row
/// selectors come from the production module, so the test and the
/// live loop can never disagree about which element is which row.
fn blitz_hit_row(harness: &Harness, mut node: NodeId) -> Option<usize> {
    for _ in 0..4 {
        for (i, sel) in blitz_menu::OPTIONS_ROW_SELECTORS.iter().enumerate() {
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
    // Same grid click the production forwarding sends (same row ->
    // same MouseButton input -> same rules path).
    let input = blitz_menu::grid_click_input(world, row);
    world.apply_input(reg, &input);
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
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));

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
    let doc = blitz_menu::build_options_document(&world.ui, 800, 600);
    assert_options_rows(&doc, MenuStyle::Modern);

    // (d) Override cycle via clicks. The grid click rule: a click on a
    // different row only moves the cursor; a second click on the same
    // row activates it — the forwarding inherits this exactly.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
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
    let doc = blitz_menu::build_options_document(&world.ui, 800, 600);
    let html = doc
        .get_node(doc.query_selector("#options").unwrap().unwrap())
        .unwrap()
        .outer_html();
    assert!(
        html.contains("Inventory: Modern"),
        "document shows the winning override, not the global: {html}"
    );
    // Finish the cycle: Modern -> Classic -> Default.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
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
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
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
    let doc = blitz_menu::build_options_document(&world.ui, 800, 600);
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
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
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

/// The PRODUCTION forwarding (`engine::blitz_menu`) driven directly
/// on a real document — no harness: row centers come from the
/// harness layout (same HTML, same 800x600 viewport, so the boxes
/// match), then the lib's own hit/forward path flips the sim.
/// This is the code the live loop will call; the harness test above
/// proves the same behaviour through the DOM event pipeline.
#[test]
fn blitz_options_lib_click_forwarding() {
    let (mut world, reg) = open_options();
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic);
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (mx, my) = harness.center_of("#modern-radio");
    let (ix, iy) = harness.center_of("#ov-inventory");
    drop(harness);

    let mut doc = blitz_menu::build_options_document(&world.ui, 800, 600);
    // Hover: the lib's hit path resolves the Crafting row and the
    // document's hover state follows.
    let craft = {
        let mut harness2 = Harness::from_html(&blitz_menu::options_html(&world.ui));
        let c = harness2.center_of("#ov-crafting");
        drop(harness2);
        c
    };
    let hovered = blitz_menu::row_at_point(&mut doc, craft.0, craft.1);
    assert_eq!(hovered, Some(3), "hover over Crafting resolves row 3");
    let hover_node = doc.get_hover_node_id();
    assert_eq!(
        hover_node,
        doc.query_selector("#ov-crafting").unwrap(),
        "document hover node is the Crafting row"
    );

    // Click the Modern radio through the production path.
    let row = blitz_menu::forward_blitz_click(&mut world, &reg, &mut doc, mx, my);
    assert_eq!(row, Some(0), "lib click hits the Modern radio row");
    assert_eq!(
        world.ui.menu_style(),
        MenuStyle::Modern,
        "lib click flips the style in the sim"
    );
    // Cursor row kept across the toggle (row 0 both before and after).
    assert_eq!(world.ui.cursor(), 0, "cursor row kept across the toggle");

    // Click the Inventory override row: the FIRST click only moves
    // the cursor there (grid click semantics — same as the harness
    // test), the SECOND click cycles Default -> Modern.
    let row = blitz_menu::forward_blitz_click(&mut world, &reg, &mut doc, ix, iy);
    assert_eq!(row, Some(2), "lib click hits the Inventory override row");
    assert_eq!(world.ui.cursor(), 2, "first click moves the cursor to the row");
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        None,
        "first click does not cycle the override"
    );
    let row = blitz_menu::forward_blitz_click(&mut world, &reg, &mut doc, ix, iy);
    assert_eq!(row, Some(2), "second click still hits the Inventory override row");
    assert_eq!(
        world.ui.menu_override(MenuId::Inventory),
        Some(MenuStyle::Modern),
        "override cycles Default -> Modern"
    );
}

/// Step 2/3 (retry): render the Options document on a real wgpu
/// device (lavapipe here) and read back pixels. The assertions are
/// about the rendered texture, not about a texture existing:
/// the panel background (#121218) is present, text colors are
/// present, and a large fraction of the texture is transparent —
/// the 3D world shows through where the panel is not. Failing-first:
/// before the retry's renderer existed this test could not run at
/// all (no `BlitzMenuRenderer` to construct).
#[test]
fn blitz_options_renders_to_texture() {
    let (world, _reg) = open_options();
    let (w, h) = (800u32, 600u32);
    let mut doc = blitz_menu::build_options_document(&world.ui, w, h);

    let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(instance_desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("lavapipe adapter");
    let features = adapter.features()
        & (wgpu::Features::CLEAR_TEXTURE | wgpu::Features::PIPELINE_CACHE);
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            default_queue: wgpu::QueueDescriptor { label: None },
            label: Some("blitz-render-test-device"),
            required_features: features,
            required_limits: wgpu::Limits::default(),
            memory_hints: Default::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            trace: wgpu::Trace::Off,
        },
    ))
    .expect("device");
    let mut renderer = blitz_menu::BlitzMenuRenderer::new(&instance, &adapter, &device, &queue, w, h)
        .expect("BlitzMenuRenderer on the test device");
    renderer.render(&mut doc).expect("render Options document");
    let (img, distinct) =
        engine::frame::readback_rgba(&device, &queue, renderer.texture(), (w, h))
            .expect("readback of the rendered Blitz texture");
    assert!(
        distinct > 50,
        "rendered texture carries real content, got {distinct} distinct colors"
    );
    let mut panel = 0usize;
    let mut text = 0usize;
    let mut transparent = 0usize;
    for px in img.pixels() {
        let [r, g, b, a] = px.0;
        if a == 0 {
            transparent += 1;
        } else if (r, g, b) == (0x12, 0x12, 0x18) {
            panel += 1;
        } else if (r, g, b) == (0xd2, 0xd2, 0xc8)
            || (r, g, b) == (0x5a, 0xb4, 0xff)
            || (r, g, b) == (0x78, 0xdc, 0x8c)
            || (r, g, b) == (0x96, 0x96, 0x8e)
        {
            text += 1;
        }
    }
    let total = (w * h) as usize;
    assert!(
        panel > total / 20,
        "panel background present: {panel}/{total} px"
    );
    assert!(text > 100, "text-colored pixels present: {text}");
    // Bound lowered from total/3 in the AO-modes lane
    // (third video row), then total/4 in the TAA lane
    // (fourth row, Anti-aliasing), then total/5, and
    // now total/7 in the live-emitters Options-row lane
    // (fifth row + its two-line detail): measured
    // 78224/480000 transparent at 800x600, panel still
    // fits with surround (verified in the lane's
    // 1280x800 Modern capture).
    assert!(
        transparent > total / 7,
        "transparent surround (world shows through): {transparent}/{total} px"
    );
}

/// Click a video row through the document and capture the
/// messages the sim publishes for that click — a queued
/// pick rides first in `ui_messages`, so `apply_input`'s
/// return is where the VideoSettingsRequest is observed
/// (the shared `forward_blitz_click` discards it).
fn click_row_msgs(
    world: &mut World,
    reg: &DefRegistry,
    harness: &mut Harness,
    selector: &str,
) -> (Option<usize>, Vec<MessageT>) {
    let (x, y) = harness.center_of(selector);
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
    let hit = harness.hit(x, y).expect("click point hits the document");
    let row = blitz_hit_row(harness, hit.node_id);
    let Some(row) = row else {
        return (None, Vec::new());
    };
    let input = blitz_menu::grid_click_input(world, row);
    let msgs = world.apply_input(reg, &input);
    (Some(row), msgs)
}

fn click_video_row(
    world: &mut World,
    reg: &DefRegistry,
    harness: &mut Harness,
    selector: &str,
) -> (Option<usize>, Option<VideoSettingsRequestT>) {
    let (row, msgs) = click_row_msgs(world, reg, harness, selector);
    let request = msgs.into_iter().find_map(|m| match m {
        MessageT::VideoSettingsRequest(req) => Some(*req),
        _ => None,
    });
    (row, request)
}

/// A VideoState echo as the engine sends it after handshake
/// (slice 2): Windowed at 1920x1080 on a 2560x1440 monitor.
fn video_echo(mode: WindowMode) -> VideoStateT {
    let res = |width: u32, height: u32, refresh_millihertz: u32| {
        let mut r = VideoResolutionT::default();
        r.width = width;
        r.height = height;
        r.refresh_millihertz = refresh_millihertz;
        r
    };
    let mut state = VideoStateT::default();
    state.mode = mode;
    state.resolution = Some(Box::new(res(1920, 1080, 144_000)));
    state.resolutions = Some(vec![
        res(2560, 1440, 144_000),
        res(1920, 1080, 144_000),
        res(1280, 720, 60_000),
    ]);
    state.native_resolution = Some(Box::new(res(2560, 1440, 144_000)));
    state.ao = proto::AoMode::RayTraced;
    state.aa = proto::AaMode::Off;
    state.live_emitters = proto::LiveEmittersMode::On;
    state.wall_panels = proto::WallPanelsMode::Off;
    state.first_person = proto::FirstPersonMode::Off;
    state.show_held_item = proto::HeldItemMode::On;
    state.control_scheme = proto::ControlSchemeMode::Classic;
    state
}

fn options_html_of(world: &World) -> String {
    let doc = blitz_menu::build_options_document(&world.ui, 800, 600);
    doc.get_node(doc.query_selector("#options").unwrap().unwrap())
        .unwrap()
        .outer_html()
}

/// Slice 3: the Video section shows the engine-confirmed
/// values from the MenuView payload, and clicking each video
/// row forwards the same grid click (same sim rules path):
/// first click moves the cursor, second cycles and queues a
/// VideoSettingsRequest while the row keeps showing the
/// confirmed value until the echo. In Borderless the
/// resolution row renders disabled with the native size and
/// clicking it queues nothing.
#[test]
fn blitz_options_video_rows_from_echo_and_clicks() {
    let (mut world, reg) = open_options();
    world.ui.apply_video_state(&video_echo(WindowMode::Windowed));
    // F0: the engine's UiStyleRequest echo confirms
    // publish Off (the default), as live.
    let mut style_req = proto::UiStyleRequestT::default();
    style_req.ui_publish = false;
    style_req.global_style = proto::MenuStyle::Classic;
    world.ui.apply_ui_style_request(&style_req);
    let html = options_html_of(&world);
    for token in [
        "Video",
        "Modern UI (real game)",
        "Window mode",
        "Windowed",
        "Resolution",
        "1920x1080",
        "Physical pixels.",
        "Ambient occlusion",
        "Ray-traced",
        "Anti-aliasing",
        "Off",
        "Live light emitters",
        "On",
        "Wall panels (fine walls)",
        "Experimental: inset fine wall panels",
    ] {
        assert!(html.contains(token), "video section shows {token:?}: {html}");
    }
    assert!(
        !html.contains("video-row disabled") && !html.contains("video-row selected disabled"),
        "all video rows enabled in Windowed: {html}"
    );

    // Click the Window mode row through the document.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-mode");
    assert_eq!(row, Some(5), "click hits the Window mode row");
    assert_eq!(world.ui.cursor(), 5, "first click moves the cursor");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-mode");
    assert_eq!(row, Some(5), "second click still hits the Window mode row");
    let request = request.expect("second click queues a VideoSettingsRequest");
    assert_eq!(
        request.mode,
        WindowMode::Borderless,
        "click cycles Windowed -> Borderless"
    );
    // Unconfirmed pick is never displayed: still Windowed
    // until the engine echo lands.
    let html = options_html_of(&world);
    assert!(
        html.contains("Windowed") && !html.contains("Borderless"),
        "row holds the confirmed value before the echo: {html}"
    );

    // Engine echoes Borderless: mode row updates, resolution
    // row renders disabled showing the native size (D2).
    world.ui.apply_video_state(&video_echo(WindowMode::Borderless));
    let html = options_html_of(&world);
    assert!(html.contains("Borderless"), "echo updates mode row: {html}");
    assert!(
        html.contains("native 2560x1440"),
        "disabled resolution row shows native size: {html}"
    );
    assert!(
        html.contains("disabled") && html.contains("video-resolution"),
        "resolution row carries the disabled class in Borderless: {html}"
    );

    // Clicking the disabled resolution row queues nothing.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, _) = click_video_row(&mut world, &reg, &mut harness, "#video-resolution");
    assert_eq!(row, Some(6), "click hits the Resolution row");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-resolution");
    assert_eq!(row, Some(6), "second click still hits the Resolution row");
    assert!(
        request.is_none(),
        "disabled resolution row queues no request"
    );

    // Back in Windowed, the resolution row cycles: click
    // queues the next size down the list (slice-2 direction).
    world.ui.apply_video_state(&video_echo(WindowMode::Windowed));
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    // Cursor is already on the resolution row, so one click
    // activates it.
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-resolution");
    assert_eq!(row, Some(6), "click hits the Resolution row");
    let request = request.expect("resolution click queues a VideoSettingsRequest");
    let picked = request.resolution.expect("request carries a resolution");
    assert_eq!(
        (picked.width, picked.height),
        (1280, 720),
        "click cycles 1920x1080 down to 1280x720"
    );
    assert_eq!(
        request.ao,
        proto::AoMode::RayTraced,
        "resolution pick carries the current AO"
    );

    // AO row (AO-modes lane): first click moves the
    // cursor, second cycles Ray-traced -> Base and queues
    // the pick carrying the current mode/resolution; the
    // row holds Ray-traced until the echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-ao");
    assert_eq!(row, Some(7), "click hits the Ambient occlusion row");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-ao");
    assert_eq!(row, Some(7), "second click still hits the AO row");
    let request = request.expect("AO click queues a VideoSettingsRequest");
    assert_eq!(request.ao, proto::AoMode::Base, "click cycles Ray-traced -> Base");
    assert_eq!(request.mode, WindowMode::Windowed);
    let html = options_html_of(&world);
    assert!(
        html.contains("Ray-traced"),
        "AO row holds the confirmed value before the echo: {html}"
    );

    // AA row (TAA lane): first click moves the cursor,
    // second toggles Off -> TAA and queues the pick
    // carrying the current mode/AO; the row holds Off
    // until the echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-aa");
    assert_eq!(row, Some(8), "click hits the Anti-aliasing row");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-aa");
    assert_eq!(row, Some(8), "second click still hits the AA row");
    let request = request.expect("AA click queues a VideoSettingsRequest");
    assert_eq!(request.aa, proto::AaMode::Taa, "click toggles Off -> TAA");
    assert_eq!(request.mode, WindowMode::Windowed);
    assert_eq!(
        request.ao,
        proto::AoMode::RayTraced,
        "AA pick carries the current AO"
    );
    let html = options_html_of(&world);
    assert!(
        html.contains("Anti-aliasing"),
        "AA row present before the echo: {html}"
    );

    // Live light emitters row (Options-row lane,
    // 2026-12-26): first click moves the cursor, second
    // toggles On -> Off and queues the pick carrying the
    // current mode/AO/AA; the row holds On until the echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-live-emitters");
    assert_eq!(row, Some(9), "click hits the Live light emitters row");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-live-emitters");
    assert_eq!(row, Some(9), "second click still hits the Live light emitters row");
    let request = request.expect("live-emitters click queues a VideoSettingsRequest");
    assert_eq!(
        request.live_emitters,
        proto::LiveEmittersMode::Off,
        "click toggles On -> Off"
    );
    assert_eq!(request.mode, WindowMode::Windowed);
    assert_eq!(
        request.ao,
        proto::AoMode::RayTraced,
        "live-emitters pick carries the current AO"
    );
    assert_eq!(
        request.aa,
        proto::AaMode::Off,
        "live-emitters pick carries the current AA"
    );
    let html = options_html_of(&world);
    assert!(
        html.contains("Live light emitters"),
        "live-emitters row present before the echo: {html}"
    );

    // Wall panels row (wall-line menu lane,
    // 2026-12-29): first click moves the cursor, second
    // toggles Off -> On and queues the pick carrying
    // the current mode/AO/AA/emitters; the row holds
    // Off until the echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-wall-panels");
    assert_eq!(row, Some(10), "click hits the Wall panels row");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-wall-panels");
    assert_eq!(row, Some(10), "second click still hits the Wall panels row");
    let request = request.expect("wall-panels click queues a VideoSettingsRequest");
    assert_eq!(
        request.wall_panels,
        proto::WallPanelsMode::On,
        "click toggles Off -> On"
    );
    assert_eq!(request.mode, WindowMode::Windowed);
    assert_eq!(
        request.live_emitters,
        proto::LiveEmittersMode::On,
        "wall-panels pick carries the current live-emitters setting"
    );
    let html = options_html_of(&world);
    assert!(
        html.contains("Wall panels (fine walls)"),
        "wall-panels row present before the echo: {html}"
    );

    // First person row (first-person plan Phase 3):
    // first click moves the cursor, second toggles
    // Off -> On and queues the pick carrying the
    // current mode/wall-panels; the row holds Off
    // until the echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-first-person");
    assert_eq!(row, Some(11), "click hits the First person row");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-first-person");
    assert_eq!(row, Some(11), "second click still hits the First person row");
    let request = request.expect("first-person click queues a VideoSettingsRequest");
    assert_eq!(
        request.first_person,
        proto::FirstPersonMode::On,
        "click toggles Off -> On"
    );
    assert_eq!(request.mode, WindowMode::Windowed);
    assert_eq!(
        request.wall_panels,
        proto::WallPanelsMode::Off,
        "first-person pick carries the confirmed wall-panels setting"
    );
    let html = options_html_of(&world);
    assert!(
        html.contains("First person"),
        "first-person row present before the echo: {html}"
    );

    // Show held item row (held-item plan Version 1
    // item 6): first click moves the cursor, second
    // toggles On -> Off and queues the pick carrying
    // the current mode/first-person; the row holds On
    // until the echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-show-held-item");
    assert_eq!(row, Some(12), "click hits the Show held item row");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-show-held-item");
    assert_eq!(row, Some(12), "second click still hits the Show held item row");
    let request = request.expect("show-held-item click queues a VideoSettingsRequest");
    assert_eq!(
        request.show_held_item,
        proto::HeldItemMode::Off,
        "click toggles On -> Off"
    );
    assert_eq!(request.mode, WindowMode::Windowed);
    assert_eq!(
        request.first_person,
        proto::FirstPersonMode::Off,
        "show-held-item pick carries the confirmed first-person setting"
    );
    let html = options_html_of(&world);
    assert!(
        html.contains("Show held item"),
        "show-held-item row present before the echo: {html}"
    );

    // Control scheme row (first-person plan Phase 3b):
    // first click moves the cursor, second toggles
    // Classic -> WASD and queues the pick carrying the
    // current mode/first-person; the row holds Classic
    // until the echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-control-scheme");
    assert_eq!(row, Some(13), "click hits the Control scheme row");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-control-scheme");
    assert_eq!(row, Some(13), "second click still hits the Control scheme row");
    let request = request.expect("control-scheme click queues a VideoSettingsRequest");
    assert_eq!(
        request.control_scheme,
        proto::ControlSchemeMode::Wasd,
        "click toggles Classic -> WASD"
    );
    assert_eq!(request.mode, WindowMode::Windowed);
    assert_eq!(
        request.first_person,
        proto::FirstPersonMode::Off,
        "control-scheme pick carries the confirmed first-person setting"
    );
    assert_eq!(
        request.show_held_item,
        proto::HeldItemMode::On,
        "control-scheme pick carries the confirmed show-held-item setting"
    );
    let html = options_html_of(&world);
    assert!(
        html.contains("Control scheme"),
        "control-scheme row present before the echo: {html}"
    );

    // Modern UI (real game) row (F0): first click moves
    // the cursor, second toggles Off -> On and queues a
    // UiStyleRequest pick; the row holds Off until the
    // engine echo.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, msgs) = click_row_msgs(&mut world, &reg, &mut harness, "#ui-publish");
    assert_eq!(row, Some(14), "click hits the Modern UI row");
    assert!(
        !msgs.iter().any(|m| matches!(m, MessageT::UiStyleRequest(_))),
        "first click queues no pick"
    );
    let (row, msgs) = click_row_msgs(&mut world, &reg, &mut harness, "#ui-publish");
    assert_eq!(row, Some(14), "second click still hits the Modern UI row");
    let pick = msgs
        .into_iter()
        .find_map(|m| match m {
            MessageT::UiStyleRequest(req) => Some(*req),
            _ => None,
        })
        .expect("ui-publish click queues a UiStyleRequest pick");
    assert!(pick.ui_publish, "click toggles publish Off -> On");
    let html = options_html_of(&world);
    assert!(
        html.contains("Modern UI (real game)"),
        "ui-publish row present before the echo: {html}"
    );
}

/// Slice 3: before any VideoState echo (fixture session, fork
/// without the message) all video rows render disabled with
/// "not available in this session" — never invented values —
/// and clicking them queues nothing.
#[test]
fn blitz_options_video_rows_disabled_before_echo() {
    let (mut world, reg) = open_options();
    let html = options_html_of(&world);
    assert_eq!(
        html.matches("not available in this session").count(),
        10,
        "all video rows + Modern UI row say not available: {html}"
    );
    assert_eq!(
        html.matches("disabled").count(),
        10,
        "all video rows + Modern UI row carry the disabled class: {html}"
    );
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, _) = click_video_row(&mut world, &reg, &mut harness, "#video-mode");
    assert_eq!(row, Some(5), "click hits the Window mode row");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-mode");
    assert_eq!(row, Some(5), "second click still hits the Window mode row");
    assert!(request.is_none(), "disabled mode row queues no request");
}

/// Slice 4: while the echo says a keep/revert confirm is
/// pending, the document shows the prompt with its
/// countdown plus Keep/Revert rows, and clicking each
/// forwards the same grid click (same sim rules path),
/// queueing the matching request kind. Without a pending
/// confirm the section is absent.
#[test]
fn blitz_options_video_confirm_rows_and_clicks() {
    let (mut world, reg) = open_options();
    // No confirm pending: no confirm section.
    world.ui.apply_video_state(&video_echo(WindowMode::Windowed));
    let html = options_html_of(&world);
    assert!(
        !html.contains("video-keep") && !html.contains("Keep this display mode?"),
        "no confirm rows without pending: {html}"
    );

    // Pending exclusive echo: prompt, countdown, rows.
    let mut pending = video_echo(WindowMode::Fullscreen);
    pending.pending_confirm = true;
    pending.confirm_remaining_ms = 15_000;
    world.ui.apply_video_state(&pending);
    let html = options_html_of(&world);
    for token in [
        "Keep this display mode? Reverts in 15 s",
        "video-keep",
        "video-revert",
        "confirm-row",
    ] {
        assert!(html.contains(token), "confirm section shows {token:?}: {html}");
    }
    assert_eq!(world.ui.cursor(), 15, "echo transition focuses Keep");

    // Cursor already on Keep: one click answers Keep.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-keep");
    assert_eq!(row, Some(15), "click hits the Keep row");
    let request = request.expect("Keep click queues a request");
    assert_eq!(request.kind, VideoRequestKind::Keep);

    // Revert: first click moves the cursor, second answers.
    let mut harness = Harness::from_html(&blitz_menu::options_html(&world.ui));
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-revert");
    assert_eq!(row, Some(16), "click hits the Revert row");
    assert_eq!(world.ui.cursor(), 16, "first click moves the cursor");
    assert!(request.is_none(), "first click queues no request");
    let (row, request) = click_video_row(&mut world, &reg, &mut harness, "#video-revert");
    assert_eq!(row, Some(16), "second click still hits the Revert row");
    let request = request.expect("Revert click queues a request");
    assert_eq!(request.kind, VideoRequestKind::Revert);

    // Resolving echo removes the section.
    world.ui.apply_video_state(&video_echo(WindowMode::Fullscreen));
    let html = options_html_of(&world);
    assert!(
        !html.contains("video-keep"),
        "confirm rows gone after resolve: {html}"
    );
}
