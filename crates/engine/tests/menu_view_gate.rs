//! MenuView wire payload gate — the live-loop follow-up to slice 1B.
//!
//! Slice 1B proved the Blitz Options document renders and forwards
//! input in the headless/capture path, where the engine has the sim
//! in-process. The windowed live loop has no `sim::World`: it only
//! receives the wire. This gate proves the wire half:
//!
//! - The sim publishes a `MenuView` (structured menu state) BEFORE
//!   the accompanying `UiFrame` when the open menu is Modern
//!   (Options + global Modern, this slice), carrying the real rows.
//! - Classic publishes no `MenuView`: the flush is exactly one
//!   `UiFrame`, and the Classic grid is byte-identical between two
//!   identically-driven worlds (the Classic wire did not change).
//! - The engine builds the Blitz document from a decoded `MenuView`
//!   alone (no `World` in the builder's scope): the HTML is
//!   byte-identical to the in-process `options_html`, and a click
//!   through that document synthesises exactly the grid click input
//!   for the row — applying it flips the style in the sim.
//! - The engine's pairing rule: a `MenuView` is published to the
//!   shared slot when its `UiFrame` arrives; a `UiFrame` with no
//!   preceding `MenuView` clears the slot (menu closed, or switched
//!   back to Classic — the grid takes over again).
//!
//! Slice 8 (live-loop publish + Modern HUD) extends the gate:
//!
//! - Publish order HudView -> MenuView ->
//!   CraftRequirementsView -> UiFrame; HudView iff global
//!   Modern; Classic is a single UiFrame.
//! - Inventory/Crafting/Character payloads round-trip and
//!   the document from the decoded payload alone is
//!   byte-identical to the in-process document.
//! - Click routing through the payload document
//!   (`menu_click_inputs`): tab/heading/part via
//!   `menu-action:<id>`, verbs/Craft via `action_keys`,
//!   Examine inert, right-click row = action + Enter —
//!   applied to the sim with world effects (the live loop:
//!   publish -> pairing -> shares -> document -> click ->
//!   sim apply).
//! - HUD facts == Classic sidebar facts (dual-drive), and
//!   Modern suppression at pixel level: with a Blitz HUD or
//!   menu seated, the sim grid UI does not draw.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use blitz_test_harness::{Harness, HarnessOptions};
use engine::blitz_menu;
use engine::client::{MenuViewPairing, SharedHudView, SharedMenuView};
use proto::{decode_message, encode_message, InputKind, InputT, MenuRowKind, MessageT};
use sim::ui::MenuStyle;
use sim::{DefRegistry, Scene, World};

const KEY_ENTER: i32 = 0x1002;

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

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../sim/scenes/{name}.toml"))
}

/// Drive a world to the Options screen (Classic default).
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

fn menu_views(msgs: &[MessageT]) -> Vec<&proto::MenuViewT> {
    msgs.iter()
        .filter_map(|m| match m {
            MessageT::MenuView(v) => Some(&**v),
            _ => None,
        })
        .collect()
}

#[test]
fn modern_options_flush_publishes_menu_view_before_ui_frame() {
    let (mut world, reg) = open_options();
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic);
    // Enter on the Modern radio (cursor starts there) flips to
    // Modern; that flush carries the style pick for the
    // engine to persist (F0, plan §2.4), then HudView
    // (global Modern, slice 8) then the MenuView, before
    // its UiFrame.
    let msgs = world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui.menu_style(), MenuStyle::Modern);
    assert_eq!(
        msgs.len(),
        4,
        "UiStyleRequest pick + HudView + MenuView + UiFrame, nothing else: {msgs:?}"
    );
    match &msgs[0] {
        MessageT::UiStyleRequest(req) => {
            assert!(!req.ui_publish, "no engine echo yet: pick claims publish off");
            assert_eq!(req.global_style, proto::MenuStyle::Modern);
        }
        other => panic!("first message must be the style pick, got {other:?}"),
    }
    assert!(
        matches!(msgs[1], MessageT::HudView(_)),
        "second message is the HudView (slice 8 order)"
    );
    let view = match &msgs[2] {
        MessageT::MenuView(v) => &**v,
        other => panic!("third message must be MenuView, got {other:?}"),
    };
    assert!(
        matches!(msgs[3], MessageT::UiFrame(_)),
        "fourth message is the accompanying UiFrame"
    );
    assert_eq!(view.menu_id.as_deref(), Some("options"));
    assert_eq!(view.title.as_deref(), Some("Options / Interface"));
    assert_eq!(view.cursor, 0);
    assert_eq!(
        view.footer.as_deref(),
        Some("j/k move   Enter: select   Esc/q: back")
    );
    assert!(view.cell_w > 0 && view.cell_h > 0, "cell metrics ride the wire");
    let rows = view.rows.as_ref().expect("rows present");
    assert_eq!(rows.len(), 15, "two radios + three override rows + nine video rows + Modern UI row");
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_deref().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "modern-radio",
            "classic-radio",
            "ov-inventory",
            "ov-crafting",
            "ov-character",
            "video-mode",
            "video-resolution",
            "video-ao",
            "video-aa",
            "video-live-emitters",
            "video-wall-panels",
            "video-first-person",
            "video-show-held-item",
            "video-control-scheme",
            "ui-publish",
        ]
    );
    assert_eq!(rows[0].kind, MenuRowKind::Radio);
    assert_eq!(rows[0].checked_text.as_deref(), Some("(*)"));
    assert_eq!(
        rows[0].label.as_deref(),
        Some("(*) Modern  -  search, tabs, preview, command palette")
    );
    assert_eq!(
        rows[0].detail.as_deref(),
        Some("Same actions as Classic. Nothing removed.")
    );
    assert!(rows[0].selected, "cursor row is selected");
    assert_eq!(rows[1].checked_text.as_deref(), Some("( )"));
    assert!(!rows[1].selected);
    for (i, name) in ["Inventory", "Crafting", "Character"].iter().enumerate() {
        let row = &rows[i + 2];
        assert_eq!(row.kind, MenuRowKind::Row);
        assert_eq!(
            row.label.as_deref(),
            Some(format!("{name}: Default (Modern)").as_str())
        );
        assert_eq!(row.checked_text.as_deref(), Some("Default (Modern)"));
        assert!(!row.selected);
    }
    // Video rows (slice 2): no VideoState echo in this
    // fixture session, so they render disabled rather than
    // inventing values (plan §2.5).
    assert_eq!(
        rows[5].label.as_deref(),
        Some("Window mode: not available in this session")
    );
    assert_eq!(
        rows[5].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert_eq!(
        rows[6].label.as_deref(),
        Some("Resolution: not available in this session")
    );
    assert_eq!(rows[6].detail.as_deref(), Some("Physical pixels."));
    assert_eq!(
        rows[7].label.as_deref(),
        Some("Ambient occlusion: not available in this session")
    );
    assert_eq!(
        rows[7].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[7].enabled, "AO row disabled before any echo");
    assert_eq!(
        rows[8].label.as_deref(),
        Some("Anti-aliasing: not available in this session")
    );
    assert_eq!(
        rows[8].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[8].enabled, "AA row disabled before any echo");
    assert_eq!(
        rows[9].label.as_deref(),
        Some("Live light emitters: not available in this session")
    );
    assert_eq!(
        rows[9].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[9].enabled, "live-emitters row disabled before any echo");
    assert_eq!(
        rows[10].label.as_deref(),
        Some("Wall panels (fine walls): not available in this session")
    );
    assert_eq!(
        rows[10].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[10].enabled, "wall-panels row disabled before any echo");
    assert_eq!(
        rows[11].label.as_deref(),
        Some("First person: not available in this session")
    );
    assert_eq!(
        rows[11].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[11].enabled, "first-person row disabled before any echo");
    assert_eq!(
        rows[12].label.as_deref(),
        Some("Show held item: not available in this session")
    );
    assert_eq!(
        rows[12].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[12].enabled, "show-held-item row disabled before any echo");
    assert_eq!(
        rows[13].label.as_deref(),
        Some("Control scheme: not available in this session")
    );
    assert_eq!(
        rows[13].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[13].enabled, "control-scheme row disabled before any echo");
    // Modern UI (real game) row (F0): no UiStyleRequest
    // echo in this fixture session, so it renders
    // disabled rather than inventing a value.
    assert_eq!(
        rows[14].label.as_deref(),
        Some("Modern UI (real game): not available in this session")
    );
    assert_eq!(
        rows[14].checked_text.as_deref(),
        Some("not available in this session")
    );
    assert!(!rows[14].enabled, "ui-publish row disabled before any echo");
    // Grid rows ride along so the engine can synthesise the grid
    // click without the sim (must match Ui::OPTIONS_SELECT_ROWS).
    let grid_rows: Vec<i32> = rows.iter().map(|r| r.grid_row).collect();
    assert_eq!(grid_rows, [5, 8, 14, 15, 16, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27]);

    // The payload survives the wire: encode/decode round-trip.
    let decoded = decode_message(&encode_message(&msgs[1])).expect("MenuView decodes");
    assert_eq!(decoded, msgs[1], "MenuView round-trips byte-semantically");

    // Cursor moves publish a fresh MenuView with the new cursor.
    let msgs = world.apply_input(&reg, &key_input('j'));
    let views = menu_views(&msgs);
    assert_eq!(views.len(), 1, "cursor move republishes MenuView");
    assert_eq!(views[0].cursor, 1);
    assert!(views[0].rows.as_ref().unwrap()[1].selected);
}

#[test]
fn classic_options_flush_is_ui_frame_only_and_grid_identical() {
    let drive = |world: &mut World, reg: &DefRegistry| {
        let mut all = Vec::new();
        all.extend(world.apply_input(reg, &key_input('j')));
        all.extend(world.apply_input(reg, &key_input('j')));
        all.extend(world.apply_input(reg, &key_input('k')));
        all
    };
    let (mut a, reg) = open_options();
    let msgs_a = drive(&mut a, &reg);
    assert_eq!(a.ui.menu_style(), MenuStyle::Classic);
    assert!(
        menu_views(&msgs_a).is_empty(),
        "Classic publishes no MenuView: {msgs_a:?}"
    );
    assert!(
        msgs_a.iter().all(|m| matches!(m, MessageT::UiFrame(_))),
        "Classic flush is UiFrame only"
    );
    // Byte-identical Classic grid + wire between identical drives.
    let (mut b, reg_b) = open_options();
    let msgs_b = drive(&mut b, &reg_b);
    assert_eq!(
        a.ui_grid().row_strings(),
        b.ui_grid().row_strings(),
        "Classic grid byte-identical"
    );
    let bytes_a: Vec<Vec<u8>> = msgs_a.iter().map(encode_message).collect();
    let bytes_b: Vec<Vec<u8>> = msgs_b.iter().map(encode_message).collect();
    assert_eq!(bytes_a, bytes_b, "Classic wire bytes identical");
    // And the grid is the real Options screen, not an empty frame.
    let grid = a.ui_grid().row_strings().join("\n");
    assert!(grid.contains("Options / Interface"));
    assert!(grid.contains("(*) Classic"));
}

#[test]
fn document_from_menu_view_alone_matches_and_click_flips() {
    let (mut world, reg) = open_options();
    // Flip to Modern; take the published MenuView off the wire.
    let msgs = world.apply_input(&reg, &enter_input());
    let view = menu_views(&msgs)[0].clone();
    let decoded = match decode_message(&encode_message(&MessageT::MenuView(Box::new(view))))
        .expect("decodes")
    {
        MessageT::MenuView(v) => *v,
        other => panic!("expected MenuView, got {other:?}"),
    };

    // The builder needs no World: HTML from the decoded payload is
    // byte-identical to the in-process builder's.
    assert_eq!(
        blitz_menu::menu_view_html(&decoded),
        blitz_menu::options_html(&world.ui),
        "MenuView document == in-process document"
    );
    let mut doc = blitz_menu::build_menu_document(&decoded, 800, 600);
    for sel in [
        "#options",
        "#modern-radio",
        "#classic-radio",
        "#overrides",
        "#video",
        "#video-mode",
        "#video-resolution",
        "#video-ao",
        "#video-aa",
        "#video-live-emitters",
        "#video-wall-panels",
        "#video-first-person",
        "#video-show-held-item",
        "#video-control-scheme",
        "#ui-publish",
    ] {
        assert!(
            doc.query_selector(sel).unwrap().is_some(),
            "document has {sel}"
        );
    }
    // Three override rows + the nine video rows and the
    // Modern UI (real game) row (F0), which carry their
    // own class since slice 3 templated the Video
    // section.
    assert_eq!(doc.query_selector_all(".override-row").unwrap().len(), 3);
    assert_eq!(doc.query_selector_all(".video-row").unwrap().len(), 10);

    // A click through that document synthesises the grid click for
    // the row — exactly what the in-process forwarding sends.
    let (kx, ky) = {
        let harness = Harness::from_html(&blitz_menu::menu_view_html(&decoded));
        harness.center_of("#classic-radio")
    };
    let (row, input) = blitz_menu::menu_click_input(&mut doc, &decoded, kx, ky)
        .expect("click hits the Classic radio");
    assert_eq!(row, 1);
    assert_eq!(input.kind, InputKind::MouseButton);
    assert_eq!(input, blitz_menu::grid_click_input(&world, 1));

    // Applying it drives the sim on the same rules path: first click
    // only moves the cursor (grid semantics), second flips to
    // Classic — and that flush carries no MenuView (grid takes over).
    world.apply_input(&reg, &input);
    assert_eq!(world.ui.cursor(), 1, "first click moves the cursor");
    assert_eq!(world.ui.menu_style(), MenuStyle::Modern);
    let msgs = world.apply_input(&reg, &input);
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic, "second click flips");
    assert!(
        menu_views(&msgs).is_empty(),
        "switching back to Classic publishes no MenuView"
    );
}

