//! First-person frame policy (plan Phase 2): the sprite and
//! effects decisions that differ at eye level. Every decision
//! here is a pure function of the camera mode plus the seated
//! frame fields, so orbit frames are byte-identical to the
//! pre-Phase-2 frame and each rule is unit-testable without a
//! device. `render_frame` stays pure in `CaptureArgs`: the
//! seating sites declare what only they know (whether the AO
//! mode came from an explicit env/CLI override), and this
//! module decides.
//!
//! Phase 2 rules (plan items 1, 2, 4, 5):
//! 1. The player's own entity (and therefore its blob shadow,
//!    which `billboard::scene::build_frame` derives from the
//!    kept entity set) is removed from the billboard draw list
//!    in FP. The player is marked the same way everywhere the
//!    engine already looks for it: sprite id `player_male` /
//!    `player_female` (wire avatar and fixture alike; the
//!    fixture crowd carries no player). In `--fp` captures the
//!    camera is free, so the sprite is gone even when the
//!    camera is not on the player tile — the plan's own-body
//!    rule, applied to the mode, not to the tile.
//! 2. Creature tint is multiplied by the tile's lit factor
//!    in FP only. Orbit keeps the always-white tint (plan:
//!    orbit unchanged), so this is deliberately not a
//!    billboard-crate change: the tint is seated on the built
//!    instances in `frame::draw_billboards`, FP branch only.
//!    The hit-flash alpha (`tint[3]`) is preserved untouched.
//! 3. Front-only cylindrical cards stay (no code; confirmed
//!    in `billboard::instance::billboard_axes` + the sprite
//!    vertex shader, which rotate about Y only).
//! 4. DoF / tilt-shift (the one `dof` flag in the HD-2D post
//!    stack) and volumetric fog are forced off in FP; the
//!    soft-particle fade is re-seated to a fixed eye-level
//!    working distance instead of the orbit distance.
//! 5. GTAO becomes RTAO in FP (the depth-only horizon pass is
//!    calibrated for the orbit view; RTAO is view-independent).
//!    `Base` stays `Base` — the plan replaces GTAO, it does
//!    not turn AO on for a user who turned it off. An explicit
//!    env/CLI AO override still wins over the FP rule
//!    (assistant default: `CDDA_VOXEL_AO` / legacy
//!    `CDDA_VOXEL_RTAO` / `--ao` are deliberate per-run
//!    choices, above both the Options row and this policy;
//!    the Options-row value is what FP overrides).
//! 6. Held-item viewmodel (fp-review fix 4): see
//!    `crate::viewmodel` — wielded overlay sprite,
//!    bottom-right UI-icon seating (centred seating
//!    rejected by Joey 2026-12-30 pending redrawn FP
//!    sprites), drawn in `composite_post_ui` after
//!    post+TAA, before HDR/UI.

use billboard::instance::{BillboardInstance, FakeEntity};

use crate::camera::CameraMode;
use crate::fog::FogMode;
use crate::video::AoMode;

/// Assistant default: the fixed working distance (world
/// units) the FP soft-particle fade band is computed at.
/// Orbit seats the band at the orbit distance (~28 units,
/// a hairline in projected depth); the FP camera's declared
/// distance is the 1-unit look-ahead, which would make the
/// band metres wide and wash every field volume near the
/// face. 3 units is the adjacent-creature / doorway range
/// where soft fade matters at eye level. Joey's to flip.
pub const FP_SOFT_FADE_DISTANCE: f32 = 3.0;
/// The soft-particle world band both modes share (the
/// pre-Phase-2 literal at both `frame.rs` call sites).
pub const SOFT_FADE_WORLD_BAND: f32 = 0.35;

/// Whether this billboard entity is the player's own body.
/// The marker is the sprite id, exactly as `wire`,
/// `client` and `main` already identify the avatar; there
/// is no flags bit for it on the wire or in fixtures.
pub fn is_own_entity(e: &FakeEntity) -> bool {
    matches!(e.sprite_id.as_str(), "player_male" | "player_female")
}

/// Phase 2 item 1: drop the player's own entity from the
/// draw list in FP. Filtering before `build_frame` removes
/// its blob shadow too (shadows derive from the kept set).
/// Orbit keeps the player sprite, unchanged.
pub fn retain_drawn_entities(entities: &mut Vec<FakeEntity>, first_person: bool) {
    if first_person {
        entities.retain(|e| !is_own_entity(e));
    }
}

