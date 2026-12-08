//! Effect id + kind → transient emitter parameters.
//!
//! Render class ids mirror `fx::effect::RenderClass::id()` (fx
//! crate, Phase 2b): Smoke 0, Flame 1, Gas 2, Liquid 3, Energy 4,
//! Generic 5. A transient emitter is drawn by the same shader
//! classes as the field volumes; these parameters are the whole
//! contract between this crate and that pass.

use proto::EffectKind;

/// Shader parameters for one transient emitter, in the Phase 2b
/// parameter space (colors are linear-ish display values in
/// [0, 1], emissive strength is an HDR multiplier — the post
/// stack's bloom picks up anything above ~1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmitterParams {
    /// fx render class id (see module docs).
    pub render_class: u32,
    pub color: [f32; 3],
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    /// Nominal emitter extent in tiles (a burst is wider than a
    /// tracer point). For a melee slash this is the slash *width*;
    /// the slash length comes from the emitter's axis times the
    /// attacker->victim distance. For a projectile streak this is
    /// the streak *thickness*.
    pub size: f32,
    /// Edge colour for the slice-4 effect-quad pass: the slash /
    /// streak is drawn as a bright core (`color`) fading to this
    /// edge colour. Families without a distinct edge set it equal
    /// to `color` (a uniform streak); only the scratch has a red
    /// edge on a white core.
    pub edge_color: [f32; 3],
}

pub const CLASS_SMOKE: u32 = 0;
pub const CLASS_FLAME: u32 = 1;
pub const CLASS_GAS: u32 = 2;
pub const CLASS_LIQUID: u32 = 3;
pub const CLASS_ENERGY: u32 = 4;
pub const CLASS_GENERIC: u32 = 5;

/// The resolved family of one effect event: a `Copy` enum the
/// emitter carries instead of a per-emitter `String` (P1 — the
/// string was the one allocation per spawn). Resolved once at
/// ingest by [`family_for`]; the engine and the gates match on
/// this, never on substrings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectFamily {
    MeleeScratch,
    Bullet,
    BulletFlame,
    BulletShrapnel,
    Arrow,
    Bolt,
    Thrown,
    MuzzleFlash,
    LineFlame,
    Explosion,
    Blood,
    Smoke,
    HitFlash,
    Sound,
    Generic,
}

impl EffectFamily {
    /// Families drawn as oriented quads (slice 4): a slash or a
    /// streak has a direction worth drawing. Bursts, flashes,
    /// smoke and blood stay field volumes; `Sound` has no visual.
    /// Except the muzzle flash (slice-6 fix): it draws as a
    /// star-shaped quad (see `fx::render::QUAD_SHAPE_STAR`),
    /// because a field volume projects as a square and a
    /// muzzle flash must read as radial spikes, not a cube.
    pub fn is_oriented(self) -> bool {
        matches!(
            self,
            EffectFamily::MeleeScratch
                | EffectFamily::Bullet
                | EffectFamily::BulletFlame
                | EffectFamily::BulletShrapnel
                | EffectFamily::Arrow
                | EffectFamily::Bolt
                | EffectFamily::Thrown
                | EffectFamily::LineFlame
                | EffectFamily::MuzzleFlash
        )
    }
}

/// Resolve (kind, effect id) to a family.
///
/// Resolution order: the kind names a known effect family first
/// for the scratch, then id substrings, then the kind's default.
/// Unknown ids fall back to a visible generic emitter.
///
/// The scratch is **kind-gated, not id-gated**: only
/// `EffectKind::MeleeSlash` resolves to `MeleeScratch`. A
/// `HitFlash` carrying the id `"melee_scratch"` — exactly what
/// the system's degenerate-slash fallback produces — must resolve
/// to plain flash parameters, or the fallback would still draw a
/// slash.
pub fn family_for(kind: EffectKind, effect_id: &str) -> EffectFamily {
    if kind == EffectKind::MeleeSlash {
        return EffectFamily::MeleeScratch;
    }
    // Sound markers have no visual emitter whatever the id says
    // (a "gunshot" id contains "shot" — it must still be a sound,
    // not a bullet). This check is before the id substrings, the
    // way the old `params_for` returned None for Sound first.
    if kind == EffectKind::Sound {
        return EffectFamily::Sound;
    }
    let id = effect_id.to_ascii_lowercase();
    if id.contains("explosion") || id.contains("grenade") || id.contains("bomb") {
        return EffectFamily::Explosion;
    }
    if id.contains("line_flame") || id.contains("lineflame") {
        return EffectFamily::LineFlame;
    }
    if id.contains("muzzle") || id.contains("flash") {
        return EffectFamily::MuzzleFlash;
    }
    if id.contains("flame") {
        return EffectFamily::BulletFlame;
    }
    if id.contains("shrapnel") {
        return EffectFamily::BulletShrapnel;
    }
    if id.contains("bullet") || id.contains("shot") || id.contains("tracer") {
        return EffectFamily::Bullet;
    }
    if id.contains("arrow") {
        return EffectFamily::Arrow;
    }
    if id.contains("bolt") {
        return EffectFamily::Bolt;
    }
    if id.contains("thrown") {
        return EffectFamily::Thrown;
    }
    if id.contains("smoke") {
        return EffectFamily::Smoke;
    }
    if id.contains("blood") || id.contains("splash") {
        return EffectFamily::Blood;
    }
    match kind {
        EffectKind::Explosion => EffectFamily::Explosion,
        EffectKind::Projectile => EffectFamily::Bullet,
        EffectKind::HitFlash => EffectFamily::HitFlash,
        EffectKind::Sound => EffectFamily::Sound,
        _ => EffectFamily::Generic,
    }
}