#[test]
fn menu_view_pairing_publishes_and_clears() {
    let share: SharedMenuView = Arc::new(Mutex::new(None));
    let hud_share: SharedHudView = Arc::new(Mutex::new(None));
    let mut pairing = MenuViewPairing::new(Some(share.clone()), Some(hud_share.clone()));
    let mut view = proto::MenuViewT::default();
    view.menu_id = Some("options".to_string());
    // MenuView alone does not publish: it pairs with its UiFrame.
    pairing.ingest_menu(view.clone());
    assert!(share.lock().unwrap().is_none(), "unpaired MenuView held");
    pairing.ingest_frame();
    assert_eq!(
        share.lock().unwrap().as_ref().map(|v| v.menu_id.clone()),
        Some(Some("options".to_string())),
        "paired MenuView published on its UiFrame"
    );
    // A UiFrame with no preceding MenuView clears the slot.
    pairing.ingest_frame();
    assert!(
        share.lock().unwrap().is_none(),
        "unaccompanied UiFrame clears"
    );
    // A fresh pair republishes.
    pairing.ingest_menu(view);
    pairing.ingest_frame();
    assert!(share.lock().unwrap().is_some());
    // Slice 8: the HudView pairs the same way, and each
    // slot clears independently — a frame with only a
    // HudView clears the menu, and vice versa.
    let mut hud = proto::HudViewT::default();
    hud.cell_w = 8;
    pairing.ingest_hud(hud.clone());
    assert!(hud_share.lock().unwrap().is_none(), "unpaired HudView held");
    pairing.ingest_frame();
    assert_eq!(
        hud_share.lock().unwrap().as_ref().map(|v| v.cell_w),
        Some(8),
        "paired HudView published on its UiFrame"
    );
    assert!(
        share.lock().unwrap().is_none(),
        "frame with no MenuView clears the menu slot"
    );
    pairing.ingest_frame();
    assert!(
        hud_share.lock().unwrap().is_none(),
        "unaccompanied UiFrame clears the HUD slot (Classic)"
    );
}

// ---------------------------------------------------------------------
// Slice 8: live-loop publish + Modern HUD.
// ---------------------------------------------------------------------

const W: u32 = 1280;
const H: u32 = 720;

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

fn hud_views(msgs: &[MessageT]) -> Vec<&proto::HudViewT> {
    msgs.iter()
        .filter_map(|m| match m {
            MessageT::HudView(v) => Some(&**v),
            _ => None,
        })
        .collect()
}

/// Publish through the sim's message path and decode the
/// MenuView back off the wire (round-trip asserted).
fn published_menu_view(world: &mut World, reg: &DefRegistry) -> proto::MenuViewT {
    let msgs = world.ui_messages(reg);
    let view = menu_views(&msgs)[0].clone();
    let decoded = decode_message(&encode_message(&MessageT::MenuView(Box::new(view.clone()))))
        .expect("MenuView decodes");
    assert_eq!(
        decoded,
        MessageT::MenuView(Box::new(view.clone())),
        "MenuView round-trips byte-semantically"
    );
    view
}

fn carried_count(world: &World, reg: &DefRegistry, sid: &str) -> u16 {
    let id = reg.id_of(sim::defs::Kind::Item, sid);
    world
        .carried_items()
        .iter()
        .filter(|(s, _)| *s == id)
        .map(|(_, n)| *n)
        .sum()
}

#[test]
fn inventory_payload_document_matches_in_process() {
    let (mut world, reg) =
        blitz_menu::open_inventory_world(&defs_path(), &scene_path("parity_lab"))
            .expect("inventory staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::inventory_html(&mut world, &reg),
        "payload document == in-process document (inventory)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "inv-search",
        "inv-match-count",
        "tab-all",
        "inv-row-0",
        "inv-worn",
        "inv-capacity",
        "verb-examine",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
}

#[test]
fn crafting_payload_document_matches_in_process() {
    let (mut world, reg) = blitz_menu::open_crafting_world(&defs_path(), &scene_path("parity_lab"))
        .expect("crafting staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("crafting"));
    assert!(
        view.requirements.is_some(),
        "requirements verdict rides in the payload"
    );
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::crafting_html(&mut world, &reg),
        "payload document == in-process document (crafting)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "craft-search",
        "craft-match-count",
        "craft-can-craft",
        "craft-favorite",
        "craft-button",
        "craft-verdict",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(
        html.contains("[ Enter ] Craft pebble"),
        "craft button from the verdict: {html}"
    );
}

#[test]
fn character_payload_document_matches_in_process() {
    let (mut world, reg) =
        blitz_menu::open_character_world(&defs_path(), &scene_path("parity_lab"))
            .expect("character staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("character"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::character_html(&mut world, &reg),
        "payload document == in-process document (character)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "char-tabs",
        "char-tab-stats",
        "char-sections",
        "char-detail",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
}

#[test]
fn publish_ordering_modern_and_classic_single_frame() {
    // Modern gameplay: HudView + UiFrame, no MenuView.
    let (mut world, reg) =
        blitz_menu::open_hud_world(&defs_path(), &scene_path("parity_lab")).expect("hud staging");
    let msgs = world.ui_messages(&reg);
    assert_eq!(msgs.len(), 2, "HudView + UiFrame: {msgs:?}");
    assert!(matches!(msgs[0], MessageT::HudView(_)));
    assert!(matches!(msgs[1], MessageT::UiFrame(_)));
    // HudView round-trips.
    let hud = hud_views(&msgs)[0].clone();
    let decoded = decode_message(&encode_message(&MessageT::HudView(Box::new(hud.clone()))))
        .expect("HudView decodes");
    assert_eq!(decoded, MessageT::HudView(Box::new(hud)));

    // Modern inventory: HudView -> MenuView -> UiFrame.
    let (mut world, reg) =
        blitz_menu::open_inventory_world(&defs_path(), &scene_path("parity_lab"))
            .expect("inventory staging");
    let msgs = world.ui_messages(&reg);
    assert_eq!(msgs.len(), 3, "Hud + Menu + Frame: {msgs:?}");
    assert!(matches!(msgs[0], MessageT::HudView(_)));
    assert!(matches!(msgs[1], MessageT::MenuView(_)));
    assert!(matches!(msgs[2], MessageT::UiFrame(_)));

    // Modern crafting: HudView -> MenuView -> verdict -> UiFrame.
    let (mut world, reg) = blitz_menu::open_crafting_world(&defs_path(), &scene_path("parity_lab"))
        .expect("crafting staging");
    let msgs = world.ui_messages(&reg);
    assert_eq!(msgs.len(), 4, "Hud + Menu + Verdict + Frame: {msgs:?}");
    assert!(matches!(msgs[0], MessageT::HudView(_)));
    assert!(matches!(msgs[1], MessageT::MenuView(_)));
    assert!(matches!(msgs[2], MessageT::CraftRequirementsView(_)));
    assert!(matches!(msgs[3], MessageT::UiFrame(_)));

    // Classic gameplay and Classic inventory: a single
    // UiFrame, nothing else (the grid stands).
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    assert_eq!(world.ui.menu_style(), MenuStyle::Classic);
    let msgs = world.ui_messages(&reg);
    assert_eq!(msgs.len(), 1, "Classic gameplay is one UiFrame: {msgs:?}");
    assert!(matches!(msgs[0], MessageT::UiFrame(_)));
    world.apply_input(&reg, &key_input('i'));
    assert_eq!(world.ui_state(), sim::ui::UiState::Inventory);
    let msgs = world.ui_messages(&reg);
    assert_eq!(msgs.len(), 1, "Classic inventory is one UiFrame: {msgs:?}");
    assert!(matches!(msgs[0], MessageT::UiFrame(_)));
}

/// The live loop end to end for Inventory: sim publish ->
/// client pairing -> shares -> document from the share ->
/// click inputs -> sim apply -> world effect. Tab and
/// heading clicks route via `menu-action:<id>`, the verb
/// button via its `action_keys`, Examine is inert, search
/// is the documented menu-action follow-up, and a
/// right-click row is action + Enter.
#[test]
fn live_loop_inventory_click_routing() {
    let (mut world, reg) =
        blitz_menu::open_inventory_world(&defs_path(), &scene_path("parity_lab"))
            .expect("inventory staging");
    let menu_share: SharedMenuView = Arc::new(Mutex::new(None));
    let hud_share: SharedHudView = Arc::new(Mutex::new(None));
    let mut pairing = MenuViewPairing::new(Some(menu_share.clone()), Some(hud_share.clone()));
    // Feed the published sequence through the pairing in
    // stream order, as the client session does.
    for msg in world.ui_messages(&reg) {
        match msg {
            MessageT::HudView(v) => pairing.ingest_hud(*v),
            MessageT::MenuView(v) => pairing.ingest_menu(*v),
            MessageT::UiFrame(_) => pairing.ingest_frame(),
            _ => {}
        }
    }
    assert!(
        hud_share.lock().unwrap().is_some(),
        "HUD published to share"
    );
    let view = menu_share
        .lock()
        .unwrap()
        .clone()
        .expect("menu published to share");
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let click = |doc: &mut blitz_html::HtmlDocument, sel: &str, button: u8| {
        let (x, y) = center(&html, sel);
        blitz_menu::menu_click_inputs(doc, &view, x, y, button)
    };

    // Tab click: menu-action, applied -> tab switches.
    let inputs = click(&mut doc, "#tab-tools", 0).expect("tab click resolves");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].kind, InputKind::Text);
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:tab-tools"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.inventory_tab(), 3, "Tools tab applied");
    world.apply_input(&reg, &{
        let mut input = InputT::default();
        input.kind = InputKind::Text;
        input.text = Some("menu-action:tab-all".to_string());
        input.pressed = true;
        input
    });
    assert_eq!(world.ui.inventory_tab(), 0, "back to All");

    // Heading toggle click: menu-action with the toggle id,
    // applied -> the section collapses in the republish.
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let heading_id = view
        .rows
        .as_ref()
        .unwrap()
        .iter()
        .find(|r| r.kind == MenuRowKind::Heading)
        .and_then(|r| r.id.clone())
        .expect("a heading row");
    let toggle_id = heading_id.replacen("inv-heading-", "inv-toggle-", 1);
    let (x, y) = center(&html, &format!("#{toggle_id}"));
    let inputs =
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0).expect("toggle click resolves");
    assert_eq!(
        inputs[0].text.as_deref(),
        Some(format!("menu-action:{toggle_id}").as_str())
    );
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    let heading = view
        .rows
        .as_ref()
        .unwrap()
        .iter()
        .find(|r| r.id.as_deref() == Some(heading_id.as_str()))
        .expect("heading still published");
    assert!(heading.collapsed, "section collapsed after toggle click");
    // Expand again for the verb leg.
    for input in &inputs {
        world.apply_input(&reg, input);
    }

    // Examine: consumed, no input. Search: menu-action
    // (the '/' key is unsafe while editing — sim-lane
    // follow-up, see menu_click_inputs).
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#verb-examine");
    assert_eq!(
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0),
        Some(Vec::new()),
        "Examine click is inert"
    );
    let (x, y) = center(&html, "#inv-search");
    let inputs =
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0).expect("search click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:inv-search"));

    // Right-click a row: action + Enter -> item-action opens.
    let (x, y) = center(&html, "#inv-row-0");
    let inputs =
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 2).expect("right-click row resolves");
    assert_eq!(inputs.len(), 2, "action + Enter: {inputs:?}");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:inv-row-0"));
    assert_eq!(inputs[1].kind, InputKind::Key);
    assert_eq!(inputs[1].key_code, KEY_ENTER);
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::Inventory,
        "M2 right-click focuses detail verbs, no separate menu"
    );
    assert!(world.ui.uni_verbs_focused());
    // Back to Inventory, cursor to the rock (row order as
    // staged: Glock first after the right-click select).
    world.apply_input(&reg, &{
        let mut input = InputT::default();
        input.kind = InputKind::Key;
        input.key_code = 0x1001; // KEY_ESCAPE
        input.pressed = true;
        input
    });
    assert_eq!(world.ui_state(), sim::ui::UiState::Inventory);
    for _ in 0..5 {
        world.apply_input(&reg, &key_input('j'));
    }

    // Verb button via action_keys executes: Drop a rock —
    // carried rocks decrease by one.
    assert_eq!(carried_count(&world, &reg, "rock"), 3);
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("id=\"verb-drop\""), "Drop offered: {html}");
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#verb-drop");
    let inputs =
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0).expect("verb click resolves");
    assert_eq!(inputs.len(), 2, "Enter + verb hotkey: {inputs:?}");
    assert_eq!(inputs[0].key_code, KEY_ENTER);
    assert_eq!(inputs[1].kind, InputKind::Key);
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(
        carried_count(&world, &reg, "rock"),
        2,
        "Drop verb executed through action_keys (one rock of the stack dropped)"
    );
}

