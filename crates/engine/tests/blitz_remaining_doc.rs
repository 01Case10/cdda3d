//! Slice 6 — remaining menus in Blitz: look/targeting,
//! extended description, wait, message log, main menu.
//! Documents render from live sim state; clicks forward
//! the same inputs as keys; Esc paths close; navigation
//! costs no turn, execution costs Classic's.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu::{self, RemainingHit};
use proto::{InputKind, InputT};
use sim::ui::{MenuStyle, UiState};
use sim::{DefRegistry, Kind, Scene, World};

const W: u32 = 1280;
const H: u32 = 720;

fn key_input(c: char) -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = c as i32;
    input.pressed = true;
    input
}
fn enter_input() -> InputT {
    let mut input = key_input('\n');
    input.key_code = 0x1002;
    input
}
fn esc_input() -> InputT {
    let mut input = key_input('\n');
    input.key_code = 0x1001;
    input
}
fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}
fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}
fn open_world(style: MenuStyle) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(style);
    (world, reg)
}
fn drive(world: &mut World, reg: &DefRegistry, keys: &str) {
    for c in keys.chars() {
        world.apply_input(reg, &key_input(c));
    }
}
fn click(
    world: &mut World,
    reg: &DefRegistry,
    html: &str,
    selector: &str,
    doc: &mut blitz_html::HtmlDocument,
) -> Option<RemainingHit> {
    let harness = Harness::from_html_with(
        html,
        HarnessOptions { width: W, height: H, ..Default::default() },
    );
    let (x, y) = harness.center_of(selector);
    blitz_menu::forward_remaining_click(world, reg, doc, x, y, 0)
}

#[test]
fn blitz_look_panel_buttons_and_pad() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    let turn = world.game_turn;
    drive(&mut world, &reg, "hhhkkk;k");
    assert_eq!(world.ui_state(), UiState::LookAround);
    let html = blitz_menu::look_html(&world, &reg);
    for token in ["Look around", "table", "Extended description", "Blind throw", "Fast scroll"] {
        assert!(html.contains(token), "{token} in look document");
    }
    // Pad click moves the cursor south (same as 'j').
    let before = world.ui.look_cursor();
    let mut doc = blitz_menu::build_look_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-dir-0-1", &mut doc);
    assert_eq!(hit, Some(RemainingHit::Dir(0, 1)));
    assert_eq!(world.ui.look_cursor()[1], before[1] + 1, "pad moved cursor south");
    // Extended description button, tab click, back.
    let html = blitz_menu::look_html(&world, &reg);
    let mut doc = blitz_menu::build_look_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-extended", &mut doc);
    assert_eq!(hit, Some(RemainingHit::Extended));
    assert_eq!(world.ui_state(), UiState::ExtendedDesc);
    let html = blitz_menu::extended_desc_html(&world, &reg);
    for token in ["Extended description", "Creature", "Furniture", "Terrain", "Vehicle"] {
        assert!(html.contains(token), "{token} in desc document");
    }
    assert!(!html.contains("[f]"), "no key letters in Modern desc tabs");
    let mut doc = blitz_menu::build_extended_desc_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-desc-t", &mut doc);
    assert_eq!(hit, Some(RemainingHit::DescTab('t')));
    let html = blitz_menu::extended_desc_html(&world, &reg);
    let mut doc = blitz_menu::build_extended_desc_document(&world, &reg, W, H);
    click(&mut world, &reg, &html, "#rem-close", &mut doc);
    assert_eq!(world.ui_state(), UiState::LookAround, "back to look");
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn + 6, "only the walk cost turns");
}

#[test]
fn blitz_blind_throw_click_executes() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    let turn = world.game_turn;
    drive(&mut world, &reg, ";");
    let html = blitz_menu::look_html(&world, &reg);
    let mut doc = blitz_menu::build_look_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-blind", &mut doc);
    assert_eq!(hit, Some(RemainingHit::BlindThrow));
    assert_eq!(world.ui_state(), UiState::VerbSelect, "blind throw selector opens");
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn + 1, "blind throw costs one turn");
}

