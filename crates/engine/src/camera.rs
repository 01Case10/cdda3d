//! Orbit/follow camera (gate test 2.7) and the first-person
//! camera (first-person plan, Phase 0).
//!
//! World space is the mesher's Y-up space: grid `(x east, y south, z up)`
//! maps to world `(x, z, -y)`. The orbit camera orbits its follow target
//! (the player position) at a clamped pitch and zoom distance. The
//! first-person camera sits at the player's billboard anchor plus
//! [`FP_EYE_HEIGHT`] and looks along a heading/pitch pair that is
//! deliberately separate from orbit yaw/pitch: heading 0 is north and
//! increases clockwise (90 = east), pitch 0 is level and positive looks
//! up. Both modes produce the one shared [`EyeTarget`] every consumer
//! (RT cameras, overlays, billboards, background, TAA) reads, so the
//! two modes cannot frame the same frame differently.

use glam::{Mat4, Vec3};

pub const PITCH_MIN_DEG: f32 = 20.0;
pub const PITCH_MAX_DEG: f32 = 85.0;
pub const DIST_MIN: f32 = 2.0;
pub const DIST_MAX: f32 = 160.0;
pub const DEFAULT_PITCH_DEG: f32 = 45.0;
pub const DEFAULT_DISTANCE: f32 = 28.0;

/// The shared projection contract (hardcoded in several passes
/// before Phase 0 named it here): 60° vertical FOV, near 0.1,
/// far 600, in both camera modes.
pub const FOV_Y_DEG: f32 = 60.0;
pub const NEAR_PLANE: f32 = 0.1;
pub const FAR_PLANE: f32 = 600.0;

/// First-person eye height above the player's billboard anchor
/// (the anchor already carries `base_lift` + the entity `lift`,
/// so this follows z-level, floor slab and vehicle seat). A
/// storey is 3 units with a 1-unit floor slab, so the eye sits
/// 0.65 below the ceiling slab's underside.
pub const FP_EYE_HEIGHT: f32 = 1.35;
/// First-person pitch clamp, degrees either side of level;
/// ±80° stays clear of the `look_at` up-vector degeneracy.
pub const FP_PITCH_LIMIT_DEG: f32 = 80.0;

/// The one eye/target pair a frame is rendered from, whichever
/// camera mode produced it. `distance` is the eye-to-target
/// distance the mode declares (orbit: the clamped zoom; FP: the
/// 1-unit look-ahead), carried explicitly so consumers that
/// scale by working distance (soft-particle fade) read the
/// mode's own number rather than re-deriving it from the
/// eye/target floats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeTarget {
    pub eye: Vec3,
    pub target: Vec3,
    pub distance: f32,
}

impl EyeTarget {
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye, self.target, Vec3::Y)
    }

    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        Mat4::perspective_rh(FOV_Y_DEG.to_radians(), aspect, NEAR_PLANE, FAR_PLANE)
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// Unit forward (eye -> target); zero only for a degenerate
    /// hand-built pair, never for either camera mode.
    pub fn forward(&self) -> Vec3 {
        (self.target - self.eye).normalize_or_zero()
    }
}

/// First-person camera (Phase 0): an anchor (the player's
/// billboard anchor in world space, `base_lift` + `lift`
/// already applied by whoever seats it) plus heading/pitch in
/// degrees. Heading 0 = north, clockwise; pitch positive up,
/// clamped to ±[`FP_PITCH_LIMIT_DEG`]. Live controls are a
/// later phase; Phase 0 seats this from the `--fp` capture flag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FirstPersonCamera {
    /// Billboard anchor (feet) in world space.
    pub anchor: Vec3,
    /// Heading in degrees, normalized to [0, 360) on use.
    pub heading_deg: f32,
    /// Pitch in degrees, clamped to ±80 on use.
    pub pitch_deg: f32,
}

impl FirstPersonCamera {
    pub fn new(anchor: Vec3, heading_deg: f32, pitch_deg: f32) -> Self {
        Self {
            anchor,
            heading_deg,
            pitch_deg,
        }
    }

    /// Heading/pitch with the mode's limits applied (finite
    /// guards match the orbit camera's: non-finite input falls
    /// back rather than poisoning the frame).
    pub fn clamped_angles(&self) -> (f32, f32) {
        (
            sanitize(self.heading_deg, 0.0).rem_euclid(360.0),
            sanitize(self.pitch_deg, 0.0).clamp(-FP_PITCH_LIMIT_DEG, FP_PITCH_LIMIT_DEG),
        )
    }

