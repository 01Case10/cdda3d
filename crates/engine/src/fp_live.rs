//! First-person live controls (plan Phase 3): the pure
//! decisions the live window makes — camera-relative
//! direction mapping, pointer-lock desired state, mouse
//! look, and the one-tile glide. Everything here is a
//! pure function / fake-clock state machine so the gates
//! exercise the exact code the window runs (the
//! `live_key_action` precedent in `main.rs`); the winit
//! wiring in `main.rs` only applies these verdicts.
//!
//! Scope is plan Phase 3 exactly, NOT 3b: letter keys are
//! untouched (WASD scheme is 3b), only arrows + numpad
//! become camera-relative, and only in MapInput. The sim
//! reports UiInput for every non-Gameplay state
//! (`UiState::mode`: Gameplay = MapInput, everything else
//! = UiInput — LookAround and Targeting included), so in
//! look/targeting/menus the cursor keys stay raw and the
//! pointer is released: predictable by construction, and
//! pinned by the tests below.

use glam::Vec3;

use crate::camera::FP_PITCH_LIMIT_DEG;

/// Assistant default (Joey's call to flip): the FP toggle
/// key is F6. Verified free: CDDA 0.I-1's default
/// keybindings (`data/raw/keybindings.json`, every
/// context) bind F1/F2/F3/F5 only — F4/F6-F12 are the
/// unbound keys (the sim's F4 palette precedent,
/// `rules.rs` apply_key) — and neither the engine (Q yaw,
/// PgUp/PgDn cutaway, F4 palette via the sim) nor the sim
/// uses F6. Intercepted in MapInput only, like Q: in a
/// menu every key is the sim's.
pub const FP_TOGGLE_KEY_NAME: &str = "F6";

/// Assistant default: mouse-look sensitivity, degrees of
/// heading/pitch per pixel of raw mouse motion.
pub const FP_MOUSE_SENSITIVITY_DEG_PER_PX: f32 = 0.15;

/// Plan Phase 3 item 6: the glide duration after the sim
/// confirms a one-tile move.
pub const FP_GLIDE_MS: u64 = 120;

/// One of the eight compass directions a movement key can
/// name, in game-tile deltas (x east, y south). Index 0 =
/// north, clockwise — the heading convention (0 = north,
/// 90 = east).
pub const FP_DIRECTIONS: [(i32, i32); 8] = [
    (0, -1),  // N
    (1, -1),  // NE
    (1, 0),   // E
    (1, 1),   // SE
    (0, 1),   // S
    (-1, 1),  // SW
    (-1, 0),  // W
    (-1, -1), // NW
];

/// The octant a heading rounds to: nearest 45°, index into
/// [`FP_DIRECTIONS`]. Non-finite heading reads as north
/// (the camera's own sanitize posture).
pub fn heading_octant(heading_deg: f32) -> usize {
    if !heading_deg.is_finite() {
        return 0;
    }
    let octant = (heading_deg.rem_euclid(360.0) / 45.0).round() as i32;
    octant.rem_euclid(8) as usize
}

/// A direction key's position relative to the camera:
/// `forward`/`right` each in -1..=1, not both zero.
/// Arrows: Up = (1, 0), Down = (-1, 0), Left = (0, -1),
/// Right = (0, 1) — strafe, not turn (mouse turns).
/// Numpad: 8/2/4/6 as the arrows, 7/9/1/3 the diagonals.
/// Numpad 5 is not a direction (CDDA pause/wait): it is
/// never translated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelativeDir {
    pub forward: i32,
    pub right: i32,
}

impl RelativeDir {
    /// The octant offset from facing: forward = 0,
    /// forward-right = 7, right = 6, ... Screen-right is
    /// map-counterclockwise in this world mapping (grid
    /// east = +x, grid north = +z, y up is left-handed:
    /// facing north, screen-right is west), so rightward
    /// keys step DOWN the clockwise octant table. The
    /// clockwise form strafed screen-left (Joey PC
    /// acceptance 2026-12-29, same root as inverted look).
    fn octant_offset(self) -> usize {
        match (self.forward, self.right) {
            (1, 0) => 0,
            (1, 1) => 7,
            (0, 1) => 6,
            (-1, 1) => 5,
            (-1, 0) => 4,
            (-1, -1) => 3,
            (0, -1) => 2,
            (1, -1) => 1,
            _ => 0,
        }
    }
}

