//! Wall panels (fine walls) menu-option gate (Joey
//! 2026-12-29: "We should have an option in the menu for
//! turning the wal line thing on").
//!
//! The W1 wall-line seating shipped default OFF behind
//! `CDDA_VOXEL_WALL_LINE=1`. This gate proves the menu
//! option that replaces the env-only switch, following
//! the live-emitters Options-row pattern exactly:
//!
//! - persisted `wall_panels` setting, default OFF (the
//!   menu option does NOT flip the D8 default);
//! - precedence explicit env > menu setting > default
//!   OFF, both directions (env 0 beats menu on, env 1
//!   beats menu off; invalid env ignored, the AO /
//!   live-emitters env shape);
//! - wire pick/echo (`WallPanelsMode`, Unspecified =
//!   old sender keeps the current setting);
//! - the effective value seats panels on the snapshot
//!   path (explicit form) and is the frame's seating
//!   input (`CaptureArgs::wall_panels`, default off).
//!
//! Wire-path seating on/off + destruction menu-on are
//! proven in `scene_prep::w1_wall_line_gate` (the
//! extend-mode entry is crate-private); Classic/Modern
//! row behaviour in the sim video/equivalence gates and
//! `blitz_options_doc`.

use engine::capture::CaptureArgs;
use engine::video::{
    validate_request, video_state, wall_panels_effective_from, wall_panels_env_override_from,
    wall_panels_from_wire, wall_panels_to_wire, VideoSettings, WindowMode,
};
use proto::WallPanelsMode;

#[test]
fn wall_panels_default_off_and_persistence_round_trip() {
    // Default OFF: adding the menu row must not flip D8.
    assert!(!VideoSettings::default().wall_panels);
    assert!(!CaptureArgs::default().wall_panels);
    // Absent (settings file predating the row) = off.
    assert!(!VideoSettings::from_json(r#"{"window_mode":"borderless"}"#).wall_panels);
    // Explicit values round-trip through the file shape;
    // a wrong-typed value falls back to the off default.
    assert!(VideoSettings::from_json(r#"{"wall_panels":true}"#).wall_panels);
    assert!(!VideoSettings::from_json(r#"{"wall_panels":false}"#).wall_panels);
    assert!(!VideoSettings::from_json(r#"{"wall_panels":"on"}"#).wall_panels);
}

#[test]
fn wall_panels_env_override_beats_menu_both_ways() {
    // Env 0 beats menu on; env 1 beats menu off.
    assert!(!wall_panels_effective_from(
        true,
        wall_panels_env_override_from(Some("0"))
    ));
    assert!(!wall_panels_effective_from(
        true,
        wall_panels_env_override_from(Some("off"))
    ));
    assert!(wall_panels_effective_from(
        false,
        wall_panels_env_override_from(Some("1"))
    ));
    assert!(wall_panels_effective_from(
        false,
        wall_panels_env_override_from(Some("on"))
    ));
    // No env: the menu setting rules; neither: default off.
    assert!(wall_panels_effective_from(true, None));
    assert!(!wall_panels_effective_from(false, None));
    // Invalid env is ignored (falls through to the
    // setting), never a panic — the AO/emitters shape.
    assert_eq!(wall_panels_env_override_from(Some("banana")), None);
    assert_eq!(wall_panels_env_override_from(None), None);
    assert!(wall_panels_effective_from(
        true,
        wall_panels_env_override_from(Some("banana"))
    ));
}

#[test]
fn wall_panels_wire_pick_echo_and_old_sender() {
    for on in [true, false] {
        assert_eq!(wall_panels_from_wire(wall_panels_to_wire(on)), Some(on));
    }
    assert_eq!(wall_panels_from_wire(WallPanelsMode::Unspecified), None);

    // A pick applies; an old sender (None) cannot reset it.
    let current = VideoSettings {
        wall_panels: true,
        ..VideoSettings::default()
    };
    let kept = validate_request(
        current,
        WindowMode::Windowed,
        (1280, 720),
        None,
        None,
        None,
        None,
        None,
            None,
        None,
        &[],
    );
    assert!(kept.wall_panels, "old sender cannot reset wall panels");
    let picked = validate_request(
        current,
        WindowMode::Windowed,
        (1280, 720),
        None,
        None,
        None,
        Some(false),
        None,
            None,
        None,
        &[],
    );
    assert!(!picked.wall_panels);

    // The echo carries the confirmed setting (the row
    // shows the setting even when env overrides seating).
    assert_eq!(
        video_state(&current, &[], None, None).wall_panels,
        WallPanelsMode::On
    );
    assert_eq!(
        video_state(&VideoSettings::default(), &[], None, None).wall_panels,
        WallPanelsMode::Off
    );
}
