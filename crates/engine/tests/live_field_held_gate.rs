//! Live fields + held item gate (Joey, 2026-12-26: "Fix fire
//! visibility + held flashlight model").
//!
//! - A wire snapshot carrying `fd_fire` fields renders visible
//!   flame volumes in BOTH renderers (the showcase finding was
//!   spill-only: live fields never reached the fx pass), and
//!   `fx_fields = false` removes them (field removal at the
//!   frame level; delta removal is unit-gated in wire.rs).
//! - The wielded `flashlight_on` overlay resolves through the
//!   base-form entry in the real pack and its lens pixels glow
//!   only when the held glow is seated; off depicts dark.
//!
//! GPU halves are adapter-conditional in the established
//! pattern: NoAdapter prints a loud banner and skips.

use std::path::{Path, PathBuf};

use engine::capture::{run_capture, CaptureArgs, CaptureError, RendererKind};
use engine::wire::WireScene;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cdda_live_field_gate_{}_{}", std::process::id(), tag));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn def(id: u32, sid: &str, kind: proto::TileKind) -> proto::TileDefT {
    let mut d = proto::TileDefT::default();
    d.id = id;
    d.string_id = Some(sid.to_string());
    d.kind = kind;
    d
}

/// 12x12 floor, fire int3 at (6,6) + fire int1 at (4,6),
/// player at (6,8). All seen/LIT.
fn fire_wire() -> WireScene {
    let mut defs = proto::TileDefsT::default();
    defs.defs = Some(vec![
        def(1, "t_floor", proto::TileKind::Terrain),
        def(7, "fd_fire", proto::TileKind::Field),
    ]);
    let mut block = proto::SubmapBlockT::default();
    block.origin = Some(proto::Vec3iT { x: 0, y: 0, z: 0 });
    block.terrain = Some(vec![1; 144]);
    let field = |tile_index: u16, intensity: u8| {
        let mut f = proto::FieldOnTileT::default();
        f.tile_index = tile_index;
        f.type_ = 7;
        f.intensity = intensity;
        f
    };
    block.fields = Some(vec![field(6 * 12 + 6, 3), field(6 * 12 + 4, 1)]);
    block.seen = Some(vec![255u8; 144]);
    block.lit = Some(vec![proto::LitLevel::LIT; 144]);
    let mut player = proto::EntityT::default();
    player.id = 1;
    player.sprite_id = Some("player_male".into());
    player.pos = Some(proto::Vec3iT { x: 6, y: 8, z: 0 });
    let mut snap = proto::SnapshotT::default();
    snap.blocks = Some(vec![block]);
    snap.entities = Some(vec![player]);
    let scene = WireScene::from_wire(&defs, &snap, &engine::wire::palette_resolver(&defs), None);
    assert_eq!(scene.fields.len(), 2, "both live fields derive");
    scene
}

fn capture(args: &CaptureArgs) -> Option<image::RgbaImage> {
    match run_capture(args) {
        Ok(_) => Some(image::open(&args.out).unwrap().to_rgba8()),
        Err(CaptureError::NoAdapter) => {
            eprintln!("live_field_held_gate: SKIPPED — no wgpu adapter (not a pass)");
            None
        }
        Err(e) => panic!("capture failed: {e}"),
    }
}

fn warm_pixels(img: &image::RgbaImage) -> usize {
    img.pixels()
        .filter(|p| p.0[0] > 180 && p.0[1] > 60 && p.0[1] < 190 && p.0[2] < 110)
        .count()
}

#[test]
fn live_fire_volumes_render_both_renderers() {
    let dir = tmpdir("fire");
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let base = CaptureArgs {
            snapshot: "wire".into(),
            renderer,
            effects_defs: Some(fx::effect::demo_defs()),
            fx_post: false,
            size: (320, 180),
            camera_target: (5.5, 6.5),
            distance: 14.0,
            cutaway_z: 0,
            ..CaptureArgs::default()
        };
        let mut off = base.clone();
        off.wire = Some(fire_wire());
        off.fx_fields = false;
        off.out = dir.join(format!("off_{}.png", renderer.name()));
        let mut on = base;
        on.wire = Some(fire_wire());
        on.fx_fields = true;
        on.out = dir.join(format!("on_{}.png", renderer.name()));
        let (Some(off_img), Some(on_img)) = (capture(&off), capture(&on)) else {
            return;
        };
        let (w_off, w_on) = (warm_pixels(&off_img), warm_pixels(&on_img));
        assert!(
            w_on > w_off + 40,
            "{}: flame volume pixels on={w_on} off={w_off}",
            renderer.name()
        );
    }
}

#[test]
fn held_flashlight_depicts_and_lens_glows_only_when_on() {
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1");
    if !pack.join("sprites.json").exists() {
        eprintln!("live_field_held_gate: SKIPPED — no asset pack (not a pass)");
        return;
    }
    let atlas = billboard::atlas::SpriteAtlas::load(&pack).expect("pack atlas");
    // The active form depicts: exact overlay entry if the
    // pack carries one (live pack gained flashlight_on_wielded
    // after this gate was written), else the base-form fallback.
    assert!(matches!(
        atlas.resolve("overlay_male_wielded_flashlight_on"),
        Some("flashlight_on_wielded") | Some("flashlight_wielded")
    ));
    let overlays = vec!["overlay_male_wielded_flashlight_on".to_string()];
    let mut cache = billboard::composite::CompositeCache::new();
    let (off, missing) = cache.get_or_compose_with_glow(
        &atlas,
        "player_male",
        &overlays,
        billboard::composite::Facing::None,
        None,
    );
    assert!(missing.is_empty(), "wielded flashlight depicts: {missing:?}");
    let (on, _) = cache.get_or_compose_with_glow(
        &atlas,
        "player_male",
        &overlays,
        billboard::composite::Facing::None,
        Some([1.0, 0.95, 0.85]),
    );
    // On: some pixel is white-hot lens; off: none is.
    let hot = |img: &image::RgbaImage| {
        img.pixels()
            .filter(|p| p.0[3] > 127 && p.0[0] > 240 && p.0[1] > 230 && p.0[2] > 200)
            .count()
    };
    assert!(hot(&on.image) >= 1, "lens glows when on");
    assert_eq!(hot(&off.image), 0, "off flashlight depicts dark");
    // Empty hands: no overlay, no glow, different composite.
    let (empty, _) = cache.get_or_compose_with_glow(
        &atlas,
        "player_male",
        &[],
        billboard::composite::Facing::None,
        None,
    );
    assert_ne!(empty.image.as_raw(), off.image.as_raw());
}
