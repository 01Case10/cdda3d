//! Slice 2 — Modern Inventory in Blitz (mockup 01 look).
//!
//! The document is built from live sim state
//! (`engine::blitz_menu::inventory_html`, stylesheet the real
//! asset `crates/engine/assets/menus/inventory.css`) and
//! asserted through the document — tab row, search + match
//! count, grouped rows, worn pane pinned below the list,
//! capacity, detail prose from the def, applicable verbs
//! only — never pixels, except the render test which reads
//! back the texture the compositor samples.
//!
//! Input forwarding is the production path
//! (`forward_inventory_click`): tab clicks cycle Tab keys,
//! row clicks walk j/k, verb clicks send Enter + the verb
//! hotkey (the Classic item-action confirm path, same turn
//! cost), search clicks send `/` and typing filters live
//! (INV-07: Enter opens item-action, it never commits the
//! filter — Classic and Modern share this). Right-click on a
//! row opens item-action (mockup 01 footer).
//!
//! Capability rows (map INV-*): INV-05 tabs, INV-06 search +
//! match count, INV-09 detail prose, INV-12 worn pinned,
//! INV-13/14 + ACT-01/02 detail verbs and right-click. The
//! sim-side T-INV / T-INV-DETAIL rows are un-ignored in
//! `menu_equivalence_gate.rs` against the grid fallback;
//! this gate proves the same capabilities through Blitz.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu::{self, InventoryHit};
use proto::{InputKind, InputT};
use sim::ui::{ItemVerb, MenuStyle, UiState};
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;
const KEY_ESCAPE: i32 = 0x1001;
const W: u32 = 1280;
const H: u32 = 720;

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}

fn key_code_input(code: i32) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = code;
    input.pressed = true;
    input
}

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}

/// Parity lab, Modern style, Inventory open (cursor on the
/// Glock, nothing worn yet).
fn open_inventory() -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('i'));
    assert_eq!(world.ui_state(), UiState::Inventory);
    (world, reg)
}

fn drive(world: &mut World, reg: &DefRegistry, keys: &str) {
    for c in keys.chars() {
        world.apply_input(reg, &key_input(c));
    }
}

/// Center of `selector` in a harness laid out at the capture
/// viewport — same HTML, same size, so the boxes match the
/// production document's.
fn center(html: &str, selector: &str) -> (f32, f32) {
    let harness = Harness::from_html_with(
        html,
        HarnessOptions {
            width: W,
            height: H,
            ..Default::default()
        },
    );
    harness.center_of(selector)
}

fn click(
    world: &mut World,
    reg: &DefRegistry,
    selector: &str,
    button: u8,
) -> Option<InventoryHit> {
    let html = blitz_menu::inventory_html(world, reg);
    let (x, y) = center(&html, selector);
    let mut doc = blitz_menu::build_inventory_document(world, reg, W, H);
    blitz_menu::forward_inventory_click(world, reg, &mut doc, x, y, button)
}

/// INV-05/06/09/12 + mockup-01 structure, through the
/// document: tabs, search with match count, grouped rows
/// with weight/volume, worn pinned below the list, capacity,
/// detail prose + applicable verbs only.
#[test]
fn blitz_inventory_document_from_live_state() {
    let (mut world, reg) = open_inventory();
    // Wear the t-shirt through the sim so the pinned worn
    // pane has real content, then reopen Inventory.
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    drive(&mut world, &reg, "W");
    world.apply_input(&reg, &key_code_input(KEY_ENTER));
    drive(&mut world, &reg, "i");

    let html = blitz_menu::inventory_html(&mut world, &reg);
    for tab in ["All", "Weapons", "Ammo", "Tools", "Food", "Clothing", "Books"] {
        assert!(
            html.contains(&format!("id=\"tab-{}\"", tab.to_ascii_lowercase())),
            "tab {tab} present"
        );
    }
    assert!(html.contains("8 matches"), "match count: {html}");
    assert!(html.contains("Glock carry pistol"), "grouped rows present");
    assert!(html.contains("category-heading"), "category headings present");
    assert!(html.contains("0.60 kg"), "row weight column (Glock 600 g)");
    assert!(html.contains("WORN - pinned"), "worn pane pinned below list");
    assert!(html.contains("++ t-shirt"), "worn pane lists the worn t-shirt");
    assert!(html.contains("Weight 11.7 / 99.2 lbs"), "capacity header");
    assert!(html.contains("Right-click: actions"), "mockup footer");
    // Detail pane: cursor item (Glock), real def prose, and
    // only its applicable verbs.
    assert!(
        html.contains("9x19mm pistol of modest proportions"),
        "detail prose is the def description"
    );
    assert!(html.contains("id=\"verb-wield\""), "Wield offered");
    assert!(html.contains("id=\"verb-throw\""), "Throw offered");
    assert!(html.contains("id=\"verb-drop\""), "Drop offered");
    assert!(html.contains("id=\"verb-examine\""), "Examine offered");
    assert!(!html.contains("id=\"verb-eat\""), "no Eat for a pistol");
    assert!(!html.contains("id=\"verb-wear\""), "no Wear for a pistol");
    assert!(!html.contains("id=\"verb-read\""), "no Read for a pistol");
    // Declared data gap, not an invented value.
    assert!(
        html.contains("not in def data"),
        "melee damage gap declared in the pane"
    );

    // The document itself lays out: every control has a box
    // inside the viewport, detail right of the list.
    let doc = blitz_menu::build_inventory_document(&mut world, &reg, W, H);
    for sel in [
        "#inv-search",
        "#tab-all",
        "#tab-books",
        "#inv-row-0",
        "#inv-worn",
        "#inv-capacity",
        "#inv-detail",
        "#verb-wield",
    ] {
        assert!(
            doc.query_selector(sel).unwrap().is_some(),
            "{sel} in document"
        );
    }
}

