//! Combat effects, slice 4 (effect-quad pass): the instance split.
//!
//! Oriented emitters (scratch + projectile streaks + muzzle star)
//! build effect quads; bursts/flashes stay field volumes. A
//! zero-length projectile (no axis to draw) falls back to the
//! field pass, so it never vanishes silently.
//!
//! Written failing-first: `EffectFamily::is_oriented` and
//! `fxwire::effect_quad_instances` do not exist yet.

use engine::fxwire;
use proto::{EffectEventT, EffectKind, EffectsT, Vec3iT};
use transient::TransientSystem;

fn v3(x: i32, y: i32, z: i32) -> Option<Vec3iT> {
    Some(Vec3iT { x, y, z })
}

fn event(
    kind: EffectKind,
    id: &str,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    ms: u32,
) -> EffectEventT {
    let mut e = EffectEventT::default();
    e.kind = kind;
    e.effect_id = Some(id.into());
    e.from_pos = v3(from.0, from.1, from.2);
    e.to_pos = v3(to.0, to.1, to.2);
    e.duration_ms = ms;
    e
}

fn approx(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-4)
}

fn approx1(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn quad_builder_splits_oriented_from_volumes() {
    let mut sys = TransientSystem::new();
    let mut fx = EffectsT::default();
    fx.seq = 1;
    fx.events = Some(vec![
        // Scratch east across the house centre.
        event(EffectKind::MeleeSlash, "melee_scratch", (4, 6, 0), (6, 6, 0), 180),
        // Bullet diagonal, mid-flight at now=500.
        event(EffectKind::Projectile, "bullet", (2, 2, 0), (10, 10, 0), 1000),
        // Muzzle flash east from the shooter (slice 6): a star
        // quad, not a field volume — from = shooter, to = target
        // carries the shot direction.
        event(EffectKind::Projectile, "muzzle_flash", (2, 2, 0), (6, 2, 0), 60),
        // Zero-length bullet: no axis — falls back to a blob.
        event(EffectKind::Projectile, "bullet", (5, 5, 0), (5, 5, 0), 200),
        // Explosion: a volume, not a quad.
        event(EffectKind::Explosion, "explosion", (6, 6, 0), (6, 6, 0), 2000),
    ]);
    sys.ingest(&fx);
    let emitters = sys.active();

    let quads = fxwire::effect_quad_instances(emitters, 500);
    assert_eq!(quads.len(), 3, "scratch + bullet + muzzle star (zero-length bullet, explosion stay volumes)");

    let scratch = &quads[0];
    assert!(approx(scratch.center, [5.5, 1.8, -6.5]), "scratch centre is the attacker->victim midpoint, got {:?}", scratch.center);
    assert!(approx(scratch.axis, [1.0, 0.0, 0.0]), "scratch axis is east, got {:?}", scratch.axis);
    assert!(approx1(scratch.length, 2.0), "scratch spans attacker->victim, got {}", scratch.length);
    assert!(approx1(scratch.width, 0.18), "scratch width is the slice-2 size, got {}", scratch.width);
    assert!(approx(scratch.color, [1.0, 1.0, 1.0]), "scratch core is white, got {:?}", scratch.color);
    assert!(approx(scratch.edge_color, [0.9, 0.1, 0.1]), "scratch edge is red, got {:?}", scratch.edge_color);
    assert_eq!(scratch.shape, fx::render::QUAD_SHAPE_STREAK, "scratch is a streak quad");

    let bullet = &quads[1];
    assert!(approx(bullet.center, [6.5, 1.8, -6.5]), "bullet quad sits at the mid-flight position, got {:?}", bullet.center);
    assert!(
        approx(bullet.axis, [0.70710677, 0.0, -0.70710677]),
        "bullet axis is the flight direction in world space, got {:?}",
        bullet.axis
    );
    assert!(approx1(bullet.length, 1.0), "streak length is the 1-tile default, got {}", bullet.length);
    assert!(approx1(bullet.width, 0.22), "bullet thickness is the slice-2 size, got {}", bullet.width);
    assert_eq!(bullet.shape, fx::render::QUAD_SHAPE_STREAK, "bullet is a streak quad");

    // The muzzle star: centred half a tile east of the shooter
    // (world x 2.5 + 0.5 = 3.0) — at the muzzle, in front of the
    // shooter tile, not on it — a square quad of the star
    // diameter, white-hot core, orange edge, star shape.
    let muzzle = &quads[2];
    assert!(approx(muzzle.center, [3.0, 1.8, -2.5]), "muzzle star sits forward of the shooter at the muzzle, got {:?}", muzzle.center);
    assert!(approx(muzzle.axis, [1.0, 0.0, 0.0]), "muzzle axis is the shot direction, got {:?}", muzzle.axis);
    assert!(approx1(muzzle.length, 1.0), "star quad is square, length is the star diameter, got {}", muzzle.length);
    assert!(approx1(muzzle.width, 1.0), "star quad is square, width is the star diameter, got {}", muzzle.width);
    assert!(approx(muzzle.color, [1.0, 1.0, 0.95]), "star core is white-hot, got {:?}", muzzle.color);
    assert!(approx(muzzle.edge_color, [1.0, 0.55, 0.15]), "star edge is orange, got {:?}", muzzle.edge_color);
    assert_eq!(muzzle.shape, fx::render::QUAD_SHAPE_STAR, "muzzle is a star quad, not a streak");

    let vols = fxwire::transient_instances(emitters, 500);
    assert_eq!(vols.len(), 2, "zero-length bullet + explosion stay in the field pass");
}

/// The snapshot half of the delay contract (slice 6 — the
/// transient crate cannot depend on the engine crate, so this
/// lives here): a scene seated before the delay holds no such
/// emitter, so the muzzle panel at +30 ms shows no hit flash.
#[test]
fn delayed_emitter_absent_from_early_snapshots() {
    let mut flash = event(EffectKind::HitFlash, "hit", (15, 5, 0), (15, 5, 0), 100);
    flash.delay_ms = 140;
    let mut fx = EffectsT::default();
    fx.seq = 1;
    fx.events = Some(vec![flash]);
    let early = engine::frame::TransientScene::from_effects(std::slice::from_ref(&fx), 30);
    assert!(early.emitters.is_empty(), "no hit flash in a +30 ms snapshot");
    let at_arrival = engine::frame::TransientScene::from_effects(std::slice::from_ref(&fx), 150);
    assert_eq!(at_arrival.emitters.len(), 1, "the flash is seated once it starts");
}
