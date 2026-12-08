//! Combat-effects gates (slice 2): melee scratch + projectile streak
//! parameters, scratch orientation, degenerate-input fallback, and the
//! P1 perf work (max_seq tracking, spawned-set pruning, Copy effect
//! family instead of a per-emitter String).
//!
//! Written failing-first against the new API (`Emitter::axis`,
//! `Emitter::family`, `Emitter::seed`, `TransientSystem::spawned_len` /
//! `max_seq`): before the slice-2 implementation these tests do not
//! compile — that is the failing signal for new surface, since there
//! is no old behaviour to fail against.

use proto::{EffectEventT, EffectKind, EffectsT, Vec3iT};
use transient::{
    params_for, EffectFamily, TransientSystem, CLASS_ENERGY, CLASS_FLAME, CLASS_GENERIC,
};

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

fn effects(seq: u64, events: Vec<EffectEventT>) -> EffectsT {
    let mut e = EffectsT::default();
    e.seq = seq;
    e.events = Some(events);
    e
}

fn approx(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-6)
}

/// A melee scratch from each of the 8 neighbour directions (plus the
/// diagonal is in the set): its axis is the attacker->victim unit
/// vector, it sits at the victim tile, and it carries white-core /
/// red-edge scratch parameters.
#[test]
fn scratch_axis_all_8_directions() {
    // (dx, dy) -> expected unit axis, in tile space.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let dirs: [((i32, i32), [f32; 3]); 8] = [
        ((1, 0), [1.0, 0.0, 0.0]),
        ((-1, 0), [-1.0, 0.0, 0.0]),
        ((0, 1), [0.0, 1.0, 0.0]),
        ((0, -1), [0.0, -1.0, 0.0]),
        ((1, 1), [s, s, 0.0]),
        ((1, -1), [s, -s, 0.0]),
        ((-1, 1), [-s, s, 0.0]),
        ((-1, -1), [-s, -s, 0.0]),
    ];
    for ((dx, dy), want) in dirs {
        let mut sys = TransientSystem::new();
        let msg = effects(
            1,
            vec![event(
                EffectKind::MeleeSlash,
                "melee_scratch",
                (5, 5, 0),
                (5 + dx, 5 + dy, 0),
                180,
            )],
        );
        assert_eq!(sys.ingest(&msg), 1);
        let e = &sys.active()[0];
        assert_eq!(e.kind, EffectKind::MeleeSlash, "dir ({dx}, {dy})");
        assert_eq!(e.family, EffectFamily::MeleeScratch, "dir ({dx}, {dy})");
        assert!(
            e.axis.map(|a| approx(a, want)).unwrap_or(false),
            "dir ({dx}, {dy}): axis {:?} != {want:?}",
            e.axis
        );
        assert_eq!(
            e.position(0),
            [5.0 + dx as f32, 5.0 + dy as f32, 0.0],
            "slash sits at the victim tile"
        );
        let p = e.params.unwrap();
        assert_eq!(p.color, [1.0, 1.0, 1.0], "white core");
        assert_eq!(p.edge_color, [0.9, 0.1, 0.1], "red edge");
        assert!(p.emissive_strength > 1.0, "HDR core for bloom");
    }
}

/// A zero-length scratch (from == to) is degenerate input: it must
/// fall back to a plain HitFlash — never panic, never a NaN axis.
#[test]
fn degenerate_scratch_falls_back_to_hit_flash() {
    let mut sys = TransientSystem::new();
    let msg = effects(
        1,
        vec![event(
            EffectKind::MeleeSlash,
            "melee_scratch",
            (5, 5, 0),
            (5, 5, 0),
            180,
        )],
    );
    assert_eq!(sys.ingest(&msg), 1);
    let e = &sys.active()[0];
    assert_eq!(e.kind, EffectKind::HitFlash, "degenerate slash is a flash");
    assert_eq!(e.axis, None, "no axis on a zero-length slash");
    assert_eq!(e.family, EffectFamily::HitFlash);
    let p = e.params.unwrap();
    assert_eq!(p.render_class, CLASS_ENERGY);
    assert_eq!(p.color, [1.0, 1.0, 1.0]);
    // No NaN anywhere in the emitter's geometry.
    assert!(e.position(0).iter().all(|c| c.is_finite()));
}

