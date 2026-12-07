//! Combat effects, slice 4 (effect-quad pass): headless capture
//! gates on lavapipe. A combat transient scene renders its
//! scratch + tracer + muzzle in BOTH renderers; the effects add
//! pixels but do not move the world (the no-effects frame is the
//! control), and the captures are saved under
//! `~/workspace/combat-captures/` for the visual review (slice 6
//! contact sheet reuses them).
//!
//! GPU halves are adapter-conditional in the established pattern:
//! on NoAdapter they print a loud banner and skip — never a
//! silent pass. lavapipe counts as an adapter.

use std::path::PathBuf;

use engine::capture::{run_capture, CaptureArgs, CaptureError, RendererKind};
use engine::frame::TransientScene;
use proto::{EffectEventT, EffectKind, EffectsT, Vec3iT};

fn out_dir() -> PathBuf {
    // Review artifacts live outside the repo (and outside /tmp,
    // which does not survive a VM replacement).
    let home = std::env::var("HOME").expect("HOME");
    let dir = PathBuf::from(home).join("combat-captures");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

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

/// A combat scene over the fake house: a scratch east across the
/// centre, a bullet diagonal (mid-flight at now=500), a muzzle
/// flash at the shooter. The scratch carries a long fixture
/// duration (not the D7 180 ms) so it is still alive at now=500
/// alongside the mid-flight bullet — the muzzle (60 ms) has
/// expired by then, as it should.
fn combat_scene(now_ms: u64) -> TransientScene {
    let mut fx = EffectsT::default();
    fx.seq = 1;
    fx.events = Some(vec![
        event(EffectKind::MeleeSlash, "melee_scratch", (4, 6, 0), (6, 6, 0), 2000),
        event(EffectKind::Projectile, "bullet", (2, 2, 0), (10, 10, 0), 1000),
        event(EffectKind::Projectile, "muzzle_flash", (2, 2, 0), (2, 2, 0), 60),
    ]);
    TransientScene::from_effects(&[fx], now_ms)
}

fn args(dir: &PathBuf, name: &str, renderer: RendererKind, transients: Option<TransientScene>) -> CaptureArgs {
    CaptureArgs {
        renderer,
        effects_defs: Some(fx::effect::demo_defs()),
        // The demo fields stay off: the fire at (6,6) sits exactly
        // on the combat tiles and would cover the quads. The gate
        // isolates the combat effects; the textured contact sheet
        // (slice 6) shows them over the full scene.
        fx_fields: false,
        transients,
        size: (320, 180),
        // Close on the effect tiles (distance 14, not the
        // frame gate's 28): a 0.18-wide streak is ~2 px at
        // distance 28 — untestable — and ~4 px here.
        camera_target: (5.0, 6.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 14.0,
        cutaway_z: 0,
        out: dir.join(name),
        ..CaptureArgs::default()
    }
}

fn capture(a: &CaptureArgs) -> Option<image::RgbaImage> {
    match run_capture(a) {
        Ok(_) => Some(image::open(&a.out).unwrap().to_rgba8()),
        Err(CaptureError::NoAdapter) => {
            eprintln!("combat_capture_gate: SKIPPED — no wgpu adapter (not a pass)");
            None
        }
        Err(e) => panic!("capture failed: {e}"),
    }
}

fn lum(p: &image::Rgba<u8>) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

fn bright_pixels(img: &image::RgbaImage, threshold: f32) -> usize {
    img.pixels().filter(|p| lum(p) > threshold).count()
}

fn diff_fraction(a: &image::RgbaImage, b: &image::RgbaImage) -> f32 {
    assert_eq!(a.dimensions(), b.dimensions());
    let n = (a.width() * a.height()) as usize;
    let d = a.pixels().zip(b.pixels()).filter(|(x, y)| x.0 != y.0).count();
    d as f32 / n as f32
}

#[test]
fn combat_effects_render_in_both_renderers() {
    let dir = out_dir();
    // now=500: the bullet is mid-flight and the scratch is still
    // alive (fixture duration); the muzzle flash (60 ms) has
    // expired — the frame shows scratch + tracer.
    let scene = combat_scene(500);
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let tag = match renderer {
            RendererKind::Raster => "raster",
            RendererKind::Rt => "rt",
        };
        let with_fx = capture(&args(&dir, &format!("combat-{tag}.png"), renderer, Some(scene.clone())));
        let without_fx = capture(&args(&dir, &format!("combat-no-fx-{tag}.png"), renderer, None));
        let (Some(with_fx), Some(without_fx)) = (with_fx, without_fx) else {
            return;
        };
        let changed = diff_fraction(&with_fx, &without_fx);
        assert!(
            changed > 0.001,
            "{tag}: effects must add pixels (changed {changed:.4})"
        );
        assert!(
            changed < 0.15,
            "{tag}: effects must not move the world (changed {changed:.4})"
        );
        let bright_with = bright_pixels(&with_fx, 200.0);
        let bright_without = bright_pixels(&without_fx, 200.0);
        assert!(
            bright_with > bright_without + 20,
            "{tag}: the scratch/tracer core must add bright pixels (with {bright_with}, without {bright_without})"
        );
        println!("combat {tag}: changed {changed:.4}, bright {bright_without} -> {bright_with}");
    }
}
