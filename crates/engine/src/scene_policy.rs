//! First-person scene policy (plan Phase 1): how the scene
//! build treats cutaways, unseen tiles and the player's own
//! tile. Both renderers apply it (raster parity fp-review
//! fix 3; before that only the RT build did, so FP raster
//! kept orbit cutaways and no unseen fill). Orbit is the pre-Phase-1 build, byte-identical; the
//! first-person policy is seated only when a frame carries an
//! FP camera (`CaptureArgs::fp`), with the player tile the
//! seating site declares (`CaptureArgs::fp_player_tile` — the
//! `--fp` tile in captures; the live loop passes the actual
//! player tile in Phase 3).
//!
//! The policy deliberately carries NO heading/pitch: turning
//! the head is a per-frame camera input and must never rebuild
//! the scene. It is part of the `RtSceneCache` key, so orbit
//! and FP scenes (and FP scenes at different player tiles)
//! cannot collide in the cache.
//!
//! FP rules (plan Phase 1, items 1-5):
//! 1. No cutting: `CutawayMode::All` level selection, and the
//!    conditional roof cut + wall cutaway are disabled. `All`
//!    against the snapshot's ±1 z window keeps exactly the
//!    window (below / player / above): the level filter only
//!    ever removes levels the map stores, and the window is
//!    all the map stores — verified in the unit tests below
//!    and by the interior captures (ceiling present).
//! 2. Unseen at the player's z: a `Hidden` tile becomes a
//!    plain unlit black volume of storey height, never its
//!    real terrain/furniture/entities (those are dropped by
//!    the visibility contract before the volume is stamped).
//! 3. Above/below: outside air above stays empty (sky is not
//!    blacked out); unseen ground below gets a black floor
//!    slab; roof slabs from `roof_result` (the slab at the
//!    base of the level above a seen tile) are kept even when
//!    the level above is itself `Hidden`. See `rt.rs` for the
//!    spike notes on what data distinguishes these; the
//!    raster twins live in `scene_prep`
//!    (`stamp_fp_unseen_raster`, `remove_own_tile_fine_raster`,
//!    `prune_beyond_fp_radius`, ceiling mask).
//! 4. Background: sky for upward rays crossing no `Hidden`
//!    tile, indoors or out; level/downward misses black
//!    (`frame::background_for` + `lighting::build_background_grid_fp`).
//! 5. The fine model on the player's own tile is omitted, so
//!    a bed/seat/stair the camera stands in does not fill the
//!    screen. (The player's own entity sprite is Phase 2.)

use crate::camera::FirstPersonCamera;

/// Phase 5 build bound (assistant default, Joey's to flip):
/// FP scene geometry is built only within this Chebyshev
/// radius (tiles) of the player tile. Measured 2026-12-29
/// (llvmpipe, city 144x144): unbounded FP build 8.5 s with
/// 1.01M fine leaves; the coarse unseen fill was only
/// 2,571 leaves — fine prop stamping over the whole map
/// dominates, so the bound covers prop/standing stamps,
/// unseen fill and the coarse/fine worlds alike. Beyond
/// the radius: no geometry, background rule applies
/// (sky up / black level-down); nothing unseen leaks —
/// distant seen geometry simply is not built, the same
/// contract as frustum prune. Orbit is unbounded.
pub const FP_BUILD_RADIUS_TILES: i32 = 48;

/// Whether tile (x, y) is inside the FP build bound.
pub fn within_fp_build_radius(player: [i32; 3], x: i32, y: i32) -> bool {
    (x - player[0]).abs() <= FP_BUILD_RADIUS_TILES
        && (y - player[1]).abs() <= FP_BUILD_RADIUS_TILES
}

/// Per-step timing instrumentation (fp-review fix 5):
/// `CDDA_VOXEL_FP_STEP_TIMING=1` logs one `[fp-step]` line
/// per FP scene rebuild — the cost a player-tile change
/// (one step) pays — from both renderers: RT cache rebuild
/// (`build_ms` + leaves/nodes) and raster scene preparation
/// (prepare ms + quads). Off by default; the check is one
/// env read per rebuild, never per frame on the cached RT
/// path. Joey's PC number is one live run with the env set
/// (exact command in the fp-review report); no smoothness
/// claim rides the VM/llvmpipe number.
pub fn fp_step_timing_enabled() -> bool {
    std::env::var("CDDA_VOXEL_FP_STEP_TIMING")
        .map(|v| v == "1")
        .unwrap_or(false)
}
use crate::cutaway::CutawayMode;

/// The scene-build policy for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScenePolicy {
    /// Orbit: the pre-Phase-1 build exactly (cutaway level
    /// selection from `cutaway_z`, conditional roof cut, wall
    /// cutaway, `Hidden` tiles produce no geometry).
    #[default]
    Orbit,
    /// First person at `player_tile` (game coords). The tile
    /// is a build input (own-tile omission, unseen fill and
    /// the above/below rules are judged at its z); heading
    /// and pitch are not, by design.
    FirstPerson { player_tile: [i32; 3] },
}