/// The absolute game-tile delta a relative direction key
/// means at `heading_deg` (nearest 45°).
pub fn camera_relative_delta(heading_deg: f32, rel: RelativeDir) -> (i32, i32) {
    let octant = (heading_octant(heading_deg) + rel.octant_offset()) % 8;
    FP_DIRECTIONS[octant]
}

/// The wire key code that names an absolute delta to the
/// sim: the numpad code for that compass point
/// (`KEY_KEYPAD_0 + digit`). The sim's gameplay direction
/// reader (`rules.rs` arrow_dir) and its direction-prompt
/// reader accept the numpad set for all eight directions,
/// diagonals included, exactly as CDDA's DEFAULTMODE
/// bindings do (KEYPAD_1..9); arrows alone cannot name a
/// diagonal. So a camera-relative arrow press forwards as
/// the numpad code of the absolute direction it means —
/// movement and open/close/examine direction prompts
/// (which stay in Gameplay/MapInput) both read it, which
/// is the point: "forward" opens the door in front of
/// you. LookAround/Targeting are UiInput and never see a
/// translated code.
pub fn direction_key_code(delta: (i32, i32)) -> i32 {
    // Numpad layout: 7 8 9 / 4 5 6 / 1 2 3 (y south down).
    let digit = match delta {
        (-1, 1) => 1,
        (0, 1) => 2,
        (1, 1) => 3,
        (-1, 0) => 4,
        (1, 0) => 6,
        (-1, -1) => 7,
        (0, -1) => 8,
        (1, -1) => 9,
        _ => 5,
    };
    ui_share::input::KEY_KEYPAD_0 + digit
}

/// Whether the pointer should be locked (grabbed +
/// hidden) right now — plan Phase 3 item 2. Locked only
/// while first person is on, the sim is in MapInput (no
/// menu / look / targeting), the window has focus, and
/// no HUD window drag (HUD editing) is in flight.
/// Every other state releases: menus, HUD edit, focus
/// loss, toggle-off. Pure, so the release state machine
/// is gate-tested transition by transition.
pub fn pointer_lock_desired(
    first_person_on: bool,
    map_input: bool,
    window_focused: bool,
    hud_editing: bool,
) -> bool {
    first_person_on && map_input && window_focused && !hud_editing
}

/// Apply one raw mouse-motion delta to heading/pitch.
/// Mouse-look sends nothing to the game: this is the
/// whole effect. Pitch clamps to the camera's ±80°;
/// heading wraps to [0, 360). Non-finite deltas are
/// ignored rather than poisoning the camera.
pub fn mouse_look(heading_deg: f32, pitch_deg: f32, dx_px: f64, dy_px: f64) -> (f32, f32) {
    if !dx_px.is_finite() || !dy_px.is_finite() {
        return (heading_deg, pitch_deg);
    }
    // Mouse right turns screen-right. Heading is map-clockwise
    // (0 north, 90 east) but the world mapping is left-handed
    // (grid east = +x, grid north = +z, y up), so facing north
    // (+z) screen-right is -x (west): turning right DECREASES
    // heading. Adding dx turned the view screen-left — Joey's
    // PC acceptance 2026-12-29 "look is inverted".
    let heading = (heading_deg - dx_px as f32 * FP_MOUSE_SENSITIVITY_DEG_PER_PX).rem_euclid(360.0);
    // Mouse up (dy negative) looks up.
    let pitch = (pitch_deg - dy_px as f32 * FP_MOUSE_SENSITIVITY_DEG_PER_PX)
        .clamp(-FP_PITCH_LIMIT_DEG, FP_PITCH_LIMIT_DEG);
    (heading, pitch)
}

/// How the FP camera anchor follows a confirmed player
/// tile change (plan Phase 3 item 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorFollow {
    /// No tile change (blocked move, wait, menu): the
    /// camera does not move.
    Stay,
    /// One tile (including diagonal), same z: glide over
    /// [`FP_GLIDE_MS`].
    Glide,
    /// Anything larger (teleport, stairs z change, first
    /// seating): snap.
    Snap,
}