    /// World-space forward for heading `h` / pitch `p`:
    /// `(sin h * cos p, sin p, cos h * cos p)`. North is +z in
    /// world space (grid y south maps to world -z), east is +x,
    /// so heading 0 faces +z and heading 90 faces +x.
    pub fn forward(&self) -> Vec3 {
        let (heading, pitch) = self.clamped_angles();
        let h = heading.to_radians();
        let p = pitch.to_radians();
        Vec3::new(h.sin() * p.cos(), p.sin(), h.cos() * p.cos())
    }

    pub fn eye(&self) -> Vec3 {
        let anchor = if self.anchor.is_finite() {
            self.anchor
        } else {
            Vec3::ZERO
        };
        anchor + Vec3::Y * FP_EYE_HEIGHT
    }

    pub fn eye_target(&self) -> EyeTarget {
        let eye = self.eye();
        EyeTarget {
            eye,
            target: eye + self.forward(),
            distance: 1.0,
        }
    }
}

/// The `--fp x,y,z,heading,pitch` capture flag's parsed form
/// (Phase 0): tile coords (x east, y south — used directly,
/// so a tile centre is `n.5`, matching `--camera`), game
/// z-level, and heading/pitch in DEGREES (the existing capture
/// flags' convention: `--camera x,y,yaw,pitch`, `--yaw deg`).
/// Kept unresolved because the anchor's world Y depends on the
/// scene's billboard `base_lift` (fixture slab lift vs the wire
/// window offset), which only the seating site knows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpCapture {
    pub x: f32,
    pub y: f32,
    pub z: i32,
    pub heading_deg: f32,
    pub pitch_deg: f32,
}

impl FpCapture {
    /// Parse `x,y,z,heading,pitch`; every component must be
    /// present and finite (z an integer level).
    pub fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split(',').map(str::trim).collect();
        if parts.len() != 5 {
            return None;
        }
        let x: f32 = parts[0].parse().ok()?;
        let y: f32 = parts[1].parse().ok()?;
        let z: i32 = parts[2].parse().ok()?;
        let heading_deg: f32 = parts[3].parse().ok()?;
        let pitch_deg: f32 = parts[4].parse().ok()?;
        if !x.is_finite() || !y.is_finite() || !heading_deg.is_finite() || !pitch_deg.is_finite() {
            return None;
        }
        Some(Self {
            x,
            y,
            z,
            heading_deg,
            pitch_deg,
        })
    }

    /// Resolve to a camera for a scene whose billboard anchors
    /// lift by `base_lift`: the anchor is the billboard anchor
    /// of tile (x, y, z) — `tile_feet` is `(x, z * 3, -y)` for
    /// a centre-seated x/y, plus `base_lift` (and the entity
    /// `lift`, which a capture flag cannot know; live seating
    /// in a later phase adds the player's own).
    /// The game tile this capture stands on (Phase 1: the
    /// scene policy's player tile for captures).
    pub fn player_tile(&self) -> [i32; 3] {
        [self.x.floor() as i32, self.y.floor() as i32, self.z]
    }

    pub fn camera(&self, base_lift: f32) -> FirstPersonCamera {
        FirstPersonCamera::new(
            Vec3::new(self.x, self.z as f32 * 3.0 + base_lift, -self.y),
            self.heading_deg,
            self.pitch_deg,
        )
    }
}

/// Which camera a frame renders from. `Orbit` is the existing
/// follow camera, unchanged; `FirstPerson` is Phase 0's
/// eye-level camera. Both produce the shared [`EyeTarget`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraMode {
    Orbit(OrbitCamera),
    FirstPerson(FirstPersonCamera),
}

