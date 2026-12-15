//! Modern HUD redesign gate (mockup 03, Joey-approved
//! 2026-12-14): essentials status panel top-right, BG3
//! combat log bottom-left with structured message
//! segments/categories published by the sim (data-driven
//! highlighting, never text parsing), and both windows
//! movable/resizable by mouse with engine-side layout
//! state (session-only). Failing-first: none of this API
//! exists at 2d03128.

use engine::blitz_menu::{
    self, hud_html_with_layout, hud_press, HudHit, HudLayout, HudPress, LogTab,
};
use proto::{HudViewT, MessageT, MsgCategory, MsgSegKind};
use std::path::PathBuf;

fn defs_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sim-defs/generated/defs.json")
}

fn scene_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../crates/sim/scenes/{name}.toml"))
}

fn hud_payload() -> HudViewT {
    let (world, reg) =
        blitz_menu::open_hud_combat_world(&defs_path(), &scene_path("parity_lab"))
            .expect("hud combat staging");
    let view = world.ui_view(&reg);
    world.ui.hud_view(&view)
}

#[test]
fn hud_document_matches_mockup03() {
    let hud = hud_payload();
    let layout = HudLayout::default_for((1280, 720));
    let html = hud_html_with_layout(&hud, &layout);

    // Status: essentials only (mockup 03), dropped fields
    // stay on Character/Look — not in the document.
    for label in ["HEAD", "TORSO", "Wielding", "Stam", "Move", "Weight", "Place", "Time"] {
        assert!(html.contains(label), "essentials label {label}:\n{html}");
    }
    for dropped in ["Str", "Dex", "Weather", "Moon", "hud-minimap", "Weariness"] {
        assert!(!html.contains(dropped), "dropped field {dropped} absent:\n{html}");
    }
    // Default geometry = mockup 03 at 1280x720: status
    // 164 wide top-right, log 452x205 bottom-left.
    assert!(html.contains("left:1106px"), "status x:\n{html}");
    assert!(html.contains("width:164px"), "status w:\n{html}");
    assert!(html.contains("left:10px"), "log x:\n{html}");
    assert!(html.contains("top:505px"), "log y:\n{html}");
    assert!(html.contains("width:452px"), "log w:\n{html}");
    assert!(html.contains("height:205px"), "log h:\n{html}");

    // BG3 log chrome: tabs + expand + scrollbar.
    for tab in ["ALL", "COMBAT", "DIALOGUE"] {
        assert!(html.contains(tab), "tab {tab}:\n{html}");
    }
    assert!(html.contains("hud-log-expand"), "expand chevron:\n{html}");
    assert!(html.contains("hud-log-scrollbar"), "scrollbar:\n{html}");
    // DIALOGUE has no CDDA source: present but disabled.
    assert!(html.contains("hud-tab disabled"), "dialogue disabled:\n{html}");

    // Inline segment highlighting is data-driven.
    for class in ["seg-player", "seg-enemy", "seg-damage-dealt", "seg-item"] {
        assert!(html.contains(class), "segment class {class}:\n{html}");
    }
}

#[test]
fn hud_log_segments_round_trip() {
    let hud = hud_payload();
    let entries = hud.log_entries.as_ref().expect("structured log entries");
    assert!(!entries.is_empty(), "entries published");
    for entry in entries {
        let segments = entry.segments.as_ref().expect("segments");
        let joined: String = segments
            .iter()
            .map(|s| s.text.as_deref().unwrap_or(""))
            .collect();
        assert_eq!(
            joined,
            entry.text.as_deref().unwrap_or(""),
            "segments concatenate to the plain text"
        );
    }
    // The combat staging produces the real categories.
    let cats: Vec<MsgCategory> = entries.iter().map(|e| e.category).collect();
    assert!(cats.contains(&MsgCategory::DamageDealt), "dealt: {cats:?}");
    assert!(cats.contains(&MsgCategory::DamageTaken), "taken: {cats:?}");
    assert!(
        entries.iter().any(|e| e.combat),
        "combat flag on combat entries"
    );
    assert!(
        entries.iter().any(|e| !e.combat),
        "non-combat entries exist (wear)"
    );
    let kinds: Vec<MsgSegKind> = entries
        .iter()
        .flat_map(|e| e.segments.as_ref().unwrap().iter().map(|s| s.kind))
        .collect();
    assert!(kinds.contains(&MsgSegKind::Player), "player seg: {kinds:?}");
    assert!(kinds.contains(&MsgSegKind::Enemy), "enemy seg: {kinds:?}");
    assert!(kinds.contains(&MsgSegKind::Item), "item seg: {kinds:?}");

    // Wire round-trip is exact.
    let decoded = proto::decode_message(&proto::encode_message(&MessageT::HudView(Box::new(
        hud.clone(),
    ))))
    .expect("decode");
    assert_eq!(decoded, MessageT::HudView(Box::new(hud)));
}