/// The scratch is kind-gated, not id-gated: a HitFlash carrying the
/// id "melee_scratch" (exactly what the degenerate fallback
/// produces) must resolve to plain flash parameters, not scratch
/// parameters — otherwise the fallback would still draw a slash.
#[test]
fn scratch_is_kind_gated_not_id_gated() {
    let p = params_for(EffectKind::HitFlash, "melee_scratch").unwrap();
    assert_eq!(p.render_class, CLASS_ENERGY);
    assert_eq!(p.color, [1.0, 1.0, 1.0]);
    assert_eq!(p.edge_color, [1.0, 1.0, 1.0], "flash has no red edge");
}

/// Projectile streak parameters per family: bullet (pale
/// yellow-white, thin), flame (orange flame class), shrapnel
/// (grey), arrow/bolt (thinner still), thrown (generic), muzzle
/// flash, line flame.
#[test]
fn projectile_streak_params_per_family() {
    let cases: [(&str, EffectFamily, u32, f32); 7] = [
        ("bullet", EffectFamily::Bullet, CLASS_ENERGY, 0.22),
        ("bullet_flame", EffectFamily::BulletFlame, CLASS_FLAME, 0.3),
        (
            "bullet_shrapnel",
            EffectFamily::BulletShrapnel,
            CLASS_GENERIC,
            0.18,
        ),
        ("arrow", EffectFamily::Arrow, CLASS_ENERGY, 0.12),
        ("bolt", EffectFamily::Bolt, CLASS_ENERGY, 0.12),
        ("thrown", EffectFamily::Thrown, CLASS_GENERIC, 0.3),
        ("line_flame", EffectFamily::LineFlame, CLASS_FLAME, 0.5),
    ];
    for (id, family, class, size) in cases {
        let p = params_for(EffectKind::Projectile, id).unwrap();
        assert_eq!(p.render_class, class, "id {id}");
        assert_eq!(p.size, size, "id {id}");
        // The family the emitter carries must agree with params.
        let mut sys = TransientSystem::new();
        let msg = effects(
            1,
            vec![event(EffectKind::Projectile, id, (0, 0, 0), (5, 0, 0), 200)],
        );
        assert_eq!(sys.ingest(&msg), 1);
        assert_eq!(sys.active()[0].family, family, "id {id}");
        // A projectile's axis is its flight direction.
        assert!(
            sys.active()[0]
                .axis
                .map(|a| approx(a, [1.0, 0.0, 0.0]))
                .unwrap_or(false),
            "id {id}: flight axis"
        );
    }
    let muzzle = params_for(EffectKind::Projectile, "muzzle_flash").unwrap();
    assert_eq!(muzzle.render_class, CLASS_ENERGY);
    assert_eq!(muzzle.size, 1.0, "muzzle size is the star diameter in tiles (slice 6)");
    assert_eq!(muzzle.color, [1.0, 1.0, 0.95], "star core is white-hot");
    assert_eq!(muzzle.edge_color, [1.0, 0.55, 0.15], "star edge is orange");
    let flame = params_for(EffectKind::Projectile, "bullet_flame").unwrap();
    assert_eq!(flame.color, [1.0, 0.55, 0.15], "flame is orange");
    let shrap = params_for(EffectKind::Projectile, "bullet_shrapnel").unwrap();
    assert_eq!(shrap.color, [0.6, 0.6, 0.62], "shrapnel is grey");
}

/// A long (20-tile) shot is on its flight line at t=0, mid-flight,
/// and the end — and its axis is the flight direction.
#[test]
fn long_shot_on_flight_line() {
    let mut sys = TransientSystem::new();
    let msg = effects(
        7,
        vec![event(
            EffectKind::Projectile,
            "bullet",
            (0, 0, 0),
            (20, 10, 0),
            400,
        )],
    );
    assert_eq!(sys.ingest(&msg), 1);
    let e = &sys.active()[0];
    assert_eq!(e.position(0), [0.0, 0.0, 0.0]);
    assert_eq!(e.position(200), [10.0, 5.0, 0.0]);
    assert_eq!(e.position(399), [19.95, 9.975, 0.0]);
    let len = (20.0f32 * 20.0 + 10.0 * 10.0).sqrt();
    assert!(
        e.axis
            .map(|a| approx(a, [20.0 / len, 10.0 / len, 0.0]))
            .unwrap_or(false),
        "axis {:?}",
        e.axis
    );
}