#[test]
fn blitz_targeting_ammo_mode_and_confirm() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    // Second compatible ammo type so switching is real.
    let fmj = reg.id_of(Kind::Item, "9mmfmj");
    assert_ne!(fmj, 0, "9mmfmj in defs");
    for _ in 0..5 {
        world.carried_add(fmj);
    }
    drive(&mut world, &reg, "w");
    world.apply_input(&reg, &key_input('j'));
    world.apply_input(&reg, &enter_input());
    drive(&mut world, &reg, "f");
    assert_eq!(world.ui_state(), UiState::Targeting);
    let html = blitz_menu::look_html(&world, &reg);
    for token in ["Fire", "Weapon: Glock", "9x19mm JHP", "9x19mm FMJ", "Mode: Single", "Switch ammo"] {
        assert!(html.contains(token), "{token} in targeting document: {html}");
    }
    let turn = world.game_turn;
    // Switch ammo click: FMJ becomes selected.
    let mut doc = blitz_menu::build_look_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-ammo", &mut doc);
    assert_eq!(hit, Some(RemainingHit::SwitchAmmo));
    let html = blitz_menu::look_html(&world, &reg);
    assert!(html.contains("9x19mm FMJ x5 (selected)"), "FMJ selected: {html}");
    // Switch mode click: burst.
    let mut doc = blitz_menu::build_look_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-mode", &mut doc);
    assert_eq!(hit, Some(RemainingHit::SwitchMode));
    let html = blitz_menu::look_html(&world, &reg);
    assert!(html.contains("Mode: Burst (3)"), "burst shown: {html}");
    assert_eq!(world.game_turn, turn, "switches cost no turn");
    // Confirm click: burst spends 3 FMJ, one turn.
    let mut doc = blitz_menu::build_look_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-confirm", &mut doc);
    assert_eq!(hit, Some(RemainingHit::Confirm));
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn + 1, "burst costs one turn");
    let fmj_left = world
        .carried_items()
        .iter()
        .find(|&&(id, _)| id == fmj)
        .map(|&(_, n)| n)
        .unwrap_or(0);
    assert_eq!(fmj_left, 2, "burst spent 3 of 5 FMJ");
}

#[test]
fn blitz_wait_click_executes_duration() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    let turn = world.game_turn;
    drive(&mut world, &reg, "|");
    assert_eq!(world.ui_state(), UiState::WaitMenu);
    let html = blitz_menu::wait_html(&world, &reg);
    assert!(html.contains("Wait for how long?"), "{html}");
    let mut doc = blitz_menu::build_wait_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-wait-1", &mut doc);
    assert_eq!(hit, Some(RemainingHit::WaitRow(1)));
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn + 60, "second entry = 1 minute");
    // Esc cancels with no turn.
    drive(&mut world, &reg, "$");
    let html = blitz_menu::wait_html(&world, &reg);
    assert!(html.contains("Sleep for how long?"), "{html}");
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn + 60, "cancel costs no turn");
}

#[test]
fn blitz_log_search_filter_and_clear() {
    let (mut world, reg) = open_world(MenuStyle::Modern);
    drive(&mut world, &reg, "hg");
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &esc_input());
    let turn = world.game_turn;
    drive(&mut world, &reg, "P");
    assert_eq!(world.ui_state(), UiState::MessageLog);
    let html = blitz_menu::log_html(&world, &reg);
    assert!(html.contains("Message log"), "{html}");
    assert!(html.contains("You pick up the hammer."), "real message: {html}");
    // Search click opens filter entry; type + Enter filters.
    let mut doc = blitz_menu::build_log_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-log-search", &mut doc);
    assert_eq!(hit, Some(RemainingHit::LogSearch));
    drive(&mut world, &reg, "hammer");
    world.apply_input(&reg, &enter_input());
    let html = blitz_menu::log_html(&world, &reg);
    assert!(html.contains("Search: hammer"), "{html}");
    assert!(html.contains("(1 matches)"), "match count: {html}");
    // Clear click resets.
    let mut doc = blitz_menu::build_log_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-log-clear", &mut doc);
    assert_eq!(hit, Some(RemainingHit::LogClear));
    let html = blitz_menu::log_html(&world, &reg);
    assert!(!html.contains("Search: hammer"), "filter cleared: {html}");
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn, "log costs no turn");
}

