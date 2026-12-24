//! Black-unseen slice 1 (Joey, 2026-12-24): policy
//! derivation/plumbing. Fixtures default ForceSky (D5);
//! Auto derives from the actual player tile + outside
//! verdict (wire) or the camera-target tile (fixture);
//! no outside[] data fails closed to black; the TAA flip
//! key changes on inside/outside flips only.

use engine::capture::CaptureArgs;
use engine::frame::{background_for, LightingScene};
use engine::wire::WireScene;
use lighting::{BackgroundMode, BackgroundPolicy};
use proto::{EntityT, SnapshotT, SubmapBlockT, Vec3iT};

fn fixture_args(target: (f32, f32)) -> CaptureArgs {
    let mut args = CaptureArgs::default();
    args.lighting = Some(LightingScene::fake_house_day(12.0, lighting::WeatherKind::Clear));
    args.camera_target = target;
    args
}

#[test]
fn fixture_default_is_force_sky() {
    let args = fixture_args((6.0, 6.0));
    assert_eq!(args.background.mode, BackgroundMode::ForceSky);
    let (policy, grid) = background_for(&args);
    assert!(policy.can_show_sky());
    assert_eq!(grid.size, [0, 0, 0], "ForceSky builds no grid");
}

#[test]
fn fixture_auto_inside_is_black() {
    let mut args = fixture_args((6.5, 6.5));
    args.background.mode = BackgroundMode::Auto;
    let (policy, grid) = background_for(&args);
    assert_eq!(policy.player_tile, Some([6, 6, 0]));
    assert!(!policy.player_outside, "house centre is indoors");
    assert!(!policy.can_show_sky());
    assert_eq!(grid.size, [0, 0, 0], "inside needs no walk grid");
}

#[test]
fn fixture_auto_outside_builds_grid() {
    let mut args = fixture_args((0.5, 6.5));
    args.background.mode = BackgroundMode::Auto;
    let (policy, grid) = background_for(&args);
    assert_eq!(policy.player_tile, Some([0, 6, 0]));
    assert!(policy.player_outside, "perimeter ring is sky-exposed");
    assert!(policy.can_show_sky());
    assert_eq!(grid.size, [12, 12, 2], "grid clipped to cutaway top z=1");
}

#[test]
fn force_black_never_shows_sky() {
    let mut args = fixture_args((0.5, 6.5));
    args.background.mode = BackgroundMode::ForceBlack;
    let (policy, _) = background_for(&args);
    assert!(!policy.can_show_sky());
}

#[test]
fn flip_key_changes_on_inside_outside_only() {
    let inside = BackgroundPolicy::auto([6, 6, 0], false);
    let outside = BackgroundPolicy::auto([0, 6, 0], true);
    let outside_moved = BackgroundPolicy::auto([1, 6, 0], true);
    assert_ne!(inside.flip_key(), outside.flip_key());
    assert_eq!(outside.flip_key(), outside_moved.flip_key());
}

fn wire_scene(outside: Option<Vec<bool>>, player: [i32; 3]) -> WireScene {
    let mut block = SubmapBlockT::default();
    block.origin = Some(Vec3iT { x: 0, y: 0, z: 0 });
    block.seen = Some(vec![255u8; 144]);
    block.lit = Some(vec![proto::LitLevel::BRIGHT; 144]);
    block.outside = outside;
    let mut player_e = EntityT::default();
    player_e.id = 1;
    player_e.sprite_id = Some("player_male".into());
    player_e.pos = Some(Vec3iT {
        x: player[0],
        y: player[1],
        z: player[2],
    });
    let mut snap = SnapshotT::default();
    snap.blocks = Some(vec![block]);
    snap.entities = Some(vec![player_e]);
    let map = mesher::chunk::ChunkMap::new(mesher::scale::WorldScale::default());
    let scene = WireScene::from_map(map, &snap);
    let grid = lighting::proto_adapter::grid_from_snapshot(&snap);
    let lighting = LightingScene::from_grid(grid, lighting::Environment::new(12.0, lighting::WeatherKind::Clear), 0);
    scene.with_companions(None, Some(lighting))
}

#[test]
fn wire_auto_uses_player_tile_verdict() {
    let mut outside = vec![false; 144];
    outside[6 * 12 + 6] = true;
    let scene = wire_scene(Some(outside), [6, 6, 0]);
    let policy = scene.background_policy();
    assert_eq!(policy.mode, BackgroundMode::Auto);
    assert_eq!(policy.player_tile, Some([6, 6, 0]));
    assert!(policy.player_outside);

    let scene = wire_scene(Some(vec![false; 144]), [6, 6, 0]);
    assert!(!scene.background_policy().player_outside);
}

#[test]
fn wire_no_outside_data_fails_closed() {
    let scene = wire_scene(None, [6, 6, 0]);
    assert!(!scene.outside_present);
    let policy = scene.background_policy();
    assert_eq!(policy.player_tile, Some([6, 6, 0]));
    assert!(!policy.player_outside, "no outside[] => black");
    assert!(!policy.can_show_sky());
}
