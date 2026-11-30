//! Look-cursor protocol gate (2026-11-30, plan
//! ~/workspace/your_files/look-cursor-plan-2026-11-30.md):
//! the UiFrame table gains four ADDITIVE trailing fields —
//! `look_cursor_active` + `look_cursor_x/y/z` — carrying the
//! sim's look-around cursor tile to the engine, the way CDDA
//! draws its cursor on the terrain. Two properties:
//!
//! - Round-trip: a UiFrame with the cursor set survives
//!   encode/decode with every field intact.
//! - Old reader: a decoder built from the FROZEN pre-change
//!   schema (tests/fixtures/cdda_ipc_v1.fbs, bindings in
//!   proto::generated_v1) decodes a cursor-carrying UiFrame
//!   without error and sees every field it knows unchanged —
//!   the new fields are simply absent from its view (the
//!   gate 1.9 / 10.1a additive-evolution pattern).

use proto::{decode_message, encode_message, MessageT, UiFrameT, UiMode};

fn cursor_frame() -> UiFrameT {
    let mut f = UiFrameT::default();
    f.buffer_index = 1;
    f.width = 1280;
    f.height = 720;
    f.stride = 1280 * 4;
    f.seq = 42;
    f.mode = UiMode::UiInput;
    f.terrain_rect_x = 0;
    f.terrain_rect_y = 0;
    f.terrain_rect_w = 853;
    f.terrain_rect_h = 720;
    f.look_cursor_active = true;
    f.look_cursor_x = 7;
    f.look_cursor_y = 11;
    f.look_cursor_z = 0;
    f
}

#[test]
fn look_cursor_fields_round_trip() {
    let bytes = encode_message(&MessageT::UiFrame(Box::new(cursor_frame())));
    match decode_message(&bytes).expect("cursor UiFrame decodes") {
        MessageT::UiFrame(f) => {
            assert!(f.look_cursor_active, "active flag round-trips");
            assert_eq!(
                (f.look_cursor_x, f.look_cursor_y, f.look_cursor_z),
                (7, 11, 0),
                "cursor tile round-trips"
            );
            // Known fields are untouched by the addition.
            assert_eq!(f.seq, 42);
            assert_eq!(f.mode, UiMode::UiInput);
            assert_eq!(f.terrain_rect_w, 853);
        }
        other => panic!("expected UiFrame, got {other:?}"),
    }

    // Inactive is the default: an ordinary frame carries no
    // cursor, and decoders must see active=false.
    let mut plain = cursor_frame();
    plain.look_cursor_active = false;
    let bytes = encode_message(&MessageT::UiFrame(Box::new(plain)));
    match decode_message(&bytes).expect("plain UiFrame decodes") {
        MessageT::UiFrame(f) => assert!(!f.look_cursor_active),
        other => panic!("expected UiFrame, got {other:?}"),
    }
}

#[test]
fn look_cursor_old_reader_ignores_new_fields() {
    use proto::generated_v1::cdda::ipc as v1;

    let bytes = encode_message(&MessageT::UiFrame(Box::new(cursor_frame())));
    let env = v1::root_as_envelope(&bytes).expect("v1 verifier accepts a cursor UiFrame");
    match env.unpack().message {
        v1::MessageT::UiFrame(f) => {
            assert_eq!(f.seq, 42, "v1 reader sees the known fields intact");
            assert_eq!(f.mode, v1::UiMode::UiInput);
            assert_eq!(
                (f.terrain_rect_x, f.terrain_rect_y, f.terrain_rect_w, f.terrain_rect_h),
                (0, 0, 853, 720),
                "v1 reader sees the terrain rect intact"
            );
        }
        other => panic!("v1 reader expected UiFrame, got {other:?}"),
    }
}