/// Craft button via action_keys executes the craft;
/// character tab/part clicks route via menu-action.
#[test]
fn live_loop_crafting_and_character_click_routing() {
    let (mut world, reg) = blitz_menu::open_crafting_world(&defs_path(), &scene_path("parity_lab"))
        .expect("crafting staging");
    assert_eq!(carried_count(&world, &reg, "pebble"), 0);
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#craft-button");
    let inputs =
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0).expect("craft button resolves");
    assert_eq!(inputs.len(), 1, "Craft sends Enter: {inputs:?}");
    assert_eq!(inputs[0].key_code, KEY_ENTER);
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(
        carried_count(&world, &reg, "pebble"),
        1,
        "craft executed through the payload button"
    );

    // Character: Stats tab (body map shown), part + tab clicks.
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    world.apply_input(&reg, &key_input('@'));
    assert_eq!(world.ui_state(), sim::ui::UiState::Character);
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("id=\"char-body-map\""), "body map on Stats");
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#char-part-0");
    let inputs =
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0).expect("part click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:char-part-0"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.character_part(), 0, "head part selected");
    let (x, y) = center(&html, "#char-tab-skills");
    let inputs =
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0).expect("tab click resolves");
    assert_eq!(
        inputs[0].text.as_deref(),
        Some("menu-action:char-tab-skills")
    );
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(
        world.ui.character_tab(),
        sim::ui::CharacterTab::Skills,
        "Skills tab applied"
    );
}

/// HUD facts == Classic sidebar facts: the same staging
/// driven Classic (grid sidebar) and Modern (HudView) —
/// every sidebar fact the Classic grid shows still rides
/// in the HudView payload; the HUD document shows the
/// mockup-03 essentials subset (the dropped fields live
/// on Character/Look, minimap dropped outright).
#[test]
fn hud_facts_match_classic_sidebar() {
    // Modern leg.
    let (mut modern, reg) =
        blitz_menu::open_hud_world(&defs_path(), &scene_path("parity_lab")).expect("hud staging");
    let msgs = modern.ui_messages(&reg);
    let hud = hud_views(&msgs)[0].clone();
    let hud_html = blitz_menu::hud_html(&hud);
    // Classic leg: same wear staging, Classic style.
    let reg_c = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut classic = World::from_scene(&reg_c, &scene).expect("world builds");
    classic.snapshot(&reg_c);
    for _ in 0..2 {
        classic.apply_input(&reg_c, &key_input('W'));
        classic.apply_input(&reg_c, &enter_input());
    }
    assert_eq!(classic.ui.menu_style(), MenuStyle::Classic);
    let _ = classic.ui_messages(&reg_c);
    let grid = classic.ui_grid().row_strings().join("\n");

    let sidebar = hud.sidebar.as_ref().expect("sidebar lines");
    assert!(!sidebar.is_empty(), "sidebar facts published");
    // Essentials (mockup 03) in the document; dropped
    // fields published but not drawn.
    for label in ["Stam", "Move", "Weight", "Place", "Time"] {
        let line = sidebar
            .iter()
            .find(|l| l.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("{label} in HudView sidebar"));
        let value = line.value.as_deref().unwrap_or("");
        assert!(
            hud_html.contains(label) && hud_html.contains(value),
            "HUD document carries essential {label}={value}"
        );
    }
    for label in ["Str", "Dex", "Int", "Per", "Weather", "Moon", "Weariness"] {
        assert!(
            sidebar.iter().any(|l| l.label.as_deref() == Some(label)),
            "{label} still published in payload"
        );
        assert!(
            !hud_html.contains(label),
            "dropped field {label} not in HUD document"
        );
    }
    assert!(
        sidebar.iter().any(|l| l.label.as_deref() == Some("minimap")),
        "minimap rows still published"
    );
    assert!(!hud_html.contains("hud-minimap"), "minimap not drawn");
    // The headline sidebar facts are in the Classic grid
    // too — same facts, two renderers.
    for label in ["Stam", "Speed", "Str", "Dex", "Int", "Per", "Weight"] {
        let line = sidebar
            .iter()
            .find(|l| l.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("{label} in HudView sidebar"));
        let value = line.value.as_deref().unwrap_or("");
        assert!(grid.contains(label), "Classic grid shows {label}:\n{grid}");
        assert!(
            grid.contains(value),
            "Classic grid shows {label} value {value}:\n{grid}"
        );
    }
    // Body parts + log ride in the document.
    let parts = hud.body_parts.as_ref().expect("body parts");
    assert_eq!(parts.len(), 6, "six body parts");
    for part in parts {
        assert!(hud_html.contains(part.label.as_deref().unwrap_or("")));
        assert!(hud_html.contains(part.value.as_deref().unwrap_or("")));
    }
    // Structured entries: every segment's text rides in
    // the document (spans break contiguity by design).
    let entries = hud.log_entries.as_ref().expect("structured log entries");
    assert!(!entries.is_empty(), "log entries published");
    for entry in entries {
        for seg in entry.segments.as_ref().expect("segments") {
            let text = seg.text.as_deref().unwrap_or("");
            assert!(
                hud_html.contains(text),
                "log segment in HUD: {text:?}"
            );
        }
    }
    assert!(hud_html.contains("id=\"hud-sidebar\""));
    assert!(hud_html.contains("id=\"hud-log\""));
}

/// Modern suppression, pixel level: with a Blitz HUD (or
/// menu) seated, the sim grid UI does not draw — the
/// frame with grid+HUD is byte-identical to HUD alone,
/// while Classic (grid alone) differs. GPU gate: skips
/// loudly with no adapter.
#[test]
fn modern_frame_suppresses_sim_grid_pixels() {
    let gpu = pollster::block_on(async {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .ok()?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("menu-view-gate-device"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()?;
        Some((instance, adapter, device, queue))
    });
    let Some((instance, adapter, device, queue)) = gpu else {
        eprintln!(
            "================================================================\n\
             modern_frame_suppresses_sim_grid_pixels: NOT RUN — no wgpu adapter.\n\
             This run proves NOTHING about Modern suppression.\n\
             ================================================================"
        );
        return;
    };
    let size = (640, 360);
    // A real HudView payload + HUD texture.
    let (mut world, reg) =
        blitz_menu::open_hud_world(&defs_path(), &scene_path("parity_lab")).expect("hud staging");
    let msgs = world.ui_messages(&reg);
    let hud = hud_views(&msgs)[0].clone();
    let mut renderer =
        blitz_menu::BlitzMenuRenderer::new(&instance, &adapter, &device, &queue, size.0, size.1)
            .expect("blitz renderer");
    let mut hud_doc = blitz_menu::build_hud_document(&hud, size.0, size.1);
    renderer.render(&mut hud_doc).expect("hud render");
    let hud_frame = engine::frame::BlitzUiFrame {
        texture: renderer.texture().clone(),
        view: renderer.srgb_view().clone(),
        size,
    };
    // The sim grid UI (stub sidebar frame).
    let (store, note) = engine::frame::stub_ui_store(size.0, size.1, false).expect("stub ui");
    let prepared = engine::frame::prepare_ui(&store, &note).expect("prepare ui");

    let render = |args: &engine::capture::CaptureArgs| -> Vec<u8> {
        let outcome = engine::frame::render_frame(&device, &queue, args).expect("render_frame");
        let (img, _) =
            engine::frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
                .expect("readback");
        img.into_raw()
    };
    let mut base = engine::capture::CaptureArgs::default();
    base.size = size;

    let mut classic = base.clone();
    classic.ui = Some(prepared.clone());
    let classic_px = render(&classic);

    let mut hud_only = base.clone();
    hud_only.blitz_hud = Some(hud_frame.clone());
    let hud_px = render(&hud_only);

    let mut modern = base.clone();
    modern.ui = Some(prepared.clone());
    modern.blitz_hud = Some(hud_frame.clone());
    let modern_px = render(&modern);

    assert_eq!(
        modern_px, hud_px,
        "grid+HUD == HUD alone: the sim grid does not draw under Modern"
    );
    assert_ne!(
        classic_px, modern_px,
        "Classic grid frame differs from the Modern HUD frame"
    );

    // Same for a seated Blitz menu (no HUD).
    let mut menu_only = base.clone();
    menu_only.blitz_ui = Some(hud_frame.clone());
    let menu_px = render(&menu_only);
    let mut menu_and_grid = base.clone();
    menu_and_grid.ui = Some(prepared);
    menu_and_grid.blitz_ui = Some(hud_frame);
    assert_eq!(
        render(&menu_and_grid),
        menu_px,
        "grid+menu == menu alone: suppression holds for blitz_ui too"
    );
}

#[test]
fn right_click_menu_panel_is_menu_owned_not_ground() {
    // Joey 2026-12-14: a right-click on an open Blitz menu
    // panel — including empty panel area with no element —
    // is the menu's (back out, CDDA MOUSE_RIGHT), never a
    // ground pick. The panel hit-test is what lets the
    // engine tell panel from HUD-behind-menu and bare
    // world.
    let (mut world, reg) =
        blitz_menu::open_inventory_world(&defs_path(), &scene_path("parity_lab"))
            .expect("inventory staging");
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    // A row and the detail panel are menu-owned.
    for sel in ["#inv-row-0", "#inv-detail", "#inv-list-panel"] {
        let (x, y) = center(&html, sel);
        assert!(
            blitz_menu::point_on_menu_panel(&mut doc, x, y),
            "{sel} centre ({x}, {y}) is on a menu panel"
        );
    }
    // Empty panel area: no element resolves for button 2,
    // but the point is still panel-owned, so the engine
    // forwards the grid right-button (back out) instead
    // of treating it as HUD/ground.
    let (x, y) = center(&html, "#inv-detail");
    assert_eq!(
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 2),
        None,
        "empty detail panel resolves no right-click element"
    );
    assert!(blitz_menu::point_on_menu_panel(&mut doc, x, y));
    // Bare world corner: not panel-owned.
    assert!(!blitz_menu::point_on_menu_panel(&mut doc, 4.0, 4.0));
}

// ---------------------------------------------------------------------
// Slice 8b: live-loop publish for the remaining Modern menus
// (selectors/FO4 transfer + amount popup, palette, look +
// extended description, targeting, wait, message log, main
// menu, context dropdown). HUD publishes in every Modern
// state; the interim 8a guard is gone. Each menu: publish
// order HudView -> MenuView -> UiFrame, payload round-trip,
// document from the payload alone byte-identical to the
// in-process document, click routing through
// `menu_click_inputs` applied to the sim with world effects.
// ---------------------------------------------------------------------