impl ScenePolicy {
    /// Derive the frame's policy from its seated FP camera.
    /// `explicit_tile` is the seating site's declared player
    /// tile (captures seat the `--fp` tile; Phase 3 live seats
    /// the actual player tile). Without one, the tile derives
    /// from the camera anchor (x east, z south in world space)
    /// and the Phase 0 cutaway seating (`cutaway_z` = player
    /// z + 1) — the gate/fixture shape.
    pub fn from_fp(
        fp: Option<FirstPersonCamera>,
        explicit_tile: Option<[i32; 3]>,
        cutaway_z: i32,
    ) -> Self {
        let Some(fp) = fp else {
            return ScenePolicy::Orbit;
        };
        let player_tile = explicit_tile.unwrap_or([
            fp.anchor.x.floor() as i32,
            (-fp.anchor.z).floor() as i32,
            cutaway_z - 1,
        ]);
        ScenePolicy::FirstPerson { player_tile }
    }

    pub fn is_first_person(&self) -> bool {
        matches!(self, ScenePolicy::FirstPerson { .. })
    }

    pub fn player_tile(&self) -> Option<[i32; 3]> {
        match self {
            ScenePolicy::Orbit => None,
            ScenePolicy::FirstPerson { player_tile } => Some(*player_tile),
        }
    }

    /// Level selection for the build. Orbit keeps the capture
    /// path's existing selection (`HideAbove(0)` at
    /// `cutaway_z` — the live loop seats `cutaway_z` at the
    /// cutaway top, captures at player z + 1 in FP / player z
    /// on connect). FP is `CutawayMode::All`: every stored
    /// level builds, so an explicit `--cutaway` cannot cut an
    /// FP frame (assistant default, Phase 1: no cutting in FP
    /// wins over the capture flag).
    pub fn visible_levels(&self, cutaway_z: i32) -> Vec<i32> {
        match self {
            ScenePolicy::Orbit => CutawayMode::HideAbove(0).visible_levels(cutaway_z),
            ScenePolicy::FirstPerson { player_tile } => {
                CutawayMode::All.visible_levels(player_tile[2])
            }
        }
    }

    /// Whether the conditional roof cut and the wall cutaway
    /// may remove geometry. FP: never (real roofs/walls are
    /// what occlude the eye-level camera).
    pub fn cuts_enabled(&self) -> bool {
        matches!(self, ScenePolicy::Orbit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cutaway::{GAME_Z_MAX, GAME_Z_MIN};
    use glam::Vec3;

    #[test]
    fn orbit_policy_is_the_legacy_selection() {
        let p = ScenePolicy::from_fp(None, Some([1, 2, 3]), 1);
        assert_eq!(p, ScenePolicy::Orbit);
        assert!(p.cuts_enabled());
        assert_eq!(p.player_tile(), None);
        // HideAbove(0) at cutaway_z, exactly as before Phase 1.
        assert_eq!(p.visible_levels(1).last(), Some(&1));
        assert_eq!(p.visible_levels(0).last(), Some(&0));
    }

    #[test]
    fn fp_policy_carries_tile_not_heading() {
        let north = FirstPersonCamera::new(Vec3::new(6.5, 1.0, -7.5), 0.0, 0.0);
        let turned = FirstPersonCamera::new(Vec3::new(6.5, 1.0, -7.5), 137.0, -42.0);
        // Explicit tile wins; heading/pitch never enter the
        // policy, so turning cannot change the cache key.
        let a = ScenePolicy::from_fp(Some(north), Some([6, 7, 0]), 1);
        let b = ScenePolicy::from_fp(Some(turned), Some([6, 7, 0]), 1);
        assert_eq!(a, b);
        assert_eq!(a.player_tile(), Some([6, 7, 0]));
        assert!(!a.cuts_enabled());
        // Derived tile: anchor floor + cutaway_z - 1.
        let derived = ScenePolicy::from_fp(Some(north), None, 1);
        assert_eq!(derived.player_tile(), Some([6, 7, 0]));
    }

    /// Item 1 verification: `All` against the ±1 window. The
    /// snapshot window stores player z - 1 ..= player z + 1;
    /// `All` selects every game level, so intersecting with
    /// the stored window keeps the whole window — the roof
    /// level above and the ground below both build, and no
    /// level the window does not store can appear.
    #[test]
    fn all_against_plus_minus_one_window_keeps_window() {
        for pz in [GAME_Z_MIN + 1, -1, 0, 1, GAME_Z_MAX - 1] {
            let p = ScenePolicy::FirstPerson {
                player_tile: [0, 0, pz],
            };
            let levels = p.visible_levels(pz + 1);
            assert_eq!(levels.first(), Some(&GAME_Z_MIN));
            assert_eq!(levels.last(), Some(&GAME_Z_MAX));
            let window: Vec<i32> = (pz - 1..=pz + 1)
                .filter(|z| levels.contains(z))
                .collect();
            assert_eq!(window, vec![pz - 1, pz, pz + 1], "pz {pz}");
        }
    }
}