/// Phase 2 item 2: the RGB multiplier a creature on `tile`
/// takes in FP — the tile's lit factor: the lighting
/// crate's per-level intensity band (`base_intensity`, the
/// same factor terrain presentation multiplies by) times
/// the tile's light tint. A `BRIGHT`, fully-seen tile is
/// ~white; a `DARK` tile is 0.06–0.14, so the creature
/// stops glowing in a dark room. `BLANK` (never seen) is
/// black, matching the never-reveal rule; `MEMORIZED`
/// takes its raw 0.30 band (the desaturation half of the
/// memorized presentation mixes channels and cannot ride
/// a tint; creatures on memorized-only tiles are already
/// culled by the wire seen filter, so this is the fixture
/// path only).
pub fn creature_tint(tile: lighting::TileLight) -> [f32; 3] {
    let intensity = lighting::base_intensity(tile.lit, tile.seen);
    [
        intensity * tile.tint[0],
        intensity * tile.tint[1],
        intensity * tile.tint[2],
    ]
}

/// Seat [`creature_tint`] on built instances from the light
/// grid (game tile coordinates, the grid's own indexing).
/// `tint[3]` (hit flash) is preserved. An entity outside
/// the grid's extent keeps the white tint: absence of light
/// data fails open, the same posture as the wire seen cull
/// — a black creature would be a worse lie than a bright
/// one. Item piles and decorations are not creatures and
/// are not tinted (plan item 2 scope; named remainder).
pub fn apply_creature_tint(
    instances: &mut [BillboardInstance],
    entities: &[FakeEntity],
    grid: &lighting::LightGrid,
) {
    for inst in instances.iter_mut() {
        let Some(e) = entities.iter().find(|e| e.id == inst.entity_id) else {
            continue;
        };
        if !grid.in_bounds(e.pos[0], e.pos[1], e.pos[2]) {
            continue;
        }
        let tint = creature_tint(grid.get(e.pos[0], e.pos[1], e.pos[2]));
        inst.tint[0] *= tint[0];
        inst.tint[1] *= tint[1];
        inst.tint[2] *= tint[2];
    }
}

/// Phase 2 item 5: the AO mode a frame actually renders
/// with. FP replaces GTAO with RTAO unless the seated mode
/// came from an explicit env/CLI override (`ao_env_override`,
/// seated by whoever resolved `CDDA_VOXEL_AO` > legacy
/// `CDDA_VOXEL_RTAO` > Options row / `--ao`). Orbit, `Base`
/// and `RayTraced` pass through unchanged.
pub fn effective_ao_mode(first_person: bool, seated: AoMode, ao_env_override: bool) -> AoMode {
    if first_person && seated == AoMode::Gtao && !ao_env_override {
        AoMode::RayTraced
    } else {
        seated
    }
}

/// Phase 2 item 4: volumetric fog never runs in FP (its
/// volume is calibrated for the orbit view). Forced, like
/// the Phase 1 `--cutaway` / `--background` FP overrides:
/// an explicit `--fog` / `CDDA_VOXEL_FOG` is ignored in FP
/// captures rather than half-applied.
pub fn fog_enabled(first_person: bool, mode: FogMode) -> bool {
    !first_person && mode != FogMode::Off
}

/// Phase 2 item 4: the HD-2D post configuration a frame
/// runs. FP forces the tilt-shift DoF flag off (its focal
/// band seats at the orbit distance); bloom, grade and
/// chromatic stay as seated. Orbit is the pre-Phase-2
/// default config, unchanged.
pub fn post_config(first_person: bool) -> fx::post::PostConfig {
    let mut cfg = fx::post::PostConfig::default();
    if first_person {
        cfg.dof = false;
    }
    cfg
}