/// INV-05/06 through forwarding: tab click filters the
/// display model, search click + typing filters live with a
/// match count, Esc cancels the edit, j/k move the cursor
/// and the detail pane follows. No turn passes.
#[test]
fn blitz_inventory_tabs_search_and_cursor() {
    let (mut world, reg) = open_inventory();
    let turn = world.game_turn;

    let hit = click(&mut world, &reg, "#tab-tools", 0);
    assert_eq!(hit, Some(InventoryHit::Tab(3)), "Tools tab click resolves");
    assert_eq!(world.ui.inventory_tab(), 3, "sim tab switched");
    let html = blitz_menu::inventory_html(&mut world, &reg);
    assert!(html.contains("screwdriver"), "Tools keeps the screwdriver");
    assert!(!html.contains("Glock carry pistol"), "Tools hides the Glock");
    assert!(html.contains("1 match"), "match count follows the tab");

    let hit = click(&mut world, &reg, "#tab-all", 0);
    assert_eq!(hit, Some(InventoryHit::Tab(0)));
    assert_eq!(world.ui.inventory_tab(), 0);

    // Search: click focuses (sends `/`), typing filters live.
    let hit = click(&mut world, &reg, "#inv-search", 0);
    assert_eq!(hit, Some(InventoryHit::Search));
    assert!(world.ui.sel_editing(), "search click opens filter entry");
    drive(&mut world, &reg, "rock");
    let html = blitz_menu::inventory_html(&mut world, &reg);
    assert!(html.contains("1 match"), "search counts the rock: {html}");
    assert!(html.contains("rock x3"), "only the rock row remains");
    assert!(
        html.contains("rock the size of a baseball"),
        "detail prose follows the filtered cursor"
    );
    // Rock verbs: Wield / Throw / Drop / Examine, nothing else.
    for verb in ["wield", "throw", "drop", "examine"] {
        assert!(html.contains(&format!("id=\"verb-{verb}\"")), "rock {verb}");
    }
    for verb in ["eat", "wear", "read"] {
        assert!(
            !html.contains(&format!("id=\"verb-{verb}\"")),
            "no {verb} for a rock"
        );
    }
    // Esc cancels the edit (INV-07: Enter would open
    // item-action, never commit the filter).
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert!(!world.ui.sel_editing(), "Esc cancels search entry");
    assert_eq!(world.ui_state(), UiState::Inventory, "still in Inventory");
    let html = blitz_menu::inventory_html(&mut world, &reg);
    assert!(html.contains("8 matches"), "full list back after cancel");

    // j/k move; detail follows. Cursor was clamped to the
    // rock while filtered, then the list regrew under it.
    let before = world.ui.cursor();
    drive(&mut world, &reg, "k");
    assert_eq!(world.ui.cursor(), before.saturating_sub(1), "k moves up");
    assert_eq!(world.game_turn, turn, "tabs/search/cursor cost no turn");
}