#[test]
fn hud_combat_tab_filters() {
    let hud = hud_payload();
    let mut layout = HudLayout::default_for((1280, 720));
    let all = hud_html_with_layout(&hud, &layout);
    assert!(all.contains("wear the"), "ALL shows wear:\n{all}");
    layout.log_tab = LogTab::Combat;
    let combat = hud_html_with_layout(&hud, &layout);
    assert!(!combat.contains("wear the"), "COMBAT hides wear:\n{combat}");
    assert!(combat.contains("damage"), "COMBAT shows hits:\n{combat}");
}

#[test]
fn hud_windows_move_and_resize() {
    let viewport = (1280, 720);
    let mut layout = HudLayout::default_for(viewport);
    let log0 = layout.log;
    // Drag the log by its header (+120, -80).
    let grab = (log0.x + 200.0, log0.y + 8.0);
    let press = hud_press(&layout, grab, viewport);
    assert_eq!(press, HudPress::Drag(HudHit::LogMove), "header grab");
    layout.drag_to(press, grab, (grab.0 + 120.0, grab.1 - 80.0), viewport);
    assert_eq!(layout.log.x, log0.x + 120.0);
    assert_eq!(layout.log.y, log0.y - 80.0);
    assert_eq!((layout.log.w, layout.log.h), (log0.w, log0.h));

    // Resize by the bottom-right corner (+100, +60).
    let corner = (layout.log.x + layout.log.w - 4.0, layout.log.y + layout.log.h - 4.0);
    let press = hud_press(&layout, corner, viewport);
    assert_eq!(press, HudPress::Drag(HudHit::LogResize), "corner grab");
    layout.drag_to(press, corner, (corner.0 + 100.0, corner.1 + 60.0), viewport);
    assert_eq!(layout.log.w, log0.w + 100.0);
    assert_eq!(layout.log.h, log0.h + 60.0);

    // Document geometry follows the layout state.
    let hud = hud_payload();
    let html = hud_html_with_layout(&hud, &layout);
    assert!(
        html.contains(&format!("left:{}px", layout.log.x as i32)),
        "moved log x in document:\n{html}"
    );
    assert!(
        html.contains(&format!("width:{}px", layout.log.w as i32)),
        "resized log w in document:\n{html}"
    );

    // Status drags by its body; resize corner works too.
    let s0 = layout.status;
    let grab = (s0.x + 40.0, s0.y + 40.0);
    let press = hud_press(&layout, grab, viewport);
    assert_eq!(press, HudPress::Drag(HudHit::StatusMove));
    layout.drag_to(press, grab, (grab.0 - 300.0, grab.1 + 200.0), viewport);
    assert_eq!(layout.status.x, s0.x - 300.0);
    assert_eq!(layout.status.y, s0.y + 200.0);
}

#[test]
fn hud_layout_clamps_and_min_sizes() {
    let viewport = (1280, 720);
    let mut layout = HudLayout::default_for(viewport);
    // Drag far off-screen: clamped fully inside.
    let grab = (layout.log.x + 200.0, layout.log.y + 8.0);
    let press = hud_press(&layout, grab, viewport);
    layout.drag_to(press, grab, (grab.0 + 5000.0, grab.1 + 5000.0), viewport);
    assert!(layout.log.x + layout.log.w <= 1280.0, "right clamp: {:?}", layout.log);
    assert!(layout.log.y + layout.log.h <= 720.0, "bottom clamp: {:?}", layout.log);
    layout.drag_to(press, grab, (grab.0 - 5000.0, grab.1 - 5000.0), viewport);
    assert!(layout.log.x >= 0.0 && layout.log.y >= 0.0, "origin clamp: {:?}", layout.log);

    // Shrink below minimum: min size enforced.
    let corner = (layout.log.x + layout.log.w - 4.0, layout.log.y + layout.log.h - 4.0);
    let press = hud_press(&layout, corner, viewport);
    layout.drag_to(press, corner, (corner.0 - 5000.0, corner.1 - 5000.0), viewport);
    assert!(layout.log.w >= 240.0, "log min w: {:?}", layout.log);
    assert!(layout.log.h >= 110.0, "log min h: {:?}", layout.log);
    let corner = (
        layout.status.x + layout.status.w - 4.0,
        layout.status.y + layout.status.h - 4.0,
    );
    let press = hud_press(&layout, corner, viewport);
    layout.drag_to(press, corner, (corner.0 - 5000.0, corner.1 - 5000.0), viewport);
    assert!(layout.status.w >= 130.0, "status min w: {:?}", layout.status);
    assert!(layout.status.h >= 150.0, "status min h: {:?}", layout.status);
}