fn esc_input() -> InputT {
    let mut input = InputT::default();
    input.kind = InputKind::Key;
    input.key_code = 0x1001;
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

fn open_modern(keys: &str) -> (World, DefRegistry) {
    let reg = DefRegistry::load(&defs_path()).expect("registry loads");
    let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
    let mut world = World::from_scene(&reg, &scene).expect("world builds");
    world.snapshot(&reg);
    world.ui.set_menu_style(MenuStyle::Modern);
    for c in keys.chars() {
        world.apply_input(&reg, &key_input(c));
    }
    (world, reg)
}

/// Publish and assert the 8b pairing: HudView, MenuView,
/// UiFrame — in that order, nothing else. Returns both
/// payloads (MenuView round-tripped through the wire).
fn published_pair(world: &mut World, reg: &DefRegistry) -> (proto::HudViewT, proto::MenuViewT) {
    let msgs = world.ui_messages(reg);
    assert_eq!(msgs.len(), 3, "Hud + Menu + Frame: {msgs:?}");
    assert!(matches!(msgs[0], MessageT::HudView(_)), "HudView first");
    assert!(matches!(msgs[1], MessageT::MenuView(_)), "MenuView second");
    assert!(matches!(msgs[2], MessageT::UiFrame(_)), "UiFrame last");
    let hud = hud_views(&msgs)[0].clone();
    let view = menu_views(&msgs)[0].clone();
    let decoded = decode_message(&encode_message(&MessageT::MenuView(Box::new(view.clone()))))
        .expect("MenuView decodes");
    assert_eq!(
        decoded,
        MessageT::MenuView(Box::new(view.clone())),
        "MenuView round-trips byte-semantically"
    );
    (hud, view)
}

/// One live-loop click: document from the payload alone,
/// hit-test the selector's centre, resolve inputs through
/// `menu_click_inputs`, apply them to the sim. Returns the
/// resolved inputs.
fn live_click(
    world: &mut World,
    reg: &DefRegistry,
    view: &proto::MenuViewT,
    selector: &str,
) -> Vec<InputT> {
    let html = blitz_menu::menu_view_html(view);
    let mut doc = blitz_menu::build_menu_document(view, W, H);
    let (x, y) = center(&html, selector);
    let inputs = blitz_menu::menu_click_inputs(&mut doc, view, x, y, 0)
        .unwrap_or_else(|| panic!("click on {selector} resolves in {}", html));
    for input in &inputs {
        world.apply_input(reg, input);
    }
    inputs
}

#[test]
fn transfer_payload_document_and_clicks() {
    let (mut world, reg) =
        blitz_menu::open_pickup_world(&defs_path(), &scene_path("parity_lab"))
            .expect("pickup staging");
    assert_eq!(world.ui_state(), sim::ui::UiState::Pickup);
    let turn = world.game_turn;
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"), "M2 unified transfer mode");
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::selector_html(&mut world, &reg),
        "payload document == in-process document (transfer)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "tr-panel-left",
        "tr-panel-right",
        "tr-detail",
        "tr-amount-option",
        "tr-transfer",
        "tr-amount",
        "tr-take-all",
        "tr-sort",
        "tr-exit",
        "tr-cat-left-next",
        "tr-cat-right-prev",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(!html.contains("id=\"tr-prompt\""), "popup not open yet");
    // Right-click on a transfer row resolves no element
    // (only Inventory rows are right-click actions); the
    // panel is menu-owned so the engine backs out instead
    // of picking the ground behind (Joey 2026-12-14).
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#tr-row-right-0");
    assert_eq!(
        blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 2),
        None,
        "transfer row right-click is not an action"
    );
    assert!(blitz_menu::point_on_menu_panel(&mut doc, x, y));
    let (x, y) = center(&html, "#tr-detail");
    assert!(blitz_menu::point_on_menu_panel(&mut doc, x, y));

    // Amount option (mouse-only) opens the popup; the
    // republish carries it and the document still matches.
    let inputs = live_click(&mut world, &reg, &view, "#tr-amount-option");
    assert_eq!(
        inputs[0].text.as_deref(),
        Some("menu-action:tr-amount-option")
    );
    assert_eq!(world.game_turn, turn, "popup opening costs no turn");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::selector_html(&mut world, &reg),
        "payload document == in-process document (amount popup)"
    );
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("id=\"tr-prompt\""), "popup in document");
    assert!(html.contains("Take amount: rock"), "popup title: {html}");
    assert!(html.contains("5 / 5"), "whole-stack default: {html}");
    // Quick choice Half (mouse-only), then [-] via its key.
    live_click(&mut world, &reg, &view, "#tr-prompt-half");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert!(
        blitz_menu::menu_view_html(&view).contains("2 / 5"),
        "half quick choice"
    );
    let inputs = live_click(&mut world, &reg, &view, "#tr-prompt-minus");
    assert_eq!(inputs[0].key_code, '-' as i32, "stepper sends its key");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert!(
        blitz_menu::menu_view_html(&view).contains("1 / 5"),
        "stepper lowered to 1"
    );
    // Confirm via Enter: exactly 1 rock moves, 1 turn.
    let inputs = live_click(&mut world, &reg, &view, "#tr-prompt-confirm");
    assert_eq!(inputs[0].key_code, KEY_ENTER);
    assert_eq!(world.ui_state(), sim::ui::UiState::Pickup, "screen stays open");
    assert_eq!(world.game_turn, turn + 1, "one unit, one turn");
    assert_eq!(
        world.tile_items([4, 8, 0]).map(|t| t.1),
        Some(4),
        "pile 5 -> 4"
    );
    // Category arrow + sort are mouse-only and republish.
    let (_hud, view) = published_pair(&mut world, &reg);
    live_click(&mut world, &reg, &view, "#tr-cat-left-next");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::selector_html(&mut world, &reg),
        "document matches after category cycle"
    );
    live_click(&mut world, &reg, &view, "#tr-cat-left-prev");
    let (_hud, view) = published_pair(&mut world, &reg);
    live_click(&mut world, &reg, &view, "#tr-sort");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert!(
        blitz_menu::menu_view_html(&view).contains("Sort: Weight"),
        "sort cycled"
    );
    live_click(&mut world, &reg, &view, "#tr-sort");
    let (_hud, view) = published_pair(&mut world, &reg);
    live_click(&mut world, &reg, &view, "#tr-sort");
    // TAKE ALL (mouse-only) empties the pile.
    let (_hud, view) = published_pair(&mut world, &reg);
    let inputs = live_click(&mut world, &reg, &view, "#tr-take-all");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:tr-take-all"));
    assert!(
        world.tile_stacks([4, 8, 0]).is_empty(),
        "pile emptied by take all"
    );
    // Ground row click transfers the whole stack at once
    // (fast path): drop a carried stack first via its row.
    let (_hud, view) = published_pair(&mut world, &reg);
    let rock_row = view
        .rows
        .as_ref()
        .unwrap()
        .iter()
        .find(|r| {
            r.id.as_deref().is_some_and(|id| id.starts_with("tr-row-left-"))
                && r.label.as_deref() == Some("rock")
        })
        .and_then(|r| r.id.clone())
        .expect("carried rock row");
    let carried_rocks = carried_count(&world, &reg, "rock");
    live_click(&mut world, &reg, &view, &format!("#{rock_row}"));
    assert_eq!(
        carried_count(&world, &reg, "rock"),
        0,
        "row click dropped the whole carried rock stack"
    );
    assert_eq!(
        world.tile_items([4, 8, 0]).map(|t| t.1),
        Some(carried_rocks),
        "stack landed on the ground tile"
    );
    // EXIT via Esc: back to Gameplay, HUD-only publish.
    let (_hud, view) = published_pair(&mut world, &reg);
    let inputs = live_click(&mut world, &reg, &view, "#tr-exit");
    assert_eq!(inputs[0].key_code, 0x1001, "EXIT sends Esc");
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);
    let msgs = world.ui_messages(&reg);
    assert_eq!(msgs.len(), 2, "Hud + Frame after exit: {msgs:?}");
    assert!(matches!(msgs[0], MessageT::HudView(_)));
}

#[test]
fn selector_and_item_action_payload_documents_and_clicks() {
    // VerbSelect (wield): mockup-06 selector document.
    let (mut world, reg) = open_modern("w");
    assert_eq!(world.ui_state(), sim::ui::UiState::VerbSelect);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"), "M2 unified verb mode");
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::selector_html(&mut world, &reg),
        "payload document == in-process document (verb selector)"
    );
    // Row click selects (mouse-only), heading toggles,
    // search click opens filter entry.
    let inputs = live_click(&mut world, &reg, &view, "#sel-row-1");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:sel-row-1"));
    assert_eq!(world.ui.cursor(), 1, "row click selected");
    let (_hud, view) = published_pair(&mut world, &reg);
    let heading_id = view
        .rows
        .as_ref()
        .unwrap()
        .iter()
        .find(|r| r.kind == MenuRowKind::Heading)
        .and_then(|r| r.id.clone())
        .expect("a heading row");
    let toggle_id = heading_id.replacen("sel-heading-", "sel-toggle-", 1);
    live_click(&mut world, &reg, &view, &format!("#{toggle_id}"));
    let (_hud, view) = published_pair(&mut world, &reg);
    let heading = view
        .rows
        .as_ref()
        .unwrap()
        .iter()
        .find(|r| r.id.as_deref() == Some(heading_id.as_str()))
        .expect("heading still published");
    assert!(heading.collapsed, "section collapsed after toggle click");
    live_click(&mut world, &reg, &view, &format!("#{toggle_id}"));
    let (_hud, view) = published_pair(&mut world, &reg);
    let inputs = live_click(&mut world, &reg, &view, "#sel-search");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:sel-search"));
    assert!(world.ui.sel_editing(), "search click opened filter entry");
    world.apply_input(&reg, &esc_input());
    // Confirm via Enter executes the verb (wield).
    let (_hud, view) = published_pair(&mut world, &reg);
    let inputs = live_click(&mut world, &reg, &view, "#sel-confirm");
    assert_eq!(inputs[0].key_code, KEY_ENTER);
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "wield executed");

    // M2: Enter focuses detail verbs (no ItemAction
    // state in Modern); verb button executes via
    // Enter+hotkey action_keys.
    let (mut world, reg) =
        blitz_menu::open_inventory_world(&defs_path(), &scene_path("parity_lab"))
            .expect("inventory staging");
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::Inventory);
    assert!(world.ui.uni_verbs_focused());
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::inventory_html(&mut world, &reg),
        "payload document == in-process document (unified browse)"
    );
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("id=\"verb-drop\""), "Drop offered: {html}");
    assert!(html.contains("PROPERTIES"), "properties block: {html}");
    assert!(html.contains("durability"), "durability bars: {html}");
    assert!(html.contains("id=\"uni-src-ground\""), "source picker: {html}");
    let rocks = carried_count(&world, &reg, "rock");
    // Cursor to rock row first (verb buttons act on cursor).
    let inputs = live_click(&mut world, &reg, &view, "#verb-drop");
    assert_eq!(inputs.len(), 1, "focused: verb button sends hotkey only");
    assert_eq!(inputs[0].key_code, 'd' as i32);
    assert_eq!(
        carried_count(&world, &reg, "rock"),
        rocks - 1,
        "Drop verb executed through the payload button"
    );
}

#[test]
fn palette_payload_document_and_click() {
    let (mut world, reg) =
        blitz_menu::open_palette_world(&defs_path(), &scene_path("parity_lab"))
            .expect("palette staging");
    assert_eq!(world.ui_state(), sim::ui::UiState::Palette);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("palette"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::palette_html(&world),
        "payload document == in-process document (palette)"
    );
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("id=\"pal-row-0\""), "entries in document");
    // The palette panel is menu-owned for right-clicks.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#pal-panel");
    assert!(blitz_menu::point_on_menu_panel(&mut doc, x, y));
    // Row click selects + Enter: Eat opens the consume
    // selector through its key's path.
    let inputs = live_click(&mut world, &reg, &view, "#pal-row-0");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:pal-row-0"));
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::VerbSelect,
        "palette Eat executed"
    );
    // F4 over the selector reopens the palette; F4 inside
    // closes it back — publish follows both ways.
    world.apply_input(&reg, &key_code_input(0x1104));
    assert_eq!(world.ui_state(), sim::ui::UiState::Palette);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("palette"));
    world.apply_input(&reg, &key_code_input(0x1104));
    assert_eq!(world.ui_state(), sim::ui::UiState::VerbSelect);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"), "M2 unified verb mode");
}