#[test]
fn blitz_main_menu_tabs_and_options() {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let mut scene = Scene::load_file(&scene_path("parity_lab")).expect("scene loads");
    scene.ui_start = Some("main-menu".to_string());
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    assert_eq!(world.ui_state(), UiState::MainMenu);
    let html = blitz_menu::main_menu_html(&world, &reg);
    for token in ["Cataclysm: Dark Days Ahead", "New Game", "Settings", "Quit"] {
        assert!(html.contains(token), "{token} in main menu document");
    }
    // Settings tab click (index 5), then Options item click.
    let mut doc = blitz_menu::build_main_menu_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-menu-tab-5", &mut doc);
    assert_eq!(hit, Some(RemainingHit::MenuTab(5)));
    let html = blitz_menu::main_menu_html(&world, &reg);
    assert!(html.contains("Options"), "settings entries: {html}");
    let mut doc = blitz_menu::build_main_menu_document(&world, &reg, W, H);
    let hit = click(&mut world, &reg, &html, "#rem-menu-item-0", &mut doc);
    assert_eq!(hit, Some(RemainingHit::MenuItem(0)));
    assert_eq!(world.ui_state(), UiState::Options, "Options opens on click");
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), UiState::MainMenu, "Esc back");
}

#[test]
fn blitz_main_menu_shell_is_inert_until_peer_publishes() {
    // F1 E3 immediate shell [AD]: same template/ids as the real
    // payload, waiting note, clicks inert-consumed (no inputs).
    let view = blitz_menu::main_menu_shell_view();
    assert_eq!(view.menu_id.as_deref(), Some("main-menu"));
    assert_eq!(view.tabs.as_deref().map_or(0, |t| t.len()), 9);
    assert!(view
        .tabs
        .as_deref()
        .unwrap()
        .iter()
        .all(|t| !t.enabled && t.action_keys.as_deref().unwrap_or(&[]).is_empty()));
    let html = blitz_menu::menu_view_html(&view);
    for token in ["Cataclysm: Dark Days Ahead", "New Game", "Waiting for the game"] {
        assert!(html.contains(token), "{token} in shell document: {html}");
    }
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    // Click the centre of the panel: wherever it lands, the
    // shell produces no inputs.
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, 640.0, 360.0, 0);
    assert!(
        inputs.as_deref().map_or(true, |v| v.is_empty()),
        "shell click inert: {inputs:?}"
    );
}

#[test]
fn blitz_fork_f2_fixture_documents_render_and_click() {
    // F2 fork-only surfaces: payload-only documents from the
    // fork builder shapes; prompt option click resolves to
    // menu-action (fork dispatch translates to cursor keys).
    for (name, tokens) in [
        ("worldgen-fork", &["World options", "Alpha", "Cities", "Create world (f)"][..]),
        ("pick-world", &["World selection", "Alpha", "Beta"][..]),
        ("prompt", &["Are you SURE", "[Y]es", "[N]o"][..]),
        ("text-input", &["World name:", "Alpha", "Confirm (Enter)"][..]),
    ] {
        let view = blitz_menu::fork_f2_fixture_view(name).expect("fixture");
        let html = blitz_menu::menu_view_html(&view);
        for token in tokens {
            assert!(html.contains(token), "{token} in {name} document");
        }
    }
    let view = blitz_menu::fork_f2_fixture_view("prompt").unwrap();
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let mut found = false;
    'scan: for y in (0..H).step_by(8) {
        for x in (0..W).step_by(8) {
            if let Some(inputs) =
                blitz_menu::menu_click_inputs(&mut doc, &view, x as f32, y as f32, 0)
            {
                if inputs.iter().any(|i| {
                    i.text.as_deref() == Some("menu-action:prompt-opt-0")
                }) {
                    found = true;
                    break 'scan;
                }
            }
        }
    }
    assert!(found, "prompt Yes row click resolves to menu-action");
}