#[test]
fn hud_tabs_expand_reset_and_press_routing() {
    let viewport = (1280, 720);
    let mut layout = HudLayout::default_for(viewport);
    // Tab clicks resolve to tab actions, not drags.
    let combat_tab = (layout.log.x + 70.0, layout.log.y + 10.0);
    assert_eq!(
        hud_press(&layout, combat_tab, viewport),
        HudPress::Tab(LogTab::Combat)
    );
    let all_tab = (layout.log.x + 20.0, layout.log.y + 10.0);
    assert_eq!(hud_press(&layout, all_tab, viewport), HudPress::Tab(LogTab::All));
    // Expand chevron (top-right of the log header).
    let expand = (layout.log.x + layout.log.w - 14.0, layout.log.y + 10.0);
    assert_eq!(hud_press(&layout, expand, viewport), HudPress::Expand);
    let h0 = layout.log.h;
    let y0 = layout.log.y;
    layout.toggle_expand(viewport);
    assert!(layout.log.h > h0, "expanded taller");
    assert!(layout.log.y < y0, "grows upward");
    assert_eq!(layout.log.y + layout.log.h, y0 + h0, "bottom edge pinned");
    layout.toggle_expand(viewport);
    assert_eq!((layout.log.y, layout.log.h), (y0, h0), "collapse restores");

    // Press outside both windows: not the HUD's (camera /
    // gameplay path proceeds exactly as today).
    assert_eq!(hud_press(&layout, (640.0, 300.0), viewport), HudPress::Outside);
    // Press inside the log body: swallowed by the HUD (no
    // camera drag, no game input), but not a drag.
    let body = (layout.log.x + 100.0, layout.log.y + 100.0);
    assert_eq!(hud_press(&layout, body, viewport), HudPress::Inside);

    // Reset restores the mockup-03 default layout.
    layout.log.x = 400.0;
    layout.status.y = 300.0;
    layout.log_tab = LogTab::Combat;
    layout.reset(viewport);
    assert_eq!(layout, HudLayout::default_for(viewport));
}

#[test]
fn hud_right_click_surfaces_are_all_hud_owned() {
    // Joey 2026-12-14: right clicks must not reach the
    // ground behind the menu. Every sub-surface of both
    // HUD windows (status body/grip, log header/tabs/body/
    // scrollbar/grip) hit-tests as HUD-owned, never
    // Outside — the engine consumes right press/release
    // there and sends no game input / tile pick.
    let viewport = (1280, 720);
    let layout = HudLayout::default_for(viewport);
    let (s, l) = (layout.status, layout.log);
    let points = [
        ("status body", (s.x + 40.0, s.y + 40.0)),
        ("status grip", (s.x + s.w - 4.0, s.y + s.h - 4.0)),
        ("status edge", (s.x + 1.0, s.y + s.h - 1.0)),
        ("log header", (l.x + 240.0, l.y + 10.0)),
        ("log ALL tab", (l.x + 20.0, l.y + 10.0)),
        ("log COMBAT tab", (l.x + 70.0, l.y + 10.0)),
        ("log DIALOGUE tab", (l.x + 150.0, l.y + 10.0)),
        ("log expand", (l.x + l.w - 14.0, l.y + 10.0)),
        ("log reset", (l.x + l.w - 50.0, l.y + 10.0)),
        ("log body", (l.x + 100.0, l.y + 100.0)),
        ("log scrollbar", (l.x + l.w - 4.0, l.y + 100.0)),
        ("log grip", (l.x + l.w - 4.0, l.y + l.h - 4.0)),
    ];
    for (name, point) in points {
        assert_ne!(
            hud_press(&layout, point, viewport),
            HudPress::Outside,
            "{name} at {point:?} is HUD-owned"
        );
    }
    // Bare world between the windows is not the HUD's.
    assert_eq!(hud_press(&layout, (640.0, 300.0), viewport), HudPress::Outside);
}
