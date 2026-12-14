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

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use blitz_test_harness::Harness;
use engine::blitz_menu;
use engine::client::{MenuViewPairing, SharedMenuView};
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
    // Modern; that flush must carry the MenuView, before its UiFrame.
    let msgs = world.apply_input(&reg, &enter_input());
    assert_eq!(world.ui.menu_style(), MenuStyle::Modern);
    assert_eq!(msgs.len(), 2, "MenuView + UiFrame, nothing else: {msgs:?}");
    let view = match &msgs[0] {
        MessageT::MenuView(v) => &**v,
        other => panic!("first message must be MenuView, got {other:?}"),
    };
    assert!(
        matches!(msgs[1], MessageT::UiFrame(_)),
        "second message is the accompanying UiFrame"
    );
    assert_eq!(view.menu_id.as_deref(), Some("options"));
    assert_eq!(view.title.as_deref(), Some("Options / Interface"));
    assert_eq!(view.cursor, 0);
    assert_eq!(
        view.footer.as_deref(),
        Some("j/k move   Enter: select   t: Settings   Esc: back")
    );
    assert!(view.cell_w > 0 && view.cell_h > 0, "cell metrics ride the wire");
    let rows = view.rows.as_ref().expect("rows present");
    assert_eq!(rows.len(), 7, "two radios + three override rows + two video rows");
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
    // Grid rows ride along so the engine can synthesise the grid
    // click without the sim (must match Ui::OPTIONS_SELECT_ROWS).
    let grid_rows: Vec<i32> = rows.iter().map(|r| r.grid_row).collect();
    assert_eq!(grid_rows, [5, 8, 14, 15, 16, 19, 20]);

    // The payload survives the wire: encode/decode round-trip.
    let decoded = decode_message(&encode_message(&msgs[0])).expect("MenuView decodes");
    assert_eq!(decoded, msgs[0], "MenuView round-trips byte-semantically");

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
    ] {
        assert!(
            doc.query_selector(sel).unwrap().is_some(),
            "document has {sel}"
        );
    }
    // Three override rows + the two video rows, which carry
    // their own class since slice 3 templated the Video
    // section.
    assert_eq!(doc.query_selector_all(".override-row").unwrap().len(), 3);
    assert_eq!(doc.query_selector_all(".video-row").unwrap().len(), 2);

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
    let mut pairing = MenuViewPairing::new(Some(share.clone()));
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
    assert!(share.lock().unwrap().is_none(), "unaccompanied UiFrame clears");
    // A fresh pair republishes.
    pairing.ingest_menu(view);
    pairing.ingest_frame();
    assert!(share.lock().unwrap().is_some());
}