#[test]
fn look_extended_targeting_payload_documents_and_clicks() {
    let (mut world, reg) =
        blitz_menu::open_look_world(&defs_path(), &scene_path("parity_lab"))
            .expect("look staging");
    assert_eq!(world.ui_state(), sim::ui::UiState::LookAround);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("look"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::look_html(&world, &reg),
        "payload document == in-process document (look)"
    );
    let html = blitz_menu::menu_view_html(&view);
    // Panel-owned vs bare world: the engine picks a tile
    // only off-panel (look click-through), and a
    // right-click on the panel backs out, never picks.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#rem-extended");
    assert!(blitz_menu::point_on_menu_panel(&mut doc, x, y));
    assert!(!blitz_menu::point_on_menu_panel(&mut doc, 4.0, 4.0));
    // Direction pad sends the vi key.
    let before = world.ui.look_cursor();
    let inputs = live_click(&mut world, &reg, &view, "#rem-dir-0-1");
    assert_eq!(inputs[0].key_code, 'j' as i32, "pad sends j");
    assert_eq!(world.ui.look_cursor()[1], before[1] + 1, "cursor moved south");
    // Extended description button + tab + back.
    let (_hud, view) = published_pair(&mut world, &reg);
    live_click(&mut world, &reg, &view, "#rem-extended");
    assert_eq!(world.ui_state(), sim::ui::UiState::ExtendedDesc);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("extended-desc"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::extended_desc_html(&world, &reg),
        "payload document == in-process document (extended desc)"
    );
    let inputs = live_click(&mut world, &reg, &view, "#rem-desc-t");
    assert_eq!(inputs[0].key_code, 't' as i32, "tab sends its CDDA key");
    assert_eq!(world.ui.desc_tab(), sim::ui::DescTab::Terrain);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::extended_desc_html(&world, &reg),
        "document matches on the terrain tab"
    );
    live_click(&mut world, &reg, &view, "#rem-close");
    assert_eq!(world.ui_state(), sim::ui::UiState::LookAround, "back to look");
    // Fast-scroll toggle via its key, then Esc out.
    let (_hud, view) = published_pair(&mut world, &reg);
    let fast = world.ui.look_fast_scroll();
    live_click(&mut world, &reg, &view, "#rem-fast");
    assert_eq!(world.ui.look_fast_scroll(), !fast, "fast scroll toggled");
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Targeting (fire): mode switch + confirm execute.
    let (mut world, reg) =
        blitz_menu::open_targeting_world(&defs_path(), &scene_path("parity_lab"))
            .expect("targeting staging");
    assert_eq!(world.ui_state(), sim::ui::UiState::Targeting);
    let turn = world.game_turn;
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("targeting"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::look_html(&world, &reg),
        "payload document == in-process document (targeting)"
    );
    live_click(&mut world, &reg, &view, "#rem-mode");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert!(
        blitz_menu::menu_view_html(&view).contains("Mode: Burst (3)"),
        "burst shown after mode click"
    );
    assert_eq!(world.game_turn, turn, "mode switch costs no turn");
    let inputs = live_click(&mut world, &reg, &view, "#rem-confirm");
    assert_eq!(inputs[0].key_code, KEY_ENTER);
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay, "shot fired");
    assert_eq!(world.game_turn, turn + 1, "firing costs one turn");
}

#[test]
fn wait_log_main_menu_payload_documents_and_clicks() {
    // Wait picker: row click executes through its hotkey.
    let (mut world, reg) = open_modern("|");
    assert_eq!(world.ui_state(), sim::ui::UiState::WaitMenu);
    let turn = world.game_turn;
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("wait"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::wait_html(&world, &reg),
        "payload document == in-process document (wait)"
    );
    live_click(&mut world, &reg, &view, "#rem-wait-1");
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);
    assert_eq!(world.game_turn, turn + 60, "second entry = 1 minute");

    // Message log: search, filter, clear, close.
    let (mut world, reg) = open_modern("hg");
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &esc_input());
    world.apply_input(&reg, &key_input('P'));
    assert_eq!(world.ui_state(), sim::ui::UiState::MessageLog);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("message-log"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::log_html(&world, &reg),
        "payload document == in-process document (message log)"
    );
    let inputs = live_click(&mut world, &reg, &view, "#rem-log-search");
    assert_eq!(
        inputs[0].text.as_deref(),
        Some("menu-action:rem-log-search")
    );
    for c in "hammer".chars() {
        world.apply_input(&reg, &key_input(c));
    }
    world.apply_input(&reg, &enter_input());
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.match_count, 1, "one filtered message");
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::log_html(&world, &reg),
        "document matches filtered"
    );
    live_click(&mut world, &reg, &view, "#rem-log-clear");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert!(
        !blitz_menu::menu_view_html(&view).contains("Search: hammer"),
        "filter cleared"
    );
    live_click(&mut world, &reg, &view, "#rem-close");
    assert_eq!(world.ui_state(), sim::ui::UiState::Gameplay);

    // Main menu: tabs via hotkeys, Options item opens.
    let (mut world, reg) =
        blitz_menu::open_main_menu_world(&defs_path(), &scene_path("parity_lab"))
            .expect("main menu staging");
    assert_eq!(world.ui_state(), sim::ui::UiState::MainMenu);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("main-menu"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::main_menu_html(&world, &reg),
        "payload document == in-process document (main menu)"
    );
    // MOTD text tab.
    live_click(&mut world, &reg, &view, "#rem-menu-tab-0");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::main_menu_html(&world, &reg),
        "document matches on the MOTD tab"
    );
    // Settings tab, then Options item (mouse-only).
    live_click(&mut world, &reg, &view, "#rem-menu-tab-5");
    let (_hud, view) = published_pair(&mut world, &reg);
    let inputs = live_click(&mut world, &reg, &view, "#rem-menu-item-0");
    assert_eq!(
        inputs[0].text.as_deref(),
        Some("menu-action:rem-menu-item-0")
    );
    assert_eq!(world.ui_state(), sim::ui::UiState::Options, "Options opens");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("options"));
    world.apply_input(&reg, &esc_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::MainMenu, "Esc back");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("main-menu"));
}

#[test]
fn context_payload_document_and_clicks() {
    let (mut world, reg) =
        blitz_menu::open_context_world(&defs_path(), &scene_path("parity_lab"))
            .expect("context staging");
    assert_eq!(world.ui_state(), sim::ui::UiState::ContextMenu);
    let turn = world.game_turn;
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("context"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::context_html(&world, &reg),
        "payload document == in-process document (context dropdown)"
    );
    let html = blitz_menu::menu_view_html(&view);
    // Click elsewhere resolves no element (the engine
    // closes with Esc); the panel itself is menu-owned.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    assert_eq!(
        blitz_menu::menu_click_inputs(&mut doc, &view, 30.0, 30.0, 0),
        None,
        "click elsewhere hits no entry"
    );
    assert!(!blitz_menu::point_on_menu_panel(&mut doc, 30.0, 30.0));
    let pick_up = view
        .rows
        .as_ref()
        .unwrap()
        .iter()
        .find(|r| r.label.as_deref() == Some("Pick up"))
        .and_then(|r| r.id.clone())
        .expect("Pick up entry");
    let (x, y) = center(&html, &format!("#{pick_up}"));
    assert!(blitz_menu::point_on_menu_panel(&mut doc, x, y));
    // Entry click executes (mouse-only dispatch).
    let inputs = live_click(&mut world, &reg, &view, &format!("#{pick_up}"));
    assert_eq!(
        inputs[0].text.as_deref(),
        Some(format!("menu-action:{pick_up}").as_str())
    );
    assert_eq!(
        world.ui_state(),
        sim::ui::UiState::DropAdjacent,
        "Pick up opens the transfer screen"
    );
    assert_eq!(world.game_turn, turn, "opening costs no turn");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"));
}

#[test]
fn publish_every_modern_state_and_classic_single_frame() {
    // (drive, expected menu_id; None = HUD only)
    let cases: &[(&str, Option<&str>)] = &[
        ("", None),
        ("i", Some("inventory")),
        // Crafting publishes Hud+Menu+Verdict+Frame;
        // covered by publish_ordering_modern_and_classic.
        ("@", Some("character")),
        ("hg", Some("inventory")),
        ("d", Some("inventory")),
        ("w", Some("inventory")),
        (";", Some("look")),
        (";e", Some("extended-desc")),
        ("|", Some("wait")),
        ("P", Some("message-log")),
        // M3 Character family; Modern + is Equipment.
        ("p", Some("bionics")),
        ("[", Some("mutations")),
        ("N", Some("medical")),
        ("{", Some("medical")),
        ("+", Some("equipment")),
        // M4 Construction / Zones.
        ("*", Some("construction")),
        ("Y", Some("zones")),
        // M5 Overmap.
        ("m", Some("overmap")),
    ];
    for (keys, menu_id) in cases {
        let (mut world, reg) = open_modern(keys);
        let msgs = world.ui_messages(&reg);
        match menu_id {
            None => {
                assert_eq!(msgs.len(), 2, "Modern {keys:?}: Hud + Frame: {msgs:?}");
                assert!(matches!(msgs[0], MessageT::HudView(_)));
                assert!(matches!(msgs[1], MessageT::UiFrame(_)));
            }
            Some(id) => {
                let (_hud, view) = published_pair(&mut world, &reg);
                assert_eq!(view.menu_id.as_deref(), Some(*id), "Modern {keys:?}");
            }
        }
        // Classic twin: exactly one UiFrame, grid stands.
        let reg_c = DefRegistry::load(&defs_path()).expect("registry loads");
        let scene = Scene::load_file(&scene_path("parity_lab")).expect("parity_lab loads");
        let mut classic = World::from_scene(&reg_c, &scene).expect("world builds");
        classic.snapshot(&reg_c);
        assert_eq!(classic.ui.menu_style(), MenuStyle::Classic);
        for c in keys.chars() {
            classic.apply_input(&reg_c, &key_input(c));
        }
        let msgs = classic.ui_messages(&reg_c);
        assert_eq!(
            msgs.len(),
            1,
            "Classic {keys:?} is one UiFrame: {msgs:?}"
        );
        assert!(matches!(msgs[0], MessageT::UiFrame(_)));
    }
    // States the key table cannot reach directly.
    // M2: Enter in Inventory focuses detail verbs (unified).
    let (mut world, reg) = open_modern("i");
    world.apply_input(&reg, &enter_input());
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"));
    // Palette (F4).
    let (mut world, reg) = open_modern("");
    world.apply_input(&reg, &key_code_input(0x1104));
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("palette"));
    // Targeting (wield Glock, f).
    let (mut world, reg) = open_modern("w");
    world.apply_input(&reg, &key_input('j'));
    world.apply_input(&reg, &enter_input());
    world.apply_input(&reg, &key_input('f'));
    assert_eq!(world.ui_state(), sim::ui::UiState::Targeting);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("targeting"));
    // MainMenu + Options under global Modern.
    let (mut world, reg) =
        blitz_menu::open_main_menu_world(&defs_path(), &scene_path("parity_lab"))
            .expect("main menu staging");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("main-menu"));
    world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui_state(), sim::ui::UiState::Options);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("options"));
    // ContextMenu.
    let (mut world, reg) =
        blitz_menu::open_context_world(&defs_path(), &scene_path("parity_lab"))
            .expect("context staging");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("context"));
    // Per-menu Classic override under global Modern: that
    // menu is Classic — no HUD, no MenuView, the grid
    // stands exactly as Classic (a seated HUD would
    // suppress the Classic grid it must show).
    let (mut world, reg) = open_modern("");
    world
        .ui
        .set_menu_override(sim::ui::MenuId::Inventory, Some(MenuStyle::Classic));
    world.apply_input(&reg, &key_input('i'));
    assert_eq!(world.ui_state(), sim::ui::UiState::Inventory);
    let msgs = world.ui_messages(&reg);
    assert_eq!(
        msgs.len(),
        1,
        "Classic-overridden inventory is one UiFrame: {msgs:?}"
    );
    assert!(matches!(msgs[0], MessageT::UiFrame(_)));
}