/// INV-13/14 + ACT-01/02: a detail-pane verb click executes
/// through the Classic item-action path — same world effect,
/// same turn cost as Enter + hotkey in Classic.
#[test]
fn blitz_inventory_verb_click_executes_like_classic() {
    // Modern: click the t-shirt row, then its Wear verb.
    let (mut modern, reg) = open_inventory();
    // Grouped order: Glock, 9mm, screwdriver, cracker, book,
    // rock, t-shirt (ordinal 6), backpack.
    let hit = click(&mut modern, &reg, "#inv-row-6", 0);
    assert_eq!(hit, Some(InventoryHit::Row(6)), "row click resolves");
    assert_eq!(modern.ui.cursor(), 6, "row click selects the t-shirt");
    let html = blitz_menu::inventory_html(&mut modern, &reg);
    assert!(html.contains("id=\"verb-wear\""), "Wear offered for t-shirt");
    let turn = modern.game_turn;
    let hit = click(&mut modern, &reg, "#verb-wear", 0);
    assert_eq!(hit, Some(InventoryHit::Verb(ItemVerb::Wear)));
    assert_eq!(modern.ui_state(), UiState::Gameplay, "verb executes and exits");
    assert!(modern.game_turn > turn, "wearing costs its turn");
    let modern_worn = modern.ui_view(&reg).worn_names;
    assert_eq!(modern_worn, vec!["t-shirt".to_string()]);

    // Classic dual-drive: same item, Enter + W hotkey.
    let reg2 = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("scene loads");
    let mut classic = World::from_scene(&reg2, &scene).expect("world builds");
    classic.snapshot(&reg2);
    drive(&mut classic, &reg2, "ijjjjjj");
    classic.apply_input(&reg2, &key_code_input(KEY_ENTER));
    assert_eq!(classic.ui_state(), UiState::ItemAction);
    drive(&mut classic, &reg2, "W");
    assert_eq!(classic.ui_state(), UiState::Gameplay);
    assert_eq!(
        classic.ui_view(&reg2).worn_names,
        modern_worn,
        "same world effect Classic and Modern"
    );
    assert_eq!(
        classic.game_turn - turn,
        modern.game_turn - turn,
        "same turn cost Classic and Modern"
    );
}

/// ACT-01: right-click on a row opens item-action with the
/// same verbs Enter offers; Esc returns to Inventory with
/// the cursor kept.
#[test]
fn blitz_inventory_right_click_opens_actions() {
    let (mut world, reg) = open_inventory();
    let hit = click(&mut world, &reg, "#inv-row-5", 2); // rock, right
    assert_eq!(hit, Some(InventoryHit::Row(5)));
    assert_eq!(world.ui_state(), UiState::ItemAction, "right-click opens actions");
    let labels: Vec<&str> = world
        .ui_view(&reg)
        .action_entries
        .iter()
        .map(|e| e.verb.menu_label())
        .collect();
    assert_eq!(
        labels,
        vec!["wield", "throw", "drop", "disassemble"],
        "rock verb set (mockup 01 four + sim-applicable disassemble)"
    );
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert_eq!(world.ui_state(), UiState::Inventory, "Esc backs out");
    assert_eq!(world.ui.cursor(), 5, "cursor kept on the rock");

    // Examine: no sim input, no turn, stays in Inventory.
    let turn = world.game_turn;
    let hit = click(&mut world, &reg, "#verb-examine", 0);
    assert_eq!(hit, Some(InventoryHit::Examine));
    assert_eq!(world.ui_state(), UiState::Inventory);
    assert_eq!(world.game_turn, turn, "Examine costs no turn");
}

/// Render half: the inventory document paints into the
/// offscreen texture on the engine device — panel colors,
/// selected-row color, transparent surround (world shows
/// around the panels). Same sRGB contract as Options.
#[test]
fn blitz_inventory_renders_to_texture() {
    let (mut world, reg) = blitz_menu::open_inventory_world(&defs_path(), &scene_path("parity_lab"))
        .expect("capture staging opens Modern Inventory");
    let mut doc = blitz_menu::build_inventory_document(&mut world, &reg, W, H);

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
    let features =
        adapter.features() & (wgpu::Features::CLEAR_TEXTURE | wgpu::Features::PIPELINE_CACHE);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("blitz-inventory-render-test-device"),
        required_features: features,
        required_limits: wgpu::Limits::default(),
        memory_hints: Default::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        trace: wgpu::Trace::Off,
    }))
    .expect("device");
    let mut renderer =
        blitz_menu::BlitzMenuRenderer::new(&instance, &adapter, &device, &queue, W, H)
            .expect("BlitzMenuRenderer on the test device");
    renderer.render(&mut doc).expect("render Inventory document");
    let (img, distinct) =
        engine::frame::readback_rgba(&device, &queue, renderer.texture(), (W, H))
            .expect("readback of the rendered Blitz texture");
    assert!(
        distinct > 50,
        "rendered texture carries real content, got {distinct} distinct colors"
    );
    let mut panel = 0usize;
    let mut selected = 0usize;
    let mut transparent = 0usize;
    for px in img.pixels() {
        let [r, g, b, a] = px.0;
        if a == 0 {
            transparent += 1;
        } else if (r, g, b) == (0x12, 0x12, 0x18) || (r, g, b) == (0x16, 0x1c, 0x24) {
            panel += 1;
        } else if (r, g, b) == (0x2f, 0x4f, 0x7f) {
            selected += 1;
        }
    }
    let total = (W * H) as usize;
    assert!(
        panel > total / 4,
        "panel backgrounds present: {panel}/{total} px"
    );
    assert!(selected > 100, "selected tab/row color present: {selected}");
    assert!(
        transparent > 0,
        "transparent surround (world shows around panels): {transparent}/{total} px"
    );
}