/// Phase 2 item 4: the soft-particle fade band (projected
/// depth units) for this camera. Orbit: the pre-Phase-2
/// computation at the orbit distance, byte-identical. FP:
/// the same world band at the fixed eye-level working
/// distance ([`FP_SOFT_FADE_DISTANCE`], assistant default),
/// not at the FP camera's 1-unit look-ahead.
pub fn soft_fade(camera: &CameraMode) -> f32 {
    let distance = if camera.is_first_person() {
        FP_SOFT_FADE_DISTANCE
    } else {
        camera.distance()
    };
    fx::passes::soft_fade_z(distance, SOFT_FADE_WORLD_BAND)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{FirstPersonCamera, OrbitCamera};
    use glam::Vec3;

    fn entity(id: u64, sprite: &str, pos: [i32; 3]) -> FakeEntity {
        FakeEntity::creature(id, sprite, pos)
    }

    #[test]
    fn own_entity_filtered_in_fp_kept_in_orbit() {
        let scene = || {
            vec![
                entity(1, "player_male", [5, 5, 0]),
                entity(2, "mon_zombie", [6, 5, 0]),
                entity(3, "player_female", [7, 5, 0]),
            ]
        };
        let mut fp = scene();
        retain_drawn_entities(&mut fp, true);
        assert_eq!(fp.len(), 1, "both player markers removed in FP");
        assert_eq!(fp[0].sprite_id, "mon_zombie");
        let mut orbit = scene();
        retain_drawn_entities(&mut orbit, false);
        assert_eq!(orbit.len(), 3, "orbit keeps the player sprite");
    }

    #[test]
    fn tint_follows_lit_level() {
        let bright = creature_tint(lighting::TileLight::new(proto::LitLevel::BRIGHT, 255));
        assert!(
            bright.iter().all(|c| *c > 0.95),
            "bright tile ~white: {bright:?}"
        );
        let lit = creature_tint(lighting::TileLight::new(proto::LitLevel::LIT, 255));
        let dark = creature_tint(lighting::TileLight::new(proto::LitLevel::DARK, 255));
        assert!(dark[0] < lit[0] && lit[0] < bright[0], "monotonic in lit level");
        assert!(dark[0] <= 0.14, "dark tile dim, no glow: {dark:?}");
        let blank = creature_tint(lighting::TileLight::BLANK);
        assert_eq!(blank, [0.0, 0.0, 0.0], "unseen tile black");
        // Coloured light rides the tint channels.
        let warm = creature_tint(
            lighting::TileLight::new(proto::LitLevel::BRIGHT, 255).with_tint([1.0, 0.6, 0.2]),
        );
        assert!((warm[1] - 0.6).abs() < 1e-6 && (warm[2] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn apply_tint_preserves_flash_and_fails_open_outside_grid() {
        let mut grid = lighting::LightGrid::filled(
            [0, 0, 0],
            [12, 12, 1],
            lighting::TileLight::new(proto::LitLevel::DARK, 255),
        );
        grid.set(
            6,
            5,
            0,
            lighting::TileLight::new(proto::LitLevel::BRIGHT, 255),
        );
        let entities = vec![
            entity(1, "mon_zombie", [5, 5, 0]), // dark tile
            entity(2, "mon_zombie", [6, 5, 0]), // bright tile
            entity(3, "mon_zombie", [40, 5, 0]), // outside grid
        ];
        let inst = |id: u64, flash: f32| BillboardInstance {
            entity_id: id,
            anchor: Vec3::ZERO,
            center_offset: 0.0,
            bottom: 0.0,
            size: glam::Vec2::ONE,
            uv_rect: [0.0; 4],
            tint: [1.0, 1.0, 1.0, flash],
            mirrored: false,
            depth: 1.0,
        };
        let mut instances = vec![inst(1, 0.7), inst(2, 0.0), inst(3, 0.25)];
        apply_creature_tint(&mut instances, &entities, &grid);
        assert!(instances[0].tint[0] <= 0.14, "dark: {:?}", instances[0].tint);
        assert_eq!(instances[0].tint[3], 0.7, "hit flash preserved");
        assert!(instances[1].tint[0] > 0.95, "bright: {:?}", instances[1].tint);
        assert_eq!(instances[2].tint, [1.0, 1.0, 1.0, 0.25], "outside grid: white");
    }

    #[test]
    fn fp_effects_decisions() {
        // AO: GTAO -> RTAO in FP; env override wins; Base
        // and orbit untouched.
        assert_eq!(effective_ao_mode(true, AoMode::Gtao, false), AoMode::RayTraced);
        assert_eq!(effective_ao_mode(true, AoMode::Gtao, true), AoMode::Gtao);
        assert_eq!(effective_ao_mode(true, AoMode::Base, false), AoMode::Base);
        assert_eq!(effective_ao_mode(true, AoMode::RayTraced, false), AoMode::RayTraced);
        assert_eq!(effective_ao_mode(false, AoMode::Gtao, false), AoMode::Gtao);
        // Fog forced off in FP only.
        assert!(!fog_enabled(true, FogMode::WorldGrid));
        assert!(fog_enabled(false, FogMode::WorldGrid));
        assert!(!fog_enabled(false, FogMode::Off));
        // DoF/tilt-shift off in FP; the rest of post stays.
        let fp_post = post_config(true);
        assert!(!fp_post.dof && fp_post.bloom && fp_post.grade && fp_post.chromatic);
        assert_eq!(post_config(false), fx::post::PostConfig::default());
        // Soft fade: FP fixed eye-level value, orbit the
        // pre-Phase-2 orbit-distance computation.
        let fp_cam = CameraMode::FirstPerson(FirstPersonCamera::new(Vec3::ZERO, 0.0, 0.0));
        assert_eq!(
            soft_fade(&fp_cam),
            fx::passes::soft_fade_z(FP_SOFT_FADE_DISTANCE, SOFT_FADE_WORLD_BAND)
        );
        let orbit_cam = CameraMode::Orbit(OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0)));
        assert_eq!(
            soft_fade(&orbit_cam),
            fx::passes::soft_fade_z(orbit_cam.distance(), SOFT_FADE_WORLD_BAND)
        );
        assert_ne!(soft_fade(&fp_cam), fx::passes::soft_fade_z(1.0, SOFT_FADE_WORLD_BAND));
    }

}