/// Suppression with an 8b menu + HUD seated (transfer):
/// grid+HUD+menu == HUD+menu byte-for-byte; Classic grid
/// alone differs. GPU gate: skips loudly with no adapter.
#[test]
fn modern_8b_frame_suppresses_sim_grid_pixels() {
    let gpu = pollster::block_on(async {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .ok()?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("menu-view-gate-8b-device"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()?;
        Some((instance, adapter, device, queue))
    });
    let Some((instance, adapter, device, queue)) = gpu else {
        eprintln!(
            "================================================================\n\
             modern_8b_frame_suppresses_sim_grid_pixels: NOT RUN — no wgpu adapter.\n\
             This run proves NOTHING about Modern suppression.\n\
             ================================================================"
        );
        return;
    };
    let size = (640, 360);
    let (mut world, reg) =
        blitz_menu::open_pickup_world(&defs_path(), &scene_path("parity_lab"))
            .expect("pickup staging");
    let (hud, view) = published_pair(&mut world, &reg);
    let seat = |doc: &mut blitz_html::HtmlDocument| {
        let mut renderer =
            blitz_menu::BlitzMenuRenderer::new(&instance, &adapter, &device, &queue, size.0, size.1)
                .expect("blitz renderer");
        renderer.render(doc).expect("blitz render");
        engine::frame::BlitzUiFrame {
            texture: renderer.texture().clone(),
            view: renderer.srgb_view().clone(),
            size,
        }
    };
    let hud_frame = seat(&mut blitz_menu::build_hud_document(&hud, size.0, size.1));
    let menu_frame = seat(&mut blitz_menu::build_menu_document(&view, size.0, size.1));
    let (store, note) = engine::frame::stub_ui_store(size.0, size.1, false).expect("stub ui");
    let prepared = engine::frame::prepare_ui(&store, &note).expect("prepare ui");
    let render = |args: &engine::capture::CaptureArgs| -> Vec<u8> {
        let outcome = engine::frame::render_frame(&device, &queue, args).expect("render_frame");
        let (img, _) =
            engine::frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
                .expect("readback");
        img.into_raw()
    };
    let mut base = engine::capture::CaptureArgs::default();
    base.size = size;
    let mut classic = base.clone();
    classic.ui = Some(prepared.clone());
    let classic_px = render(&classic);
    let mut modern = base.clone();
    modern.blitz_hud = Some(hud_frame.clone());
    modern.blitz_ui = Some(menu_frame.clone());
    let modern_px = render(&modern);
    let mut modern_grid = base.clone();
    modern_grid.ui = Some(prepared);
    modern_grid.blitz_hud = Some(hud_frame);
    modern_grid.blitz_ui = Some(menu_frame);
    assert_eq!(
        render(&modern_grid),
        modern_px,
        "grid+HUD+transfer == HUD+transfer: no sim grid under Modern"
    );
    assert_ne!(
        classic_px, modern_px,
        "Classic grid frame differs from the Modern transfer frame"
    );
}

/// M1: Help payload document == in-process document,
/// and document clicks route (tab/search/row/open)
/// through menu-action / action_keys to the sim.
#[test]
fn help_payload_document_matches_and_clicks_route() {
    let (mut world, reg) =
        blitz_menu::open_help_world(&defs_path(), &scene_path("parity_lab"))
            .expect("help staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("help"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::help_html(&world, &reg),
        "payload document == in-process document (help)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["help-search", "help-tab-all", "help-tab-menus", "help-close"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Drop"), "searched rows in document: {html}");
    // Tab click -> menu-action -> tab switches.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#help-tab-menus");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:help-tab-menus"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.help_tab(), sim::ui::HelpTab::Menus);
    // Search click -> menu-action (sim opens filter entry).
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#help-search");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("search click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:help-search"));
}

/// M1: List items payload document == in-process
/// document; Both-tab sections + disabled Compare /
/// Walk-to render honestly; clicks route.
#[test]
fn list_payload_document_matches_and_clicks_route() {
    let (mut world, reg) =
        blitz_menu::open_list_world(&defs_path(), &scene_path("parity_lab"))
            .expect("list staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("list-items"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::list_html(&world, &reg),
        "payload document == in-process document (list-items)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "list-search",
        "list-tab-items",
        "list-tab-both",
        "list-heading-items",
        "list-heading-monsters",
        "list-examine",
        "list-compare",
        "list-walk",
        "list-sort",
        "list-close",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("ITEMS NEARBY"), "items section: {html}");
    assert!(html.contains("disabled"), "compare/walk disabled styling");
    // Items tab click routes and switches.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#list-tab-items");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:list-tab-items"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.list_tab(), sim::ui::ListTab::Items);
    // Examine button carries Classic's `e` key.
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#list-examine");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("examine click resolves");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].kind, InputKind::Key);
    assert_eq!(inputs[0].key_code, 'e' as i32);
}

/// M2b Equipment: payload document == in-process document
/// (slot boxes only without an atlas; with the UltiCa
/// atlas seated, the doll composites and both documents
/// still match), and the doll composite gate: the
/// published overlay id list composites to the same
/// pixels as the in-process composite for the fixture
/// gear set, with no missing sprites.
#[test]
fn equipment_payload_document_and_doll_composite() {
    let (mut world, reg) =
        blitz_menu::open_equipment_world(&defs_path(), &scene_path("parity_lab"))
            .expect("equipment staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("equipment"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::equipment_html(&mut world, &reg, None),
        "payload document == in-process document (equipment, no tileset)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "eq-slot-head",
        "eq-slot-torso",
        "eq-slot-wielded",
        "eq-doll",
        "eq-candidates",
        "eq-take-off",
        "eq-keep",
        "eq-repair",
        "eq-layer-up",
        "eq-auto-sort",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Switch Kevlar vest with:"), "switch panel: {html}");
    assert!(html.contains("Nothing") || html.contains("leather vest"), "candidates");
    // Doll id list: base, worn inner-first, wielded last.
    let doll = view.doll_sprite_ids.clone().unwrap_or_default();
    assert_eq!(
        doll,
        [
            "player_male",
            "overlay_male_worn_dress_shirt",
            "overlay_male_worn_kevlar",
            "overlay_male_worn_backpack",
            "overlay_male_worn_jeans",
            "overlay_male_worn_sneakers",
            "overlay_male_wielded_primitive_hammer",
        ],
        "doll ids in draw order"
    );
    // Atlas: repo pack, $CDDA_ULTICA_DIR, or sibling main
    // checkout (worktree). Loud skip when absent, as the
    // other UltiCa gates do.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let atlas = [
        std::env::var_os("CDDA_ULTICA_DIR").map(PathBuf::from),
        Some(root.join("assets/ultica_run1")),
        Some(root.join("../cdda-voxel/assets/ultica_run1")),
    ]
    .into_iter()
    .flatten()
    .find_map(|dir| billboard::atlas::SpriteAtlas::load(&dir).ok());
    let Some(atlas) = atlas else {
        println!("NOT RUN: UltiCa atlas absent (doll composite gate)");
        return;
    };
    // Published ids composite == in-process ids composite,
    // pixel for pixel, nothing missing.
    let in_process = world
        .ui_view(&reg)
        .equipment
        .expect("equipment view")
        .doll_sprite_ids;
    let (published_px, missing) =
        billboard::composite::compose(&atlas, &doll, billboard::composite::Facing::None);
    assert!(missing.is_empty(), "all doll sprites resolve: {missing:?}");
    let (in_process_px, _) = billboard::composite::compose(
        &atlas,
        &in_process,
        billboard::composite::Facing::None,
    );
    assert_eq!(published_px.image, in_process_px.image, "doll pixels equal");
    assert_eq!(
        (published_px.origin_x, published_px.origin_y),
        (in_process_px.origin_x, in_process_px.origin_y),
        "doll origin (+8y overlays against the base)"
    );
    // With the atlas, payload and in-process documents
    // match and carry the composited doll image.
    let payload_html = blitz_menu::menu_view_html_with_atlas(&view, Some(&atlas));
    assert_eq!(
        payload_html,
        blitz_menu::equipment_html(&mut world, &reg, Some(&atlas)),
        "payload document == in-process document (equipment, doll seated)"
    );
    assert!(
        payload_html.contains("id=\"eq-doll-img\"")
            && payload_html.contains("data:image/png;base64,"),
        "doll image in document"
    );
    // Empty-slot staging: equip panel + candidates.
    let (mut world, reg) =
        blitz_menu::open_equipment_empty_world(&defs_path(), &scene_path("parity_lab"))
            .expect("equipment-empty staging");
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html_with_atlas(&view, Some(&atlas));
    assert!(html.contains("Equip head:"), "equip panel: {html}");
    assert!(html.contains("hard hat"), "head candidates");
    assert_eq!(
        html,
        blitz_menu::equipment_html(&mut world, &reg, Some(&atlas)),
        "empty-slot payload == in-process"
    );
}

/// M3 Bionics/Mutations/Medical: payload document ==
/// in-process document for each staging world, ids/
/// sections/bars render, and document clicks route
/// (tab/search/heading/row via menu-action, Activate/
/// treatment via action_keys / menu-action) to the sim.
#[test]
fn m3_payload_documents_match_and_clicks_route() {
    // Bionics.
    let (mut world, reg) =
        blitz_menu::open_bionics_world(&defs_path(), &scene_path("parity_lab"))
            .expect("bionics staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("bionics"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::bionics_html(&world, &reg),
        "payload document == in-process document (bionics)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "bio-search",
        "bio-tab-all",
        "bio-tab-faulty",
        "bio-head-installed",
        "bio-head-power",
        "bio-power-row",
        "bio-activate",
        "bio-examine",
        "bio-sort",
        "bio-close",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Active Defense System"), "rows: {html}");
    assert!(html.contains("Bionic Power:"), "power header");
    assert!(html.contains("m3-bar-power"), "power bar");
    // Faulty tab click routes and switches.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#bio-tab-faulty");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:bio-tab-faulty"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.bio_tab(), sim::ui::BioTab::Faulty);
    // Activate button carries Enter (deactivate the ADS).
    world.apply_input(&reg, &key_input('q'));
    let (mut world, reg) =
        blitz_menu::open_bionics_world(&defs_path(), &scene_path("parity_lab"))
            .expect("bionics staging");
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#bio-activate");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("activate click resolves");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].kind, InputKind::Key);
    assert_eq!(inputs[0].key_code, KEY_ENTER);
    assert!(world.player_bionics[0].activated, "staging activated ADS");
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert!(!world.player_bionics[0].activated, "click deactivated");

    // Mutations.
    let (mut world, reg) =
        blitz_menu::open_mutations_world(&defs_path(), &scene_path("parity_lab"))
            .expect("mutations staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("mutations"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::mutations_html(&world, &reg),
        "payload document == in-process document (mutations)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "mut-search",
        "mut-tab-positive",
        "mut-tab-activatable",
        "mut-head-traits",
        "mut-head-categories",
        "mut-activate",
        "mut-examine",
        "mut-close",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Weak Photophore"), "rows");
    assert!(html.contains("Near-Sighted"), "negative row in All");
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#mut-tab-negative");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:mut-tab-negative"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.mut_tab(), sim::ui::MutTab::Negative);

    // Medical (Body tab staging).
    let (mut world, reg) =
        blitz_menu::open_medical_world(&defs_path(), &scene_path("parity_lab"))
            .expect("medical staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("medical"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::medical_html(&world, &reg),
        "payload document == in-process document (medical)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "med-tab-body",
        "med-tab-medical",
        "med-part-0",
        "med-part-1",
        "med-head-conditions",
        "med-close",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Left leg"), "part rows");
    assert!(html.contains("40/100"), "torso HP column");
    assert!(html.contains("m3-bar"), "HP bars");
    assert!(html.contains("Apply bandage"), "treatment button: {html}");
    // Medical tab click switches state, same screen.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#med-tab-medical");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:med-tab-medical"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui_state(), sim::ui::UiState::Medical);
}

#[test]
fn m4_payload_documents_match_and_clicks_route() {
    // Construction.
    let (mut world, reg) =
        blitz_menu::open_construction_world(&defs_path(), &scene_path("parity_lab"))
            .expect("construction staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("construction"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::construction_html(&world, &reg),
        "payload document == in-process document (construction)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "con-search",
        "con-head-can",
        "con-head-missing",
        "con-build",
        "con-close",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("CAN BUILD NOW"), "sections: {html}");
    assert!(html.contains("Place a wooden chair"), "chair row");
    assert!(html.contains("Can build now"), "verdict");
    assert!(!html.contains("(M4)"), "no M4-disabled labels");
    // Missing heading click routes and collapses.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#con-head-missing");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("heading click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:con-head-missing"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.id.as_deref() == Some("con-head-missing") && r.collapsed),
        "missing section collapsed after click"
    );
    // Build button carries Enter (commit filter first: the
    // staging search is still editing).
    world.apply_input(&reg, &enter_input());
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#con-build");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("build click resolves");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].kind, InputKind::Key);
    assert_eq!(inputs[0].key_code, KEY_ENTER);
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "target"),
        "placement prompt after Build click: {:?}",
        view.flags
    );

    // Zones.
    let (mut world, reg) =
        blitz_menu::open_zones_world(&defs_path(), &scene_path("parity_lab"))
            .expect("zones staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("zones"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::zones_html(&world, &reg),
        "payload document == in-process document (zones)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "zone-tab-zones",
        "zone-tab-types",
        "zone-head-zones",
        "zone-edit-name",
        "zone-delete",
        "zone-new",
        "zone-close",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("YOUR ZONES"), "zone section");
    assert!(html.contains("FOOTPRINT"), "footprint preview");
    // M5: footprint is a MenuGrid (terrain sprite ids as
    // cell tile_ids under the zone tint), no panel-lines.
    let grid = view.grid.as_deref().expect("footprint MenuGrid");
    assert_eq!(
        grid.cells.as_deref().unwrap_or(&[]).len() as i32,
        grid.width * grid.height
    );
    assert!(
        grid.cells.as_deref().unwrap_or(&[]).iter().any(|c| {
            c.class.as_deref().unwrap_or("").contains("zone")
                && c.tile_id.as_deref().unwrap_or("").starts_with("t_")
        }),
        "zone-tinted terrain cells"
    );
    assert!(
        !view.flags.as_deref().unwrap_or(&[]).iter()
            .any(|f| f.contains("panel-lines")),
        "panel-lines interim converted"
    );
    assert!(html.contains("m5-cell"), "footprint grid cells in document");
    assert_eq!(
        blitz_menu::menu_view_html_with_atlas(&view, None),
        blitz_menu::zones_html_with_atlas(&world, &reg, None),
        "payload document == in-process document (zones, atlas path)"
    );
    // Zone types tab click routes and switches.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#zone-tab-types");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:zone-tab-types"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:types"),
        "types tab after click: {:?}",
        view.flags
    );

    // Two-source Adjacent / Vehicle staging documents.
    let (mut world, reg) =
        blitz_menu::open_two_source_world(&defs_path(), &scene_path("parity_lab"), false)
            .expect("two-source adjacent staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("inventory"));
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-b:adjacent"),
        "adjacent source: {:?}",
        view.flags
    );
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("uni-adv-src-adjacent"), "adjacent button");
    assert!(html.contains("uni-adv-src-vehicle"), "vehicle button");
    assert!(html.contains("uni-adv-src-container"), "container button");
    assert!(!html.contains("(M4)"), "no M4-disabled labels: {html}");
    // Vehicle button click routes to the Classic refusal.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#uni-adv-src-vehicle");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("vehicle click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:uni-adv-src-vehicle"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    let notes = format!("{:?}", view.detail.as_ref().unwrap().notes);
    assert!(notes.contains("dragging a vehicle"), "refusal after click: {notes}");
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "source-b:adjacent"),
        "source unchanged after refusal: {:?}",
        view.flags
    );
}

