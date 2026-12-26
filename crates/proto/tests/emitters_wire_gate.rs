//! Live emitters wire gate: Snapshot/Delta `emitters`
//! roundtrip, and absent field = the pre-emitter encoding
//! (additive field, old data reads as None).

use proto::samples::{sample_delta, sample_snapshot};
use proto::{decode_message, encode_message, LightEmitterT, MessageT, Vec3fT};

fn emitter() -> LightEmitterT {
    let mut e = LightEmitterT::default();
    e.pos = Some(Vec3fT { x: 12.5, y: 9.5, z: 0.85 });
    e.dir = Some(Vec3fT { x: 0.0, y: 0.0, z: -1.0 });
    e.half_angle_deg = 180.0;
    e.range = 4.28;
    e.intensity = 1.35;
    e.color_r = 1.0;
    e.color_g = 0.6;
    e.color_b = 0.2;
    e.kind = 0;
    e
}

#[test]
fn snapshot_and_delta_emitters_roundtrip() {
    let mut snap = sample_snapshot();
    snap.emitters = Some(vec![emitter()]);
    let msg = MessageT::Snapshot(Box::new(snap));
    assert_eq!(decode_message(&encode_message(&msg)).unwrap(), msg);

    let mut delta = sample_delta();
    delta.emitters = Some(vec![]);
    let msg = MessageT::Delta(Box::new(delta));
    let back = decode_message(&encode_message(&msg)).unwrap();
    assert_eq!(back, msg);
    // Present-but-empty survives as Some(empty) = all off,
    // distinct from absent = unchanged.
    match back {
        MessageT::Delta(d) => assert_eq!(d.emitters, Some(vec![])),
        _ => panic!("delta"),
    }
}

#[test]
fn absent_emitters_read_as_none() {
    let msg = MessageT::Snapshot(Box::new(sample_snapshot()));
    match decode_message(&encode_message(&msg)).unwrap() {
        MessageT::Snapshot(s) => assert_eq!(s.emitters, None),
        _ => panic!("snapshot"),
    }
    let msg = MessageT::Delta(Box::new(sample_delta()));
    match decode_message(&encode_message(&msg)).unwrap() {
        MessageT::Delta(d) => assert_eq!(d.emitters, None),
        _ => panic!("delta"),
    }
}