/// A zero-length projectile (from == to) has no axis and no NaN —
/// it sits on its tile like a flash.
#[test]
fn zero_length_projectile_has_no_axis_no_nan() {
    let mut sys = TransientSystem::new();
    let msg = effects(
        1,
        vec![event(
            EffectKind::Projectile,
            "bullet",
            (3, 3, 0),
            (3, 3, 0),
            100,
        )],
    );
    assert_eq!(sys.ingest(&msg), 1);
    let e = &sys.active()[0];
    assert_eq!(e.axis, None);
    assert_eq!(e.position(50), [3.0, 3.0, 0.0]);
    assert!(e.position(50).iter().all(|c| c.is_finite()));
}

/// A mixed combat flush (two scratches, a bullet, a muzzle flash, a
/// hit flash) re-sent spawns nothing twice, and everything expires
/// after its duration — no leftovers.
#[test]
fn combat_flush_resend_and_expiry() {
    let flush = effects(
        4,
        vec![
            event(
                EffectKind::MeleeSlash,
                "melee_scratch",
                (5, 5, 0),
                (6, 5, 0),
                180,
            ),
            event(
                EffectKind::MeleeSlash,
                "melee_scratch",
                (5, 5, 0),
                (5, 6, 0),
                180,
            ),
            event(EffectKind::Projectile, "bullet", (5, 5, 0), (15, 5, 0), 350),
            event(
                EffectKind::Projectile,
                "muzzle_flash",
                (5, 5, 0),
                (5, 5, 0),
                60,
            ),
            event(EffectKind::HitFlash, "hit", (15, 5, 0), (15, 5, 0), 90),
        ],
    );
    let mut sys = TransientSystem::new();
    assert_eq!(sys.ingest(&flush), 5);
    assert_eq!(sys.ingest(&flush), 0, "re-send spawns nothing twice");
    assert_eq!(sys.active().len(), 5);
    // The two scratches have distinct axes.
    let axes: Vec<_> = sys.active()[0..2].iter().map(|e| e.axis).collect();
    assert_ne!(axes[0], axes[1]);
    sys.advance(90);
    assert_eq!(sys.active().len(), 3, "muzzle + hit flash expired");
    sys.advance(10_000);
    assert!(sys.is_empty(), "nothing left over");
}

/// P1: the spawned set is pruned to the latest seq, so its size
/// (and ingest's stale check) does not grow with session length.
/// After 50 messages the set holds only the latest message's keys.
#[test]
fn spawned_set_pruned_to_latest_seq() {
    let mut sys = TransientSystem::new();
    for seq in 1..=50u64 {
        let msg = effects(
            seq,
            vec![
                event(EffectKind::Projectile, "bullet", (0, 0, 0), (5, 0, 0), 200),
                event(EffectKind::HitFlash, "hit", (5, 0, 0), (5, 0, 0), 90),
            ],
        );
        assert_eq!(sys.ingest(&msg), 2, "seq {seq} spawns");
        assert_eq!(sys.max_seq(), seq);
    }
    assert_eq!(
        sys.spawned_len(),
        2,
        "only the latest seq's keys are retained"
    );
    // Stale and re-sent messages still drop / spawn nothing.
    let stale = effects(
        49,
        vec![event(
            EffectKind::Projectile,
            "bullet",
            (0, 0, 0),
            (5, 0, 0),
            200,
        )],
    );
    assert_eq!(sys.ingest(&stale), 0, "older seq is dropped whole");
    let latest = effects(
        50,
        vec![
            event(EffectKind::Projectile, "bullet", (0, 0, 0), (5, 0, 0), 200),
            event(EffectKind::HitFlash, "hit", (5, 0, 0), (5, 0, 0), 90),
        ],
    );
    assert_eq!(sys.ingest(&latest), 0, "re-send of latest spawns nothing");
    assert_eq!(sys.spawned_len(), 2);
}