/// M5 Overmap + MenuGrid: payload document == in-process
/// (glyph and sprite variants), cell/tab/toggle clicks
/// route, and the sprite resolution/composite fixture:
/// bg under fg, overlay over, multitile variant by
/// neighbour mask, rotation variant, fallback chain,
/// unresolved id -> glyph fallback (no image).
#[test]
fn m5_overmap_payload_document_clicks_and_sprite_composite() {
    let (mut world, reg) =
        blitz_menu::open_overmap_world(&defs_path(), &scene_path("parity_lab"))
            .expect("overmap staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("overmap"));
    let grid = view.grid.as_deref().expect("MenuGrid published");
    assert_eq!(
        grid.cells.as_deref().unwrap_or(&[]).len() as i32,
        grid.width * grid.height,
        "grid cells == width*height"
    );
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::overmap_html(&world, &reg),
        "payload document == in-process document (overmap, glyph)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "ovm-tab-map",
        "ovm-tab-notes",
        "ovm-tab-danger",
        "ovm-tab-overlays",
        "ovm-note",
        "ovm-danger",
        "ovm-travel",
        "ovm-toggle-overlays",
        "ovm-legend-cursor",
        "ovm-cell_0_5",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Cursor tile"), "cursor detail");
    assert!(html.contains("LEGEND"), "legend panel");
    assert!(html.contains("m5-glyph"), "glyph fallback without atlas");

    // Fixture atlas: field bg (green), forest fg (dark
    // dot center), cursor overlay (white corner),
    // road multitile variants, river rotations.
    let atlas = m5_fixture_atlas();
    let sprite_html = blitz_menu::menu_view_html_with_atlas(&view, Some(&atlas));
    assert_eq!(
        sprite_html,
        blitz_menu::overmap_html_with_atlas(&world, &reg, Some(&atlas)),
        "payload document == in-process document (overmap, sprites)"
    );
    assert!(sprite_html.contains("data:image/png;base64,"), "sprite cells");
    assert!(sprite_html.contains("m5-swatch"), "legend swatches");

    // Exact composite pixels: forest = field bg + forest
    // fg + cursor overlay; road mask E|W picks edge_ew;
    // river E|W picks east rotation; forest_thick falls
    // back to forest; unexplored has no sprite.
    let cell = |tile: &str, fallback: Option<&str>, neighbors: i32, overlays: &[&str]| {
        let mut c = proto::MenuGridCellT::default();
        c.tile_id = Some(tile.to_string());
        c.fallback_id = fallback.map(|s| s.to_string());
        c.glyph = Some("#".to_string());
        c.neighbors = neighbors;
        c.overlays = Some(overlays.iter().map(|s| s.to_string()).collect());
        c
    };
    let img = blitz_menu::menu_grid_cell_image(
        &atlas,
        &cell("forest", None, -1, &["cursor"]),
    )
    .expect("forest composites");
    assert_eq!(img.get_pixel(0, 0).0, [255, 255, 255, 255], "cursor overlay over");
    assert_eq!(img.get_pixel(16, 16).0, [10, 60, 10, 255], "forest fg center");
    assert_eq!(img.get_pixel(31, 31).0, [40, 120, 40, 255], "field bg corner");
    let img = blitz_menu::menu_grid_cell_image(&atlas, &cell("road", None, 0b1010, &[]))
        .expect("road composites");
    assert_eq!(img.get_pixel(16, 16).0, [90, 90, 90, 255], "road edge_ew variant");
    let img = blitz_menu::menu_grid_cell_image(&atlas, &cell("road", None, 0, &[]))
        .expect("road unconnected composites");
    assert_eq!(img.get_pixel(16, 16).0, [70, 70, 70, 255], "road unconnected variant");
    let img = blitz_menu::menu_grid_cell_image(&atlas, &cell("river", None, 0b1010, &[]))
        .expect("river composites");
    assert_eq!(img.get_pixel(16, 16).0, [30, 80, 200, 255], "river east rotation");
    let img = blitz_menu::menu_grid_cell_image(
        &atlas,
        &cell("forest_thick", Some("forest"), -1, &[]),
    )
    .expect("fallback composites");
    assert_eq!(img.get_pixel(16, 16).0, [10, 60, 10, 255], "fallback_id forest fg");
    assert!(
        blitz_menu::menu_grid_cell_image(&atlas, &cell("unexplored", None, -1, &[]))
            .is_none(),
        "no sprite -> glyph fallback"
    );

    // Cell click inspects: ovm-cell_2_5 moves the cursor
    // (city staging: player omt is (0, 5)).
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#ovm-cell_2_5");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("cell click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:ovm-cell_2_5"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.overmap_cursor(), [2, 5, 0], "click inspects tile");
    // Danger tab click lists the staged danger note.
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#ovm-tab-danger");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("danger tab click resolves");
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    assert!(
        view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:danger"),
        "danger tab: {:?}",
        view.flags
    );
    assert!(
        view.rows.as_deref().unwrap_or(&[]).iter()
            .any(|r| r.label.as_deref().unwrap_or("").contains("danger")),
        "danger row lists the note"
    );
    // Overlay toggle click flips through the Classic key.
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#ovm-toggle-overlays");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("toggle click resolves");
    assert_eq!(
        inputs[0].text.as_deref(),
        Some("menu-action:ovm-toggle-overlays")
    );
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    let toggles = view
        .panels
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|p| p.title.as_deref() == Some("OVERLAYS"))
        .expect("overlays panel");
    assert!(
        toggles.lines.as_deref().unwrap_or(&[]).iter().any(|l| {
            l.id.as_deref() == Some("ovm-toggle-overlays")
                && l.value.as_deref() == Some("off")
        }),
        "overlays toggled off by click"
    );
}

/// Synthetic atlas for the M5 composite gate: 32x32
/// sprites with exact colours, layers for field /
/// forest / road (multitile) / river (rotates) / cursor.
fn m5_fixture_atlas() -> billboard::atlas::SpriteAtlas {
    use billboard::atlas::{SpriteAtlas, SpriteUv, TileLayers};
    let sprites: &[(&str, [u8; 4])] = &[
        ("field", [40, 120, 40, 255]),
        ("forest", [10, 60, 10, 255]),
        ("cursor_white", [255, 255, 255, 255]),
        ("road_unconnected", [70, 70, 70, 255]),
        ("road_edge_ns", [80, 80, 80, 255]),
        ("road_edge_ew", [90, 90, 90, 255]),
        ("river_north", [30, 60, 180, 255]),
        ("river_east", [30, 80, 200, 255]),
    ];
    let mut image = image::RgbaImage::new(32 * sprites.len() as u32, 32);
    let mut uvs = std::collections::BTreeMap::new();
    for (i, (name, colour)) in sprites.iter().enumerate() {
        for y in 0..32 {
            for x in 0..32 {
                // forest/cursor are partial: center dot /
                // corner, transparent elsewhere (bg shows).
                let on = match *name {
                    "forest" => (12..20).contains(&x) && (12..20).contains(&y),
                    "cursor_white" => x < 4 && y < 4,
                    _ => true,
                };
                if on {
                    image.put_pixel(i as u32 * 32 + x, y, image::Rgba(*colour));
                }
            }
        }
        uvs.insert(
            name.to_string(),
            SpriteUv {
                name: name.to_string(),
                x: i as u32 * 32,
                y: 0,
                width: 32,
                height: 32,
                offset_x: 0,
                offset_y: 0,
                sheet: String::new(),
            },
        );
    }
    let layers = |bg: Option<&str>, fg: &[&str]| TileLayers {
        bg: bg.map(|s| s.to_string()),
        fg: fg.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    let mut tile_layers = std::collections::BTreeMap::new();
    tile_layers.insert("field".to_string(), layers(None, &["field"]));
    tile_layers.insert("forest".to_string(), layers(Some("field"), &["forest"]));
    tile_layers.insert("cursor".to_string(), layers(None, &["cursor_white"]));
    let mut road = layers(Some("field"), &["road_unconnected"]);
    road.multitile = true;
    road.additional.insert(
        "unconnected".to_string(),
        layers(Some("field"), &["road_unconnected"]),
    );
    road.additional.insert(
        "edge".to_string(),
        layers(None, &["road_edge_ns", "road_edge_ew"]),
    );
    tile_layers.insert("road".to_string(), road);
    let mut river = layers(Some("field"), &["river_north", "river_east"]);
    river.rotates = true;
    tile_layers.insert("river".to_string(), river);
    SpriteAtlas {
        image,
        uvs,
        tile_sprites: std::collections::BTreeMap::new(),
        tile_layers,
    }
}

/// M6 Society documents: payload document == in-process
/// document for missions (empty + populated), factions,
/// dialogue and trade; clicks route through
/// menu_click_inputs to menu-actions / Classic keys and
/// mutate sim state through the centralized executors.
#[test]
fn m6_society_payload_documents_match_and_clicks_route() {
    // Missions empty: honest empty state, grey buttons.
    let (mut world, reg) =
        blitz_menu::open_missions_world(&defs_path(), &scene_path("parity_lab"), false)
            .expect("missions empty staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("missions"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::missions_html(&world, &reg),
        "payload document == in-process document (missions empty)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["mis-search", "mis-tab-active", "mis-tab-completed", "mis-tab-failed", "mis-track", "mis-abandon", "mis-close"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("You have no active missions!"), "empty state: {html}");
    assert!(html.contains("disabled"), "grey buttons rendered");
    // Completed tab click routes.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#mis-tab-completed");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:mis-tab-completed"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let view = published_menu_view(&mut world, &reg);
    assert!(view.flags.as_deref().unwrap_or(&[]).iter().any(|f| f == "tab:completed"));

    // Missions populated: detail fields + tracked objective.
    let (mut world, reg) =
        blitz_menu::open_missions_world(&defs_path(), &scene_path("parity_lab"), true)
            .expect("missions populated staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::missions_html(&world, &reg),
        "payload document == in-process document (missions populated)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for token in ["A bite to eat", "Mara Voss", "crackers x1", "apple x2", "Current objective"] {
        assert!(html.contains(token), "{token} in document");
    }

    // Factions: standing detail, grey verb, row click.
    let (mut world, reg) =
        blitz_menu::open_factions_world(&defs_path(), &scene_path("parity_lab"))
            .expect("factions staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("factions"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::factions_html(&world, &reg),
        "payload document == in-process document (factions)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["fac-search", "fac-tab-other", "fac-verb", "fac-close"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Prisoners"), "known faction row");
    assert!(html.contains("Free Merchants"), "staged known faction row");
    assert!(html.contains("Attitude to you"), "standing detail");
    let row_id = view.rows.as_deref().unwrap_or(&[])[1].id.clone().unwrap();
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, &format!("#{row_id}"));
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("faction row click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some(format!("menu-action:{row_id}").as_str()));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui.cursor(), 1, "row click selects");

    // Dialogue: speech, responses, D7 side buttons.
    let (mut world, reg) =
        blitz_menu::open_dialogue_world(&defs_path(), &scene_path("parity_lab"))
            .expect("dialogue staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("dialogue"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::dialogue_html(&world, &reg),
        "payload document == in-process document (dialogue)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["dlg-act-trade", "dlg-act-ask", "dlg-act-follow", "dlg-act-wait", "dlg-act-give", "dlg-close"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    for token in ["Hey there", "Mara Voss", "Free Merchants", "Care to trade?"] {
        assert!(html.contains(token), "{token} in document");
    }
    assert!(!html.contains("a) Another"), "no invlet letters: {html}");
    // Side Trade click opens trade through the executor.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#dlg-act-trade");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("trade button click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:dlg-act-trade"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui_state(), sim::ui::UiState::Trade, "side Trade opens trade");

    // Trade: two panes, Classic balance, payload == in-process.
    let (mut world, reg) =
        blitz_menu::open_trade_world(&defs_path(), &scene_path("parity_lab"))
            .expect("trade staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("trade"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::trade_html(&mut world, &reg),
        "payload document == in-process document (trade)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["trd-mark", "trd-plus", "trd-minus", "trd-auto", "trd-bank", "trd-confirm", "trd-cancel"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    for token in ["apple", "hammer", "Balance", "Credit extended"] {
        assert!(html.contains(token), "{token} in document");
    }
    // Confirm button carries the Classic Enter key.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#trd-confirm");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("confirm click resolves");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].kind, InputKind::Key);
    assert_eq!(inputs[0].key_code, KEY_ENTER);
}

/// M7 Managers hub + Diary documents: payload document
/// == in-process document for the hub (auto-pickup +
/// safemode tabs) and diary; clicks route through
/// menu_click_inputs to menu-actions / Classic keys and
/// mutate sim state through the centralized executors.
#[test]
fn m7_managers_diary_payload_documents_match_and_clicks_route() {
    // Hub auto-pickup populated (mockup 13 staging).
    let (mut world, reg) =
        blitz_menu::open_managers_world(&defs_path(), &scene_path("parity_lab"), false)
            .expect("managers staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("managers"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::managers_html(&world, &reg),
        "payload document == in-process document (managers)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in [
        "mgr-search", "mgr-tab-autopickup", "mgr-tab-safemode", "mgr-tab-autonotes",
        "mgr-tab-distraction", "mgr-tab-colors", "mgr-scope-global",
        "mgr-scope-character", "mgr-toggle-exclude", "mgr-edit", "mgr-add",
        "mgr-delete", "mgr-close",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    for token in ["bandage", "9x19mm ammo", "rock", "pick up", "ignore", "AUTO-PICKUP RULES"] {
        assert!(html.contains(token), "{token} in document");
    }
    // Tab click with unsaved rules: save prompt first.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#mgr-tab-safemode");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:mgr-tab-safemode"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui_state(), sim::ui::UiState::AutoPickup, "save prompt first");
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("Save changes"), "save prompt in document: {html}");
    assert!(html.contains("id=\"mgr-save-yes\""), "save button in document");
    // Save-yes carries the Classic y key; lands on Safemode.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#mgr-save-yes");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("save click resolves");
    assert_eq!(inputs[0].kind, InputKind::Key);
    assert_eq!(inputs[0].key_code, 'y' as i32);
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui_state(), sim::ui::UiState::Safemode, "saved, tab switched");

    // Safemode tab staging: default ruleset rows.
    let (world, reg) =
        blitz_menu::open_managers_world(&defs_path(), &scene_path("parity_lab"), true)
            .expect("managers safemode staging");
    let mut world = world;
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::managers_html(&world, &reg),
        "payload document == in-process document (safemode tab)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for token in ["Blacklist", "Whitelist", "SAFE MODE RULES"] {
        assert!(html.contains(token), "{token} in document");
    }

    // Diary populated (mockup 14 shape).
    let (mut world, reg) =
        blitz_menu::open_diary_world(&defs_path(), &scene_path("parity_lab"))
            .expect("diary staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("diary"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::diary_html(&world, &reg),
        "payload document == in-process document (diary)"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["dia-tab-diary", "dia-tab-scores", "dia-tab-kills", "dia-new", "dia-edit", "dia-delete", "dia-export", "dia-close"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in document");
    }
    assert!(html.contains("Woke up in the shelter"), "entry text in document");
    // Kills tab click routes to the Scores state.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#dia-tab-kills");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("kills tab click resolves");
    assert_eq!(inputs[0].text.as_deref(), Some("menu-action:dia-tab-kills"));
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    assert_eq!(world.ui_state(), sim::ui::UiState::Scores);
    let view = published_menu_view(&mut world, &reg);
    assert!(view.list_note.as_deref().unwrap_or("").contains("no kills"));
}

