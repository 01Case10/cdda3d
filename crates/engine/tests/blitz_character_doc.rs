//! Slice 4 — Modern Character in Blitz (mockup 03
//! corrected to CDDA's 7 tabs). Document asserted from
//! live sim state, never pixels. Joey 2026-12-08:
//! "Anything the sim does not have should be added" —
//! traits/bionics/effects/proficiencies/vitals/power are
//! bounded sim state models; empty lists display empty,
//! seeded entries display live.

use std::path::PathBuf;

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu::{self, CharacterHit};
use proto::{InputKind, InputT};
use sim::ui::{CharacterTab, MenuStyle, UiState};
use sim::world::EffectEntry;
use sim::{DefRegistry, Scene, World};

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
fn open_character() -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    // Wear t-shirt + backpack (armor/encumbrance content).
    for _ in 0..2 {
        world.apply_input(&reg, &key_input('W'));
        let mut enter = key_input('\n');
        enter.key_code = 0x1002;
        world.apply_input(&reg, &enter);
    }
    world.apply_input(&reg, &key_input('@'));
    assert_eq!(world.ui_state(), UiState::Character);
    (world, reg)
}
fn center(html: &str, selector: &str) -> (f32, f32) {
    let harness = Harness::from_html_with(
        html,
        HarnessOptions { width: W, height: H, ..Default::default() },
    );
    harness.center_of(selector)
}
fn click(world: &mut World, reg: &DefRegistry, selector: &str) -> Option<CharacterHit> {
    let html = blitz_menu::character_html(world, reg);
    let (x, y) = center(&html, selector);
    let mut doc = blitz_menu::build_character_document(world, reg, W, H);
    blitz_menu::forward_character_click(world, reg, &mut doc, x, y, 0)
}

#[test]
fn blitz_character_seven_tabs_and_stats_from_live_state() {
    let (mut world, reg) = open_character();
    let html = blitz_menu::character_html(&mut world, &reg);
    for tab in ["Stats", "Encumbrance", "Skills", "Traits", "Bionics", "Effects", "Proficiencies"] {
        assert!(html.contains(tab), "tab {tab} present");
    }
    // Stats/body from real state (8s, full HP, speed 100).
    for token in ["Strength: 8", "Dexterity: 8", "Speed: 100", "HEAD", "TORSO", "100 / 100 HP", "Focus: 100", "Pain: 0"] {
        assert!(html.contains(token), "{token} in document");
    }
    assert!(html.contains("char-body-map"), "clickable body map on Stats");
    // No letter keys displayed next to entries (mouse-first):
    // tab labels carry no [w]/[e] prefixes in Modern.
    assert!(!html.contains("[w] Stats"), "no Classic tab letters in Modern");
    // Values follow state: hurt a leg, raise a stat.
    world.player_parts[sim::world::BP_L_LEG] = 40;
    world.player_stats.strength = 11;
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("L LEG"), "leg row");
    assert!(html.contains("40 / 100 HP"), "hurt leg HP follows state: {html}");
    assert!(html.contains("Strength: 11"), "stat follows state");
}

#[test]
fn blitz_character_tab_clicks_collapse_and_part_selection() {
    let (mut world, reg) = open_character();
    // Tab click -> Skills; zeroes shown honestly.
    let hit = click(&mut world, &reg, "#char-tab-skills");
    assert_eq!(hit, Some(CharacterHit::Tab(CharacterTab::Skills)));
    assert_eq!(world.ui.character_tab(), CharacterTab::Skills);
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("fabrication: 0"), "untrained skill at 0: {html}");
    assert!(html.contains("No trained skills yet"));
    // Skill state follows.
    world.set_player_skill("fabrication", 3);
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("fabrication: 3"), "trained skill follows state");
    // Collapse untrained section.
    let hit = click(&mut world, &reg, "#char-heading-skills-untrained");
    assert_eq!(hit, Some(CharacterHit::SectionToggle("skills-untrained".to_string())));
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("[+]"), "collapsed glyph");
    assert!(!html.contains("cooking: 0"), "collapsed rows hidden");
    // Expand again.
    click(&mut world, &reg, "#char-heading-skills-untrained");
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("cooking: 0"), "expanded rows back");
    // Body-part click on Stats selects the part.
    click(&mut world, &reg, "#char-tab-stats");
    let hit = click(&mut world, &reg, "#char-part-4");
    assert_eq!(hit, Some(CharacterHit::Part(4)));
    assert_eq!(world.ui.character_part(), 4);
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("L LEG - 100%"), "detail follows selected part");
    // Esc closes, no turn spent (display-only).
    let turn = world.game_turn;
    world.apply_input(&reg, &key_code_input(KEY_ESCAPE));
    assert_eq!(world.ui_state(), UiState::Gameplay);
    assert_eq!(world.game_turn, turn, "Character costs no turn");
}

#[test]
fn blitz_character_added_systems_display_state() {
    let (mut world, reg) = open_character();
    // Empty state displays empty (systems exist, hold nothing).
    for (key, token) in [
        ('t', "No traits"),
        ('x', "No bionics installed"),
        ('c', "No active effects"),
        ('v', "No proficiencies known"),
    ] {
        world.apply_input(&reg, &key_input(key));
        let html = blitz_menu::character_html(&mut world, &reg);
        assert!(html.contains(token), "{token}: {html}");
    }
    // Seeded/set state displays live.
    world.add_player_trait("quick");
    world.add_player_bionic("bio_batteries");
    world.set_player_power(250, 1000);
    world.add_player_effect(EffectEntry {
        id: "bleed".to_string(),
        name: "bleeding".to_string(),
        intensity: 2,
        duration_seconds: Some(300),
    });
    world.add_player_proficiency("prof_knapping");
    world.player_vitals.pain = 7;

    world.apply_input(&reg, &key_input('t'));
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("quick"), "trait displays");
    world.apply_input(&reg, &key_input('x'));
    let html = blitz_menu::character_html(&mut world, &reg);
    // Slice 6 imported the bionic def table: the character
    // screen (Classic grid and Modern document share
    // character_sections) shows the def's display name, as
    // CDDA does, not the string id bio_batteries.
    assert!(html.contains("Battery System"), "bionic displays: {html}");
    assert!(html.contains("Power: 250 / 1000"), "power pool displays");
    world.apply_input(&reg, &key_input('c'));
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("bleeding"), "effect displays");
    assert!(html.contains("intensity 2"), "effect intensity");
    assert!(html.contains("Pain: 7"), "vital follows state");
    world.apply_input(&reg, &key_input('v'));
    let html = blitz_menu::character_html(&mut world, &reg);
    assert!(html.contains("prof_knapping"), "proficiency displays");
}

#[test]
fn blitz_character_encumbrance_from_worn_defs() {
    let (mut world, reg) = open_character();
    world.apply_input(&reg, &key_input('e'));
    assert_eq!(world.ui.character_tab(), CharacterTab::Encumbrance);
    let html = blitz_menu::character_html(&mut world, &reg);
    // t-shirt covers torso (no encumbrance values in defs),
    // backpack covers torso encumbrance 2-25.
    assert!(html.contains("backpack"), "worn armor listed: {html}");
    assert!(html.contains("encumbrance 2-25"), "def range shown");
    assert!(html.contains("Encumbrance (def range total): 2-25"), "computed total range");
    assert!(html.contains("without encumbrance in defs"), "unknown portions counted");
}