/// The per-emitter seed is deterministic per effect id: the same id
/// seeds the same value in two independent systems (fxwire hashes
/// the seed, not the string — same pixels as before for existing
/// effects).
#[test]
fn seed_is_deterministic_per_effect_id() {
    let mk = |id: &str| {
        let mut sys = TransientSystem::new();
        let msg = effects(
            1,
            vec![event(EffectKind::Projectile, id, (0, 0, 0), (5, 0, 0), 200)],
        );
        sys.ingest(&msg);
        sys.active()[0].seed
    };
    assert_eq!(mk("bullet"), mk("bullet"));
    assert_ne!(mk("bullet"), mk("bullet_flame"));
}

/// Slice 4 (P1): the concurrent-emitter cap keeps
/// player-involved emitters first (spawn order), then the newest
/// non-player ones, up to the cap. A horde turn's flood of
/// monster-vs-monster scratches must never evict the player's
/// own.
#[test]
fn live_emitter_cap_keeps_player_involved_newest() {
    let player = [5.0f32, 10.0, 0.0];
    let mut sys = TransientSystem::new();
    let mut evs = Vec::new();
    // One player-involved scratch (the first spawned), then 9
    // distant monster scratches.
    evs.push(event(
        EffectKind::MeleeSlash,
        "melee_scratch",
        (4, 10, 0),
        (5, 10, 0),
        180,
    ));
    for i in 0..9 {
        evs.push(event(
            EffectKind::MeleeSlash,
            "melee_scratch",
            (20 + i, 20, 0),
            (21 + i, 20, 0),
            180,
        ));
    }
    sys.ingest(&effects(1, evs));
    assert_eq!(sys.active().len(), 10);
    sys.cap_concurrent(4, |e| e.from == [4.0, 10.0, 0.0] || e.to == player);
    let kept = sys.active();
    assert_eq!(kept.len(), 4, "cap is a hard cap");
    assert!(
        kept.iter().any(|e| e.to == player),
        "the player-involved scratch survives the cap"
    );
    // The other three kept are the NEWEST non-player scratches.
    let rest: Vec<[f32; 3]> = kept
        .iter()
        .filter(|e| e.to != player)
        .map(|e| e.from)
        .collect();
    assert_eq!(
        rest,
        vec![[26.0, 20.0, 0.0], [27.0, 20.0, 0.0], [28.0, 20.0, 0.0]],
        "non-player slots go to the newest emitters, in spawn order"
    );
}

/// Slice-6 `delay_ms`: an impact flash starts when the projectile
/// arrives, not when the shot is fired. The emitter is retained
/// before its start (advance must not prune it), is not alive
/// before ingest + delay, is alive at start, and expires at
/// start + duration. The snapshot constructors agree: a scene
/// seated before the delay holds no such emitter.
#[test]
fn delayed_emitter_starts_late_and_expires_late() {
    use transient::TransientSystem;
    let mut flash = event(EffectKind::HitFlash, "hit", (15, 5, 0), (15, 5, 0), 100);
    flash.delay_ms = 140;
    let msg = effects(1, vec![flash]);
    let mut sys = TransientSystem::new();
    assert_eq!(sys.ingest(&msg), 1);
    let e = &sys.active()[0];
    assert_eq!(e.start_ms, 140, "delay shifts the start off ingest");
    assert!(!e.alive(0), "not alive at ingest");
    assert!(!e.alive(139), "not alive one ms before the delay ends");
    assert!(e.alive(140), "alive at the delayed start");
    assert!(e.alive(239), "alive at the last ms of its life");
    assert!(!e.alive(240), "expired at start + duration");
    // Advance before the start must retain, not prune: the
    // impact flash has to survive until the bullet arrives.
    sys.advance(50);
    assert_eq!(sys.active().len(), 1, "advance before start retains the delayed emitter");
    sys.advance(240);
    assert!(sys.is_empty(), "advance past start + duration expires it");
}