/// M8 Chargen + worldgen documents (mockups 20/21):
/// payload document == in-process document for the
/// Stats/Traits steps and the Monsters options tab;
/// click routing — step tab, inline stat stepper,
/// slider stepper, category tab (menu-actions) and
/// Begin (Tab key) — mutates the sim through the
/// centralized dispatchers; no sim grid in Modern.
#[test]
fn m8_chargen_worldgen_doc_payload_clicks() {
    // Worldgen staging (Monsters tab).
    let (mut world, reg) =
        blitz_menu::open_worldgen_world(&defs_path(), &scene_path("parity_lab"))
            .expect("worldgen staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("worldgen"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::worldgen_html(&world, &reg),
        "worldgen payload document == in-process document"
    );
    let html = blitz_menu::worldgen_html(&world, &reg);
    for id in [
        "wg-tab-world", "wg-tab-monsters", "wg-tab-mods",
        "wg-search", "wg-opt-7-minus", "wg-opt-7-plus",
        "wg-create", "wg-reset",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "worldgen html has #{id}");
    }
    assert!(html.contains(">Range<"), "detail range verbatim");
    // Option stepper click raises spawn density.
    let opt_value = |view: &proto::MenuViewT, id: &str| {
        view.rows.as_deref().unwrap_or(&[]).iter()
            .find(|r| r.id.as_deref() == Some(id))
            .and_then(|r| r.checked_text.clone())
            .unwrap_or_default()
    };
    let before = opt_value(&view, "wg-opt-7");
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#wg-opt-7-plus");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("option stepper click resolves");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].text.as_deref(),
        Some("menu-action:wg-opt-7-plus"));
    world.apply_input(&reg, &inputs[0]);
    let view2 = published_menu_view(&mut world, &reg);
    assert_ne!(opt_value(&view2, "wg-opt-7"), before,
        "option stepper click dispatches");
    // World tab click returns to basic worldgen.
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#wg-tab-world");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("world tab click resolves");
    world.apply_input(&reg, &inputs[0]);
    assert_eq!(world.ui_state(), sim::ui::UiState::WorldGen);
    // Slider stepper click.
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    let before = opt_value(&view, "wg-slider-0");
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#wg-slider-0-plus");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("slider stepper click resolves");
    assert_eq!(inputs[0].text.as_deref(),
        Some("menu-action:wg-slider-0-plus"));
    world.apply_input(&reg, &inputs[0]);
    let view2 = published_menu_view(&mut world, &reg);
    assert_ne!(opt_value(&view2, "wg-slider-0"), before,
        "slider stepper click dispatches");

    // Chargen staging (Stats step, STR/DEX raised).
    let (mut world, reg) =
        blitz_menu::open_chargen_world(&defs_path(), &scene_path("parity_lab"), "stats")
            .expect("chargen staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("chargen"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::chargen_html(&world, &reg),
        "chargen payload document == in-process document"
    );
    let html = blitz_menu::chargen_html(&world, &reg);
    for id in [
        "cg-step-scenario", "cg-step-stats", "cg-step-review",
        "cg-stat-0-minus", "cg-stat-0-plus", "cg-randomize",
        "cg-reset", "cg-next",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "chargen html has #{id}");
    }
    assert!(html.contains("Survivor"), "points always visible");
    assert!(html.contains("m8-bar"), "stat bars render");
    // Inline stepper click raises STR 10 -> 11.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#cg-stat-0-plus");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("stat stepper click resolves");
    assert_eq!(inputs[0].text.as_deref(),
        Some("menu-action:cg-stat-0-plus"));
    world.apply_input(&reg, &inputs[0]);
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(
        view.rows.as_deref().unwrap_or(&[])[0]
            .columns.as_deref().unwrap_or(&[])[0],
        "11"
    );
    // Traits step: search + collapse headings.
    let (mut world, reg) =
        blitz_menu::open_chargen_world(&defs_path(), &scene_path("parity_lab"), "traits")
            .expect("chargen traits staging");
    let view = published_menu_view(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::chargen_html(&world, &reg),
        "traits payload document == in-process document"
    );
    let html = blitz_menu::chargen_html(&world, &reg);
    assert!(html.contains("id=\"cg-search\""), "traits search");
    assert!(html.contains("id=\"cg-heading-positive\""),
        "traits collapse heading");
    // Review step Begin sends the Classic Tab key.
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#cg-step-review");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("review step click resolves");
    assert_eq!(inputs[0].text.as_deref(),
        Some("menu-action:cg-step-review"));
    world.apply_input(&reg, &inputs[0]);
    let view = published_menu_view(&mut world, &reg);
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("Valid build"), "review verdict named");
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#cg-begin");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 0)
        .expect("begin click resolves");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].key_code, 0x1003, "Begin is Classic Tab");
}

/// M9 doc gate: debug/editmap/minigame payload document
/// == in-process, tabs/search/grid/detail ids present,
/// clicks route (tab, pad, right-click flag).
#[test]
fn m9_debug_minigame_doc_payload_clicks() {
    // Debug catalogue.
    let (mut world, reg) =
        blitz_menu::open_debug_world(&defs_path(), &scene_path("parity_lab"))
            .expect("debug staging");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("debug"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::debug_html(&world, &reg, None),
        "debug payload document == in-process"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["dbg-tab-debug", "dbg-tab-editmap", "dbg-tab-wish", "dbg-search"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in debug document");
    }
    // Tab click routes to EditMap with a grid document.
    live_click(&mut world, &reg, &view, "#dbg-tab-editmap");
    assert_eq!(world.ui_state(), sim::ui::UiState::EditMap);
    let (_hud, view) = published_pair(&mut world, &reg);
    assert!(view.grid.is_some(), "editmap grid payload");
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::debug_html(&world, &reg, None),
        "editmap payload document == in-process (glyph fallback)"
    );
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("edit-cell_"), "editmap cells in document");
    assert!(html.contains("id=\"edit-brush-furniture\""), "brush verb");
    assert!(html.contains("id=\"edit-undo\""), "undo verb");

    // Sokoban board + pad click.
    let (mut world, reg) =
        blitz_menu::open_sokoban_world(&defs_path(), &scene_path("parity_lab"))
            .expect("sokoban staging");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(view.menu_id.as_deref(), Some("minigame"));
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::minigame_html(&world, &reg),
        "sokoban payload document == in-process"
    );
    let html = blitz_menu::menu_view_html(&view);
    for id in ["game-pad-right", "game-undo", "game-restart", "game-next", "game-quit"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "{id} in sokoban document");
    }
    assert!(html.contains("game-cell-"), "sokoban cells");

    // Minesweeper right-click flags.
    let (mut world, reg) =
        blitz_menu::open_minesweeper_world(&defs_path(), &scene_path("parity_lab"))
            .expect("minesweeper staging");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::minigame_html(&world, &reg),
        "minesweeper payload document == in-process"
    );
    let html = blitz_menu::menu_view_html(&view);
    let mut doc = blitz_menu::build_menu_document(&view, W, H);
    let (x, y) = center(&html, "#game-cell-1-0");
    let inputs = blitz_menu::menu_click_inputs(&mut doc, &view, x, y, 2)
        .expect("right-click mines cell resolves");
    assert_eq!(
        inputs[0].text.as_deref(),
        Some("menu-action:game-flag-1-0"),
        "right-click flags"
    );
    for input in &inputs {
        world.apply_input(&reg, input);
    }
    let (_hud, view) = published_pair(&mut world, &reg);
    assert!(
        view.header_line.as_deref().unwrap_or("").contains("Mines left: 8"),
        "two flags placed: {:?}",
        view.header_line
    );

    // Lights On size picker present.
    let (mut world, reg) =
        blitz_menu::open_lights_world(&defs_path(), &scene_path("parity_lab"))
            .expect("lights staging");
    let (_hud, view) = published_pair(&mut world, &reg);
    assert_eq!(
        blitz_menu::menu_view_html(&view),
        blitz_menu::minigame_html(&world, &reg),
        "lights payload document == in-process"
    );
    let html = blitz_menu::menu_view_html(&view);
    assert!(html.contains("id=\"game-lights-size-5x5\""), "size picker");
    assert!(html.contains("lights-on") || html.contains("lights-off"), "board classes");
}