impl CameraMode {
    pub fn eye_target(&self) -> EyeTarget {
        match self {
            CameraMode::Orbit(cam) => cam.eye_target(),
            CameraMode::FirstPerson(cam) => cam.eye_target(),
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.eye_target().eye
    }

    /// The mode's declared eye-to-target distance (orbit zoom;
    /// FP look-ahead), for distance-scaled consumers.
    pub fn distance(&self) -> f32 {
        self.eye_target().distance
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.eye_target().view_projection(aspect)
    }

    pub fn is_first_person(&self) -> bool {
        matches!(self, CameraMode::FirstPerson(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    /// Follow target in world space (player position).
    pub target: Vec3,
    /// Orbit yaw in degrees, normalized to [0, 360).
    pub yaw_deg: f32,
    /// Orbit pitch (elevation) in degrees, clamped to [20, 85].
    pub pitch_deg: f32,
    /// Distance from target, clamped to [2, 160].
    pub distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw_deg: 0.0,
            pitch_deg: DEFAULT_PITCH_DEG,
            distance: DEFAULT_DISTANCE,
        }
    }
}

fn sanitize(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

impl OrbitCamera {
    pub fn new(target: Vec3) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    /// Apply orbit input (degrees / distance units), then re-clamp.
    /// Non-finite input is ignored rather than poisoning the camera.
    pub fn orbit(&mut self, yaw_delta_deg: f32, pitch_delta_deg: f32, zoom_delta: f32) {
        if yaw_delta_deg.is_finite() {
            self.yaw_deg += yaw_delta_deg;
        }
        if pitch_delta_deg.is_finite() {
            self.pitch_deg += pitch_delta_deg;
        }
        if zoom_delta.is_finite() {
            self.distance += zoom_delta;
        }
        self.clamp();
    }

    /// Move the follow target (player moved / target dragged).
    pub fn follow(&mut self, target: Vec3) {
        if target.is_finite() {
            self.target = target;
        }
    }

    /// Camera-relative ground-plane axes in world space,
    /// derived from the same yaw the eye uses (`eye()` puts
    /// the eye at target + (sin yaw, ·, cos yaw) * distance,
    /// so the camera faces the opposite horizontal
    /// direction): right = (cos yaw, 0, -sin yaw), forward =
    /// (-sin yaw, 0, -cos yaw).
    pub fn ground_axes(&self) -> (Vec3, Vec3) {
        let yaw = self.sanitized().yaw_deg.to_radians();
        (
            Vec3::new(yaw.cos(), 0.0, -yaw.sin()),
            Vec3::new(-yaw.sin(), 0.0, -yaw.cos()),
        )
    }

    /// World-space target delta for a pan step, with the
    /// same per-component finite guards as `pan()` — the
    /// App keeps this delta as its pan offset, so the
    /// follow step can re-apply it after the player moves
    /// without the offset drifting from the camera target.
    pub fn pan_delta(&self, right_delta: f32, forward_delta: f32) -> Vec3 {
        let (right, forward) = self.ground_axes();
        let mut delta = Vec3::ZERO;
        if right_delta.is_finite() {
            delta += right * right_delta;
        }
        if forward_delta.is_finite() {
            delta += forward * forward_delta;
        }
        delta
    }

    /// Pan the follow target along the camera-relative
    /// ground-plane axes (mouse-camera lane: middle-drag
    /// pan): `right_delta` moves the target along the
    /// camera's right vector, `forward_delta` along the
    /// ground direction the camera faces. Both are world
    /// units; each non-finite component is ignored and the
    /// target is re-clamped, like orbit()/follow().
    pub fn pan(&mut self, right_delta: f32, forward_delta: f32) {
        self.target += self.pan_delta(right_delta, forward_delta);
        self.clamp();
    }

    /// World units per screen pixel at the target plane: the
    /// vertical FOV is 60° (`projection_matrix`), so the
    /// visible world height at `distance` is
    /// 2 * distance * tan(30°); one pixel is that divided by
    /// the window height. Non-positive or non-finite height
    /// (no window yet) pans nothing.
    pub fn pan_world_per_pixel(distance: f32, window_height_px: f32) -> f32 {
        if !distance.is_finite()
            || !window_height_px.is_finite()
            || window_height_px <= 0.0
        {
            return 0.0;
        }
        2.0 * distance.max(0.0) * 30f32.to_radians().tan() / window_height_px
    }

    /// Enforce all limits and finiteness. Idempotent; called after any
    /// mutation, and the matrix builders call it defensively via
    /// `sanitized()`.
    pub fn clamp(&mut self) {
        self.yaw_deg = sanitize(self.yaw_deg, 0.0).rem_euclid(360.0);
        self.pitch_deg =
            sanitize(self.pitch_deg, DEFAULT_PITCH_DEG).clamp(PITCH_MIN_DEG, PITCH_MAX_DEG);
        self.distance = sanitize(self.distance, DEFAULT_DISTANCE).clamp(DIST_MIN, DIST_MAX);
        if !self.target.is_finite() {
            self.target = Vec3::ZERO;
        }
    }

    fn sanitized(mut self) -> Self {
        self.clamp();
        self
    }

    /// Eye position in world space.
    pub fn eye(&self) -> Vec3 {
        let c = self.sanitized();
        let yaw = c.yaw_deg.to_radians();
        let pitch = c.pitch_deg.to_radians();
        let offset = Vec3::new(
            pitch.cos() * yaw.sin(),
            pitch.sin(),
            pitch.cos() * yaw.cos(),
        ) * c.distance;
        c.target + offset
    }

    /// The shared eye/target pair for this orbit camera: the
    /// sanitized eye and target, and the clamped zoom as the
    /// declared distance. Identical values to the pre-Phase-0
    /// `eye()` / `target` / `distance` reads.
    pub fn eye_target(&self) -> EyeTarget {
        let c = self.sanitized();
        EyeTarget {
            eye: c.eye(),
            target: c.target,
            distance: c.distance,
        }
    }

    pub fn view_matrix(&self) -> Mat4 {
        self.eye_target().view_matrix()
    }

    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        self.eye_target().projection_matrix(aspect)
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_2_7_pitch_and_zoom_clamps() {
        let mut cam = OrbitCamera::default();
        cam.orbit(0.0, -1000.0, 0.0);
        assert_eq!(cam.pitch_deg, PITCH_MIN_DEG);
        cam.orbit(0.0, 1000.0, 0.0);
        assert_eq!(cam.pitch_deg, PITCH_MAX_DEG);
        cam.orbit(0.0, 0.0, -10000.0);
        assert_eq!(cam.distance, DIST_MIN);
        cam.orbit(0.0, 0.0, 10000.0);
        assert_eq!(cam.distance, DIST_MAX);
    }

    #[test]
    fn test_2_7_yaw_wraps() {
        let mut cam = OrbitCamera::default();
        cam.orbit(370.0, 0.0, 0.0);
        assert!((cam.yaw_deg - 10.0).abs() < 1e-4);
        cam.orbit(-20.0, 0.0, 0.0);
        assert!((cam.yaw_deg - 350.0).abs() < 1e-4);
    }

    #[test]
    fn test_2_7_no_nan_at_extremes() {
        let mut cam = OrbitCamera::default();
        cam.orbit(f32::INFINITY, f32::NAN, f32::NEG_INFINITY);
        cam.follow(Vec3::new(f32::NAN, 0.0, 0.0));
        let vp = cam.view_projection(16.0 / 9.0);
        assert!(vp.to_cols_array().iter().all(|v| v.is_finite()));
        assert!(cam.eye().is_finite());
        // Even a hand-corrupted camera produces finite matrices.
        let mut bad = OrbitCamera::default();
        bad.pitch_deg = f32::NAN;
        bad.distance = f32::INFINITY;
        bad.target = Vec3::splat(f32::NAN);
        let vp = bad.view_projection(0.0);
        assert!(vp.to_cols_array().iter().all(|v| v.is_finite()));
    }

    #[test]
    fn test_2_7_follow_target_and_eye_distance() {
        let mut cam = OrbitCamera::new(Vec3::new(5.0, 1.0, -5.0));
        cam.distance = 10.0;
        let eye = cam.eye();
        assert!((eye.distance(cam.target) - 10.0).abs() < 1e-3);
        cam.follow(Vec3::new(6.0, 1.0, -5.0));
        assert_eq!(cam.target, Vec3::new(6.0, 1.0, -5.0));
        // Pitch clamp means the eye is always above the target plane.
        assert!(cam.eye().y > cam.target.y);
    }

    /// Mouse-camera lane: pan moves the target along the
    /// camera-relative ground-plane axes — at yaw 0, right
    /// is +x and forward is -z; at yaw 90, right is -z and
    /// forward is -x (the eye at yaw 90 sits at +x of the
    /// target, looking back toward -x). Non-cardinal yaws
    /// use approximate asserts: f32 sin/cos of 90°/180°
    /// carry ~1e-7 error.
    #[test]
    fn test_pan_moves_target_along_ground_axes() {
        let mut cam = OrbitCamera::default();
        cam.pan(1.0, 0.0);
        assert_eq!(cam.target, Vec3::new(1.0, 0.0, 0.0));
        cam.pan(0.0, 1.0);
        assert_eq!(cam.target, Vec3::new(1.0, 0.0, -1.0));

        let mut cam = OrbitCamera::default();
        cam.yaw_deg = 90.0;
        cam.pan(1.0, 0.0);
        assert!((cam.target - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-6);
        cam.pan(0.0, 1.0);
        assert!((cam.target - Vec3::new(-1.0, 0.0, -1.0)).length() < 1e-6);

        // Yaw 180: right is -x, forward is +z.
        let mut cam = OrbitCamera::default();
        cam.yaw_deg = 180.0;
        cam.pan(1.0, 1.0);
        assert!((cam.target - Vec3::new(-1.0, 0.0, 1.0)).length() < 1e-6);
    }

    /// Mouse-camera lane: non-finite pan components are
    /// ignored per-component, and the target stays finite
    /// even for a corrupted camera.
    #[test]
    fn test_pan_ignores_non_finite_input() {
        let mut cam = OrbitCamera::default();
        cam.pan(f32::NAN, 2.0);
        assert_eq!(cam.target, Vec3::new(0.0, 0.0, -2.0));
        cam.pan(f32::INFINITY, f32::NAN);
        assert_eq!(cam.target, Vec3::new(0.0, 0.0, -2.0));
        let mut bad = OrbitCamera::default();
        bad.yaw_deg = f32::NAN;
        bad.target = Vec3::new(3.0, 1.0, -3.0);
        bad.pan(1.0, 1.0);
        assert!(bad.target.is_finite(), "a NaN yaw must not poison the target");
        assert!(bad.eye().is_finite());
    }

    /// Mouse-camera lane (Joey 2026-12-07 correction):
    /// `pan_delta` is exactly the target movement `pan`
    /// applies for the same step — the App accumulates it
    /// as its pan offset, so the offset can never drift
    /// from the target. Non-finite components are ignored
    /// in both, identically.
    #[test]
    fn test_pan_delta_matches_pan() {
        for yaw in [0.0f32, 45.0, 90.0, 180.0, 270.0] {
            let mut cam = OrbitCamera::default();
            cam.yaw_deg = yaw;
            let before = cam.target;
            let delta = cam.pan_delta(3.0, -2.0);
            cam.pan(3.0, -2.0);
            assert!((cam.target - before - delta).length() < 1e-6);
        }
        let cam = OrbitCamera::default();
        assert_eq!(cam.pan_delta(f32::NAN, 2.0), Vec3::new(0.0, 0.0, -2.0));
        assert_eq!(cam.pan_delta(f32::INFINITY, f32::NAN), Vec3::ZERO);
    }

    /// Mouse-camera lane: the pan scale is the visible
    /// world height at the target distance over the window
    /// height — it grows with distance (zoomed out, one
    /// pixel covers more world) and shrinks with window
    /// height; a missing window pans nothing.
    #[test]
    fn test_pan_world_per_pixel_scale() {
        let near = OrbitCamera::pan_world_per_pixel(10.0, 720.0);
        let far = OrbitCamera::pan_world_per_pixel(20.0, 720.0);
        assert!((far - 2.0 * near).abs() < 1e-6, "scale grows with distance");
        assert!((near - 2.0 * 10.0 * 30f32.to_radians().tan() / 720.0).abs() < 1e-6);
        let tall = OrbitCamera::pan_world_per_pixel(10.0, 1440.0);
        assert!((tall - near / 2.0).abs() < 1e-6, "scale halves with window height");
        assert_eq!(OrbitCamera::pan_world_per_pixel(10.0, 0.0), 0.0);
        assert_eq!(OrbitCamera::pan_world_per_pixel(f32::NAN, 720.0), 0.0);
        assert!(OrbitCamera::pan_world_per_pixel(10.0, 720.0) > 0.0);
    }

    /// First-person Phase 0: the eye is the billboard anchor
    /// plus 1.35, and heading 0 / pitch 0 looks north (+z in
    /// world space, where grid y south maps to world -z) with
    /// the target one unit ahead at eye height.
    #[test]
    fn test_fp_eye_and_north_heading() {
        let cam = FirstPersonCamera::new(Vec3::new(5.5, 1.0, -5.5), 0.0, 0.0);
        let et = cam.eye_target();
        assert_eq!(et.eye, Vec3::new(5.5, 1.0 + FP_EYE_HEIGHT, -5.5));
        assert!((et.target - (et.eye + Vec3::Z)).length() < 1e-6);
        assert_eq!(et.distance, 1.0);
    }

    /// Heading is clockwise from north: 90 = east (+x),
    /// 180 = south (-z), 270 = west (-x), and it wraps.
    #[test]
    fn test_fp_heading_clockwise_from_north() {
        let anchor = Vec3::ZERO;
        for (heading, want) in [
            (90.0, Vec3::X),
            (180.0, Vec3::NEG_Z),
            (270.0, Vec3::NEG_X),
            (360.0, Vec3::Z),
            (-90.0, Vec3::NEG_X),
        ] {
            let fwd = FirstPersonCamera::new(anchor, heading, 0.0).forward();
            assert!(
                (fwd - want).length() < 1e-6,
                "heading {heading}: forward {fwd:?}, want {want:?}"
            );
        }
    }

    /// Pitch tilts the forward vector up/down without changing
    /// its heading: pitch +30 at heading 90 is
    /// (cos30, sin30, 0); the forward stays unit length.
    #[test]
    fn test_fp_pitch_tilts_forward() {
        let fwd = FirstPersonCamera::new(Vec3::ZERO, 90.0, 30.0).forward();
        let want = Vec3::new(30f32.to_radians().cos(), 0.5, 0.0);
        assert!((fwd - want).length() < 1e-6, "forward {fwd:?}");
        assert!((fwd.length() - 1.0).abs() < 1e-6);
        let down = FirstPersonCamera::new(Vec3::ZERO, 0.0, -45.0).forward();
        assert!(down.y < 0.0 && down.z > 0.0, "pitch down: {down:?}");
    }

    /// Pitch clamps to ±80° (never the look_at degeneracy),
    /// and non-finite heading/pitch/anchor fall back to finite
    /// values instead of poisoning the frame.
    #[test]
    fn test_fp_pitch_clamp_and_non_finite() {
        let up = FirstPersonCamera::new(Vec3::ZERO, 0.0, 500.0);
        assert_eq!(up.clamped_angles().1, FP_PITCH_LIMIT_DEG);
        assert!((up.forward().y - FP_PITCH_LIMIT_DEG.to_radians().sin()).abs() < 1e-6);
        let down = FirstPersonCamera::new(Vec3::ZERO, 0.0, -500.0);
        assert_eq!(down.clamped_angles().1, -FP_PITCH_LIMIT_DEG);
        let bad = FirstPersonCamera::new(Vec3::splat(f32::NAN), f32::NAN, f32::INFINITY);
        let et = bad.eye_target();
        assert!(et.eye.is_finite() && et.target.is_finite());
        assert!(et
            .view_projection(16.0 / 9.0)
            .to_cols_array()
            .iter()
            .all(|v| v.is_finite()));
    }

    /// `--fp x,y,z,heading,pitch` parses degrees, rejects
    /// malformed/non-finite forms, and resolves the anchor
    /// through the scene's billboard base lift.
    #[test]
    fn test_fp_capture_flag_parse_and_anchor() {
        let fp = FpCapture::parse("5.5,6.5,0,-14,0").expect("valid --fp");
        assert_eq!((fp.x, fp.y, fp.z), (5.5, 6.5, 0));
        assert_eq!((fp.heading_deg, fp.pitch_deg), (-14.0, 0.0));
        // Fixture base lift is the 1-unit floor slab.
        assert_eq!(fp.camera(1.0).anchor, Vec3::new(5.5, 1.0, -6.5));
        // Wire base lift carries the window offset: z 1 with a
        // -1 min level lifts by (-(-1))*3 + 1 = 4.
        let up = FpCapture::parse("5.5,6.5,1,90,10").expect("valid --fp");
        assert_eq!(up.camera(4.0).anchor, Vec3::new(5.5, 7.0, -6.5));
        for bad in ["", "1,2,3", "1,2,3,4,5,6", "1,2,0.5,0,0", "1,2,0,nan,0", "a,b,c,d,e"] {
            assert!(FpCapture::parse(bad).is_none(), "--fp '{bad}' must not parse");
        }
    }

    /// The orbit mode's shared pair is exactly the values the
    /// pre-Phase-0 consumers read (eye / target / distance),
    /// and its view-projection is the orbit camera's own.
    #[test]
    fn test_orbit_eye_target_matches_legacy_reads() {
        let mut cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
        cam.yaw_deg = 45.0;
        cam.pitch_deg = 45.0;
        cam.distance = 28.0;
        let et = CameraMode::Orbit(cam).eye_target();
        assert_eq!(et.eye, cam.eye());
        assert_eq!(et.target, cam.target);
        assert_eq!(et.distance, cam.distance);
        assert_eq!(
            et.view_projection(16.0 / 9.0).to_cols_array(),
            cam.view_projection(16.0 / 9.0).to_cols_array()
        );
        assert!(!CameraMode::Orbit(cam).is_first_person());
        assert!(CameraMode::FirstPerson(FirstPersonCamera::new(Vec3::ZERO, 0.0, 0.0))
            .is_first_person());
    }
}