pub fn anchor_follow(from_tile: Option<[i32; 3]>, to_tile: [i32; 3]) -> AnchorFollow {
    let Some(from) = from_tile else {
        return AnchorFollow::Snap;
    };
    let dx = to_tile[0] - from[0];
    let dy = to_tile[1] - from[1];
    let dz = to_tile[2] - from[2];
    if dx == 0 && dy == 0 && dz == 0 {
        AnchorFollow::Stay
    } else if dz == 0 && dx.abs() <= 1 && dy.abs() <= 1 {
        AnchorFollow::Glide
    } else {
        AnchorFollow::Snap
    }
}

/// The live FP camera state the window seats each frame:
/// heading/pitch (mouse-look), the confirmed player tile,
/// and the displayed anchor (gliding between tiles).
/// Time is injected (`now_ms`, the app clock) so the
/// glide is fake-clock testable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpLive {
    pub heading_deg: f32,
    pub pitch_deg: f32,
    /// The last sim-confirmed player tile.
    pub tile: Option<[i32; 3]>,
    /// The anchor the camera displays now (world space,
    /// billboard anchor: feet + base_lift + lift).
    anchor: Vec3,
    glide_from: Vec3,
    glide_to: Vec3,
    glide_start_ms: u64,
    gliding: bool,
}

impl Default for FpLive {
    fn default() -> Self {
        Self::new()
    }
}

impl FpLive {
    /// Assistant default: a fresh session faces north,
    /// level. Heading/pitch survive toggle off/on within
    /// the session (the state is kept, only seating
    /// stops).
    pub fn new() -> Self {
        FpLive {
            heading_deg: 0.0,
            pitch_deg: 0.0,
            tile: None,
            anchor: Vec3::ZERO,
            glide_from: Vec3::ZERO,
            glide_to: Vec3::ZERO,
            glide_start_ms: 0,
            gliding: false,
        }
    }

    /// Seat a sim-confirmed player tile + its billboard
    /// anchor. Only a confirmed move reaches here (the
    /// publish after the sim applied the turn), so a
    /// blocked move — same tile republished — is `Stay`
    /// and the camera does not move. A glide starts from
    /// the anchor displayed at `now_ms`, so chained steps
    /// never jump back.
    pub fn confirm_tile(&mut self, tile: [i32; 3], anchor: Vec3, now_ms: u64) -> AnchorFollow {
        let follow = anchor_follow(self.tile, tile);
        match follow {
            AnchorFollow::Stay => {
                // Same tile: keep the displayed anchor
                // (a lift change on the same tile, e.g.
                // sitting in a vehicle, reseats below).
                if !self.gliding {
                    self.anchor = anchor;
                }
            }
            AnchorFollow::Glide => {
                self.glide_from = self.anchor_at(now_ms);
                self.glide_to = anchor;
                self.glide_start_ms = now_ms;
                self.gliding = true;
            }
            AnchorFollow::Snap => {
                self.anchor = anchor;
                self.gliding = false;
            }
        }
        self.tile = Some(tile);
        follow
    }

    /// The displayed anchor at `now_ms`: linear over
    /// [`FP_GLIDE_MS`], exact endpoints.
    pub fn anchor_at(&self, now_ms: u64) -> Vec3 {
        if !self.gliding {
            return self.anchor;
        }
        let elapsed = now_ms.saturating_sub(self.glide_start_ms);
        if elapsed >= FP_GLIDE_MS {
            return self.glide_to;
        }
        let t = elapsed as f32 / FP_GLIDE_MS as f32;
        self.glide_from.lerp(self.glide_to, t)
    }

    pub fn is_gliding(&self, now_ms: u64) -> bool {
        self.gliding && now_ms.saturating_sub(self.glide_start_ms) < FP_GLIDE_MS
    }