/// Parameters for one resolved family.
pub fn params_for_family(family: EffectFamily) -> Option<EmitterParams> {
    // Sound markers have no visual emitter: they are forwarded to
    // the engine's audio hook as data (the Emitter records them
    // with `params: None`) and expire immediately.
    if family == EffectFamily::Sound {
        return None;
    }
    let p = |render_class: u32,
             color: [f32; 3],
             emissive: [f32; 3],
             emissive_strength: f32,
             size: f32,
             edge_color: [f32; 3]| {
        EmitterParams {
            render_class,
            color,
            emissive,
            emissive_strength,
            size,
            edge_color,
        }
    };
    Some(match family {
        EffectFamily::Sound => unreachable!(),
        EffectFamily::MeleeScratch => p(
            CLASS_ENERGY,
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
            2.2,
            0.18,
            [0.9, 0.1, 0.1],
        ),
        EffectFamily::Explosion => p(
            CLASS_FLAME,
            [0.98, 0.55, 0.16],
            [1.0, 0.62, 0.18],
            3.2,
            1.6,
            [0.98, 0.55, 0.16],
        ),
        EffectFamily::MuzzleFlash => p(
            CLASS_ENERGY,
            // White-hot core fading to orange at the spikes
            // (the reference: star flash, bright centre,
            // warm rim). Size is the star's diameter in tiles
            // — the quad path builds a square quad of this size,
            // it is not a field-blob size anymore.
            [1.0, 1.0, 0.95],
            [1.0, 0.85, 0.5],
            2.6,
            1.0,
            [1.0, 0.55, 0.15],
        ),
        EffectFamily::Bullet => p(
            CLASS_ENERGY,
            [1.0, 0.92, 0.65],
            [1.0, 0.9, 0.55],
            2.0,
            0.22,
            [1.0, 0.92, 0.65],
        ),
        EffectFamily::BulletFlame => p(
            CLASS_FLAME,
            [1.0, 0.55, 0.15],
            [1.0, 0.5, 0.1],
            2.8,
            0.3,
            [1.0, 0.55, 0.15],
        ),
        EffectFamily::BulletShrapnel => p(
            CLASS_GENERIC,
            [0.6, 0.6, 0.62],
            [0.6, 0.6, 0.62],
            0.6,
            0.18,
            [0.6, 0.6, 0.62],
        ),
        EffectFamily::Arrow | EffectFamily::Bolt => p(
            CLASS_ENERGY,
            [0.95, 0.95, 0.85],
            [0.95, 0.95, 0.85],
            1.6,
            0.12,
            [0.95, 0.95, 0.85],
        ),
        EffectFamily::Thrown => p(
            CLASS_GENERIC,
            [0.85, 0.8, 0.7],
            [0.85, 0.8, 0.7],
            0.4,
            0.3,
            [0.85, 0.8, 0.7],
        ),
        EffectFamily::LineFlame => p(
            CLASS_FLAME,
            [1.0, 0.6, 0.2],
            [1.0, 0.55, 0.15],
            2.8,
            0.5,
            [1.0, 0.6, 0.2],
        ),
        EffectFamily::Smoke => p(
            CLASS_SMOKE,
            [0.62, 0.62, 0.64],
            [0.62, 0.62, 0.64],
            0.0,
            1.0,
            [0.62, 0.62, 0.64],
        ),
        EffectFamily::Blood => p(
            CLASS_LIQUID,
            [0.55, 0.06, 0.05],
            [0.55, 0.06, 0.05],
            0.0,
            0.7,
            [0.55, 0.06, 0.05],
        ),
        EffectFamily::HitFlash => p(
            CLASS_ENERGY,
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
            1.8,
            0.6,
            [1.0, 1.0, 1.0],
        ),
        EffectFamily::Generic => p(
            CLASS_GENERIC,
            [0.9, 0.9, 0.9],
            [0.9, 0.9, 0.9],
            0.8,
            0.8,
            [0.9, 0.9, 0.9],
        ),
    })
}

/// Parameters for one event. Resolution order: the effect id names
/// a known effect family first (an explosion is a flame burst
/// whatever the wire kind says), then the kind's default. Unknown
/// ids fall back to a visible generic flash — an unrecognized
/// effect must still appear (a silent drop would read as the game
/// not firing), in the same spirit as the voxelizer's magenta
/// placeholder for unknown tile ids.
pub fn params_for(kind: EffectKind, effect_id: &str) -> Option<EmitterParams> {
    params_for_family(family_for(kind, effect_id))
}