    /// The camera for this frame, or `None` before the
    /// first confirmed tile (nothing to stand on yet).
    pub fn camera_at(&self, now_ms: u64) -> Option<crate::camera::FirstPersonCamera> {
        self.tile?;
        Some(crate::camera::FirstPersonCamera::new(
            self.anchor_at(now_ms),
            self.heading_deg,
            self.pitch_deg,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FWD: RelativeDir = RelativeDir { forward: 1, right: 0 };
    const BACK: RelativeDir = RelativeDir { forward: -1, right: 0 };
    const LEFT: RelativeDir = RelativeDir { forward: 0, right: -1 };
    const RIGHT: RelativeDir = RelativeDir { forward: 0, right: 1 };

    #[test]
    fn mapping_at_all_eight_headings() {
        // Forward at each octant heading is that compass
        // direction; back is opposite; strafe is ±90°.
        for (i, &dir) in FP_DIRECTIONS.iter().enumerate() {
            let heading = i as f32 * 45.0;
            assert_eq!(camera_relative_delta(heading, FWD), dir, "fwd {heading}");
            assert_eq!(
                camera_relative_delta(heading, BACK),
                FP_DIRECTIONS[(i + 4) % 8],
                "back {heading}"
            );
            // Screen-right is map-counterclockwise in this
            // world mapping (facing north, right is west).
            assert_eq!(
                camera_relative_delta(heading, RIGHT),
                FP_DIRECTIONS[(i + 6) % 8],
                "right {heading}"
            );
            assert_eq!(
                camera_relative_delta(heading, LEFT),
                FP_DIRECTIONS[(i + 2) % 8],
                "left {heading}"
            );
            // Numpad diagonals relative to facing.
            assert_eq!(
                camera_relative_delta(heading, RelativeDir { forward: 1, right: 1 }),
                FP_DIRECTIONS[(i + 7) % 8],
                "fwd-right {heading}"
            );
            assert_eq!(
                camera_relative_delta(heading, RelativeDir { forward: -1, right: -1 }),
                FP_DIRECTIONS[(i + 3) % 8],
                "back-left {heading}"
            );
        }
        // Nearest-45 rounding, wrap, and non-finite.
        assert_eq!(heading_octant(22.4), 0);
        assert_eq!(heading_octant(22.6), 1);
        assert_eq!(heading_octant(359.0), 0);
        assert_eq!(heading_octant(-45.0), 7);
        assert_eq!(heading_octant(f32::NAN), 0);
        // Facing east, forward is +x; the wire code is the
        // numpad code the sim reads as east.
        assert_eq!(camera_relative_delta(90.0, FWD), (1, 0));
        assert_eq!(
            direction_key_code((1, 0)),
            ui_share::input::KEY_KEYPAD_0 + 6
        );
        assert_eq!(
            direction_key_code((0, -1)),
            ui_share::input::KEY_KEYPAD_0 + 8
        );
        assert_eq!(
            direction_key_code((-1, -1)),
            ui_share::input::KEY_KEYPAD_0 + 7
        );
    }

    #[test]
    fn pointer_release_state_machine() {
        // Locked only in the one live-play state.
        assert!(pointer_lock_desired(true, true, true, false));
        // Toggle off releases.
        assert!(!pointer_lock_desired(false, true, true, false));
        // Menu / look / targeting (UiInput) releases.
        assert!(!pointer_lock_desired(true, false, true, false));
        // Focus loss releases.
        assert!(!pointer_lock_desired(true, true, false, false));
        // HUD editing releases.
        assert!(!pointer_lock_desired(true, true, true, true));
        // Orbit never locks, whatever else holds.
        for map in [true, false] {
            for focused in [true, false] {
                for hud in [true, false] {
                    assert!(!pointer_lock_desired(false, map, focused, hud));
                }
            }
        }
    }

    #[test]
    fn mouse_look_turns_and_clamps() {
        // Mouse right turns screen-right: heading is
        // map-clockwise in a left-handed world mapping, so
        // screen-right decreases heading (Joey PC 2026-12-29).
        let (h, p) = mouse_look(0.0, 0.0, 100.0, 0.0);
        assert!((h - 345.0).abs() < 1e-4, "100px right = -15deg: {h}");
        assert_eq!(p, 0.0);
        // Mouse up looks up; pitch clamps at the camera limit.
        let (_, p) = mouse_look(0.0, 0.0, 0.0, -100.0);
        assert!((p - 15.0).abs() < 1e-4);
        let (_, p) = mouse_look(0.0, 79.0, 0.0, -1000.0);
        assert_eq!(p, FP_PITCH_LIMIT_DEG);
        let (_, p) = mouse_look(0.0, -79.0, 0.0, 1000.0);
        assert_eq!(p, -FP_PITCH_LIMIT_DEG);
        // Heading wraps both ways.
        let (h, _) = mouse_look(350.0, 0.0, 100.0, 0.0);
        assert!((h - 335.0).abs() < 1e-4);
        let (h, _) = mouse_look(5.0, 0.0, -100.0, 0.0);
        assert!((h - 20.0).abs() < 1e-4);
        // Non-finite motion is ignored.
        assert_eq!(mouse_look(10.0, 5.0, f64::NAN, 0.0), (10.0, 5.0));
    }

    #[test]
    fn glide_snap_blocked_rules() {
        assert_eq!(anchor_follow(None, [5, 5, 0]), AnchorFollow::Snap);
        assert_eq!(anchor_follow(Some([5, 5, 0]), [5, 5, 0]), AnchorFollow::Stay);
        assert_eq!(anchor_follow(Some([5, 5, 0]), [6, 5, 0]), AnchorFollow::Glide);
        assert_eq!(anchor_follow(Some([5, 5, 0]), [6, 6, 0]), AnchorFollow::Glide);
        // Stairs: one tile but a z change snaps.
        assert_eq!(anchor_follow(Some([5, 5, 0]), [5, 5, 1]), AnchorFollow::Snap);
        assert_eq!(anchor_follow(Some([5, 5, 0]), [6, 5, 1]), AnchorFollow::Snap);
        // Teleport / blink snaps.
        assert_eq!(anchor_follow(Some([5, 5, 0]), [8, 5, 0]), AnchorFollow::Snap);

        let mut live = FpLive::new();
        assert!(live.camera_at(0).is_none(), "no tile, no camera");
        // First seating snaps to the anchor.
        assert_eq!(
            live.confirm_tile([5, 5, 0], Vec3::new(5.5, 1.0, -5.5), 1000),
            AnchorFollow::Snap
        );
        assert_eq!(live.anchor_at(1000), Vec3::new(5.5, 1.0, -5.5));
        // Blocked move: same tile republished, camera stays.
        assert_eq!(
            live.confirm_tile([5, 5, 0], Vec3::new(5.5, 1.0, -5.5), 2000),
            AnchorFollow::Stay
        );
        assert_eq!(live.anchor_at(2000), Vec3::new(5.5, 1.0, -5.5));
        assert!(!live.is_gliding(2000));
        // One-tile move glides over FP_GLIDE_MS, exact ends.
        assert_eq!(
            live.confirm_tile([6, 5, 0], Vec3::new(6.5, 1.0, -5.5), 3000),
            AnchorFollow::Glide
        );
        assert_eq!(live.anchor_at(3000), Vec3::new(5.5, 1.0, -5.5));
        assert_eq!(
            live.anchor_at(3000 + FP_GLIDE_MS / 2),
            Vec3::new(6.0, 1.0, -5.5)
        );
        assert_eq!(
            live.anchor_at(3000 + FP_GLIDE_MS),
            Vec3::new(6.5, 1.0, -5.5)
        );
        assert!(live.is_gliding(3000 + FP_GLIDE_MS - 1));
        assert!(!live.is_gliding(3000 + FP_GLIDE_MS));
        // A chained step mid-glide starts from the
        // displayed anchor, never jumps back.
        assert_eq!(
            live.confirm_tile([7, 5, 0], Vec3::new(7.5, 1.0, -5.5), 3000 + FP_GLIDE_MS / 2),
            AnchorFollow::Glide
        );
        assert_eq!(
            live.anchor_at(3000 + FP_GLIDE_MS / 2),
            Vec3::new(6.0, 1.0, -5.5)
        );
        // Stairs snap mid-glide.
        assert_eq!(
            live.confirm_tile([7, 5, 1], Vec3::new(7.5, 4.0, -5.5), 4000),
            AnchorFollow::Snap
        );
        assert_eq!(live.anchor_at(4000), Vec3::new(7.5, 4.0, -5.5));
        assert!(!live.is_gliding(4000));
    }
}
