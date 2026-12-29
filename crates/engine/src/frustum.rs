//! View-frustum culling for chunk columns (frustum plan, slice 1).
//!
//! The frustum is the camera's view pyramid: the six planes of the
//! view-projection matrix (`OrbitCamera::view_projection`). A chunk
//! column is kept iff its axis-aligned bounding box (AABB) intersects
//! the frustum — the separating-plane test: the box is culled only
//! when all eight of its corners lie outside any *one* plane. A box
//! that straddles a plane is kept whole, so the test is conservative
//! by construction: visible geometry can never be culled, only
//! off-screen chunks skipped.
//!
//! Plane convention (Slice 0 audit §4, verified empirically against
//! glam 0.29.3, not taken from memory): `Mat4::perspective_rh` is
//! right-handed with `[0,1]` depth (WebGPU/D3D style), and glam
//! matrices are column-major, so row `i` of `VP = P * V` is
//! `(x_axis[i], y_axis[i], z_axis[i], w_axis[i])`. With rows
//! `r0..r3`, the planes — each normalized, inside iff
//! `normal·p + distance >= 0` on all six — are:
//!
//! ```text
//! left   = r3 + r0
//! right  = r3 - r0
//! bottom = r3 + r1
//! top    = r3 - r1
//! near   = r2            // alone — the GL form r3 + r2 is WRONG here
//! far    = r3 - r2
//! ```
//!
//! The near plane is `r2` alone because `[0,1]` depth maps the near
//! plane to `z = 0` in clip space, not `z = -1`. The GL form
//! (`r3 + r2`) misclassifies a point 0.05 in front of the eye (near
//! = 0.1) as inside — the audit's probe test caught exactly that.
//! Do not "fix" this to the GL form.
//!
//! Grid-to-world mapping (plan §1.3): grid `(x east, y south, z up)`
//! maps to mesher world `(x, z, -y)` — a rotation about X, not a
//! plain axis swap. `ChunkAabb::for_chunk` applies that mapping, so
//! a chunk at grid-south sits at negative world z. Getting the sign
//! wrong mirrors the test and culls the half of the map the camera
//! is looking at; the `y_z_sign_regression` tests guard it with the
//! Slice 0 measured kept-chunk sets.
//!
//! This module is pure and wgpu-free: no device is needed to test
//! it. It is also the only new piece of slice 1 — no render path,
//! no RT builder, and no stats type is touched here (those are
//! slices 2–4, after the remaining decisions are called).

use glam::{Mat4, Vec3};
use mesher::chunk::{ChunkMap, CHUNK_H, CHUNK_W};
use mesher::scale::WorldScale;

use crate::camera::{CameraMode, OrbitCamera};

/// Numerical tolerance on plane distances, in world units. This is
/// float error only (f32 view-projection entries at far-plane
/// magnitudes carry ~1e-4 of rounding): a point within `EPSILON` of
/// a plane counts as on it. It is NOT a culling margin — the AABB
/// itself is never expanded (that is decision D5, still open).
const EPSILON: f32 = 1e-3;

/// One frustum plane: the inside half-space is
/// `normal·p + distance >= -EPSILON`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub distance: f32,
}

impl Plane {
    /// Build a plane from unnormalized `(normal, distance)` by
    /// dividing through by `|normal|`. Normalization matters:
    /// with unnormalized planes the `EPSILON` above would mean a
    /// different world distance on every plane.
    fn normalized(normal: Vec3, distance: f32) -> Self {
        let len = normal.length();
        debug_assert!(len > 0.0, "a frustum plane must have a nonzero normal");
        Self {
            normal: normal / len,
            distance: distance / len,
        }
    }

    /// Signed distance from `p` to the plane; `>= 0` is inside.
    pub fn distance_to(&self, p: Vec3) -> f32 {
        self.normal.dot(p) + self.distance
    }
}

/// The camera frustum as six normalized planes, in the order
/// [left, right, bottom, top, near, far].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frustum {
    planes: [Plane; 6],
}

impl Frustum {
    /// Extract the frustum from a view-projection matrix. Rows are
    /// read from the column-major matrix as
    /// `(x_axis[i], y_axis[i], z_axis[i], w_axis[i])`; see the
    /// module docs for the plane convention and why near is `r2`
    /// alone.
    pub fn from_view_projection(vp: Mat4) -> Self {
        let row = |i: usize| -> glam::Vec4 {
            glam::Vec4::new(vp.x_axis[i], vp.y_axis[i], vp.z_axis[i], vp.w_axis[i])
        };
        let r0 = row(0);
        let r1 = row(1);
        let r2 = row(2);
        let r3 = row(3);
        let plane = |v: glam::Vec4| Plane::normalized(v.truncate(), v.w);
        Self {
            planes: [
                plane(r3 + r0),
                plane(r3 - r0),
                plane(r3 + r1),
                plane(r3 - r1),
                plane(r2),
                plane(r3 - r2),
            ],
        }
    }

    /// Convenience: the frustum of an orbit camera at the given
    /// aspect ratio. This is what both the capture path and the
    /// live loop have to hand.
    pub fn from_camera(camera: &OrbitCamera, aspect: f32) -> Self {
        Self::from_view_projection(camera.view_projection(aspect))
    }

    /// The frustum of either camera mode (first-person Phase
    /// 0), from the shared eye/target view-projection — for
    /// orbit, identical to [`Self::from_camera`].
    pub fn from_camera_mode(camera: &CameraMode, aspect: f32) -> Self {
        Self::from_view_projection(camera.view_projection(aspect))
    }

    /// The six planes, in [left, right, bottom, top, near, far]
    /// order. Exposed for tests and for callers that need a single
    /// plane (e.g. a near-only check); the culling tests should use
    /// `contains_point` / `intersects_aabb` instead.
    pub fn planes(&self) -> &[Plane; 6] {
        &self.planes
    }

    /// True iff `p` is inside (or on) all six planes.
    pub fn contains_point(&self, p: Vec3) -> bool {
        self.planes.iter().all(|pl| pl.distance_to(p) >= -EPSILON)
    }

    /// True iff the axis-aligned box `[min, max]` intersects the
    /// frustum. The box is culled only when all eight corners are
    /// outside any *one* plane; a box straddling a plane is kept.
    /// A degenerate box (`min == max`, a point) tests as a point.
    pub fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        for pl in &self.planes {
            let mut all_outside = true;
            for &x in &[min.x, max.x] {
                for &y in &[min.y, max.y] {
                    for &z in &[min.z, max.z] {
                        if pl.distance_to(Vec3::new(x, y, z)) >= -EPSILON {
                            all_outside = false;
                        }
                    }
                }
            }
            if all_outside {
                return false;
            }
        }
        true
    }

    /// True iff the sphere `(center, radius)` intersects the
    /// frustum (slice 4, fx field volumes): the sphere is culled
    /// only when its centre is further than `radius` outside any
    /// *one* plane. A sphere straddling a plane is kept whole,
    /// so the test is conservative by construction, like the
    /// AABB test above.
    pub fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        self.planes
            .iter()
            .all(|pl| pl.distance_to(center) >= -radius - EPSILON)
    }
}

/// Chunk-granularity frustum test shared by the raster funnels
/// (slice 3, plan §1.3/§1.4): a chunk is kept iff its column
/// AABB — `ChunkAabb::for_chunk` with the chunk's own level
/// count, so the test spans the whole column even when the
/// cutaway emptied some of its levels — intersects the frustum.
/// `None` keeps everything (the old behaviour, exactly). The
/// chunk is never removed from the map: neighbours still read
/// it through the sampler for face culling, and stamping ran
/// over the whole map before meshing.
pub fn chunk_visible(map: &ChunkMap, coord: [i32; 2], frustum: Option<&Frustum>) -> bool {
    let Some(f) = frustum else {
        return true;
    };
    let Some(chunk) = map.chunks.get(&coord) else {
        return true;
    };
    let (min, max) = ChunkAabb::for_chunk(coord, chunk.levels, map.scale);
    f.intersects_aabb(min, max)
}

/// The world-space AABB of a chunk column.
pub struct ChunkAabb;

impl ChunkAabb {
    /// AABB of chunk `coord` (grid chunk coords) with `levels`
    /// z-levels, in mesher world space. Grid `(x east, y south,
    /// z up)` maps to world `(x, z, -y)`, each axis scaled by
    /// `scale.block_size` (1.0 today, not assumed):
    ///
    /// ```text
    /// x: [ox * s, (ox + 12) * s]          ox = coord[0] * 12
    /// y: [0, levels * blocks_per_z_level * s]
    /// z: [-(oy + 12) * s, -oy * s]        oy = coord[1] * 12
    /// ```
    ///
    /// The column spans all levels even when the cutaway empties
    /// some of them (conservative: a chunk is kept by its empty
    /// roof level rather than risking a wrong cull).
    pub fn for_chunk(coord: [i32; 2], levels: usize, scale: WorldScale) -> (Vec3, Vec3) {
        let s = scale.block_size;
        let ox = coord[0] * CHUNK_W as i32;
        let oy = coord[1] * CHUNK_H as i32;
        let height = scale.column_block_height(levels as u32) as f32 * s;
        (
            Vec3::new(ox as f32 * s, 0.0, -(oy + CHUNK_H as i32) as f32 * s),
            Vec3::new((ox + CHUNK_W as i32) as f32 * s, height, -oy as f32 * s),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plan's Slice 1 reference camera: default orbit camera
    /// (target origin, yaw 0, pitch 45, distance 28), aspect 16:9.
    fn frustum_yaw0() -> Frustum {
        Frustum::from_camera(&OrbitCamera::default(), 16.0 / 9.0)
    }

    /// View direction of a camera (target - eye, normalized) — the
    /// 3D forward, not `ground_axes().1`, which is the horizontal
    /// projection and points the wrong way for near/far tests at
    /// pitch 45.
    fn view_forward(cam: &OrbitCamera) -> Vec3 {
        (cam.target - cam.eye()).normalize()
    }

    fn assert_plane(plane: &Plane, normal: (f32, f32, f32), distance: f32, dist_tol: f32) {
        let tol = 2e-3;
        assert!(
            (plane.normal.x - normal.0).abs() <= tol
                && (plane.normal.y - normal.1).abs() <= tol
                && (plane.normal.z - normal.2).abs() <= tol,
            "normal {:?} != expected {:?}",
            plane.normal,
            normal
        );
        assert!(
            (plane.distance - distance).abs() <= dist_tol,
            "distance {} != expected {}",
            plane.distance,
            distance
        );
        assert!(
            (plane.normal.length() - 1.0).abs() <= 1e-5,
            "plane normal must be unit length, got {}",
            plane.normal.length()
        );
    }

    /// Plane extraction against a known camera (hand-computed in
    /// f64 from the glam `perspective_rh` + `look_at_rh`
    /// definitions, Slice 0 audit §4): yaw 0, pitch 45, distance
    /// 28, aspect 16:9, target at the origin.
    #[test]
    fn plane_extraction_known_camera() {
        let frustum = frustum_yaw0();
        let planes = frustum.planes();
        // The far plane's distance tolerance is loose (0.5) on
        // purpose: far = r3 - r2 is a difference of two nearly
        // equal f32 rows, so normalizing it amplifies f32 rounding
        // (measured 572.16 vs the f64 value 572.0). The normal is
        // still exact to 2e-3, and the far corners / far probes in
        // the other tests pin the plane's geometry.
        assert_plane(
            &planes[0],
            (0.697835, -0.506471, -0.506471),
            20.055234,
            2e-3,
        );
        assert_plane(
            &planes[1],
            (-0.697835, -0.506471, -0.506471),
            20.055234,
            2e-3,
        );
        assert_plane(&planes[2], (0.0, 0.258819, -0.965926), 14.0, 2e-3);
        assert_plane(&planes[3], (0.0, -0.965926, 0.258819), 14.0, 2e-3);
        assert_plane(&planes[4], (0.0, -0.707107, -0.707107), 27.9, 2e-3);
        assert_plane(&planes[5], (0.0, 0.707107, 0.707107), 572.0, 0.5);
    }

    /// The eight frustum corners of the same camera, hand-computed
    /// in f64 (near half-height 0.1·tan30°, half-width ×16/9; far
    /// half-height 600·tan30°). Corners lie exactly on the planes,
    /// so they test the extraction at its boundary, not just its
    /// interior.
    #[test]
    fn frustum_corners_inside() {
        let f = frustum_yaw0();
        let corners = [
            // near plane
            Vec3::new(0.10264, 19.76910, 19.68745),
            Vec3::new(-0.10264, 19.76910, 19.68745),
            Vec3::new(0.10264, 19.68745, 19.76910),
            Vec3::new(-0.10264, 19.68745, 19.76910),
            // far plane
            Vec3::new(615.84029, -159.51610, -649.41405),
            Vec3::new(-615.84029, -159.51610, -649.41405),
            Vec3::new(615.84029, -649.41405, -159.51610),
            Vec3::new(-615.84029, -649.41405, -159.51610),
        ];
        for c in corners {
            assert!(f.contains_point(c), "frustum corner {c:?} must be inside");
        }
    }

    /// Points just outside each corner are outside: pushing a
    /// corner outward along the camera axes must cross exactly the
    /// plane it sat on.
    #[test]
    fn points_beyond_corners_outside() {
        let cam = OrbitCamera::default();
        let f = frustum_yaw0();
        let eye = cam.eye();
        let (right, _) = cam.ground_axes();
        let forward = view_forward(&cam);
        let up = Vec3::new(0.0, 0.70710678, -0.70710678);
        // Near top-right corner, pushed up (past the top plane) and
        // pushed right (past the right plane).
        let near_tr = Vec3::new(0.10264, 19.76910, 19.68745);
        assert!(!f.contains_point(near_tr + up * 1.0), "past the top plane");
        assert!(
            !f.contains_point(near_tr + right * 1.0),
            "past the right plane"
        );
        // Far top-right corner, pushed up past the top plane.
        let far_tr = Vec3::new(615.84029, -159.51610, -649.41405);
        assert!(
            !f.contains_point(far_tr + up * 10.0),
            "past the top plane (far)"
        );
        // Near centre, pulled back toward the eye past the near plane.
        assert!(
            !f.contains_point(eye + forward * -0.5),
            "between eye and near plane is outside"
        );
        // Far centre, pushed past the far plane.
        assert!(
            !f.contains_point(eye + forward * 700.0),
            "beyond the far plane is outside"
        );
    }

    /// The Slice 0 audit's near-plane probe (audit §4): the camera
    /// from the audit (target (6,1,-6), yaw 45, pitch 45, d28).
    /// A point 0.05 in front of the eye is BEFORE the near plane
    /// (near = 0.1) and must be outside — the GL near convention
    /// (`r3 + r2`) classifies it inside, so this test fails if the
    /// convention is ever "fixed" to the GL form.
    #[test]
    fn near_plane_probe() {
        let mut cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
        cam.yaw_deg = 45.0;
        let f = Frustum::from_camera(&cam, 16.0 / 9.0);
        let eye = cam.eye();
        let forward = (cam.target - eye).normalize();
        assert!(f.contains_point(cam.target), "target is inside");
        assert!(
            f.contains_point(eye + forward * 5.0),
            "5 units in front of the eye is inside"
        );
        assert!(
            f.contains_point(eye + forward * 0.2),
            "0.2 in front of the eye is past the near plane (0.1)"
        );
        assert!(
            !f.contains_point(eye + forward * 0.05),
            "0.05 in front of the eye is before the near plane (0.1)"
        );
        assert!(
            !f.contains_point(eye - forward * 5.0),
            "behind the camera is outside"
        );
        assert!(
            !f.contains_point(eye + forward * 700.0),
            "beyond the far plane (600) is outside"
        );
    }

    fn aabb_around(center: Vec3, half: f32) -> (Vec3, Vec3) {
        (center - Vec3::splat(half), center + Vec3::splat(half))
    }

    #[test]
    fn aabb_fully_inside() {
        let f = frustum_yaw0();
        let (min, max) = aabb_around(Vec3::ZERO, 1.0);
        assert!(
            f.intersects_aabb(min, max),
            "box around the target is inside"
        );
    }

    /// A box fully outside each of the six planes, one at a time.
    /// Offsets are along the camera axes from the target, far
    /// beyond the frustum half-extent at target depth (half-width
    /// ~28.7, half-height ~16.2 at distance 28).
    #[test]
    fn aabb_outside_each_plane() {
        let cam = OrbitCamera::default();
        let f = frustum_yaw0();
        let (right, _) = cam.ground_axes();
        let forward = view_forward(&cam);
        let up = Vec3::new(0.0, 0.70710678, -0.70710678);
        let target = cam.target;
        let cases: [(&str, Vec3); 6] = [
            ("left", target - right * 200.0),
            ("right", target + right * 200.0),
            ("top", target + up * 200.0),
            ("bottom", target - up * 200.0),
            ("near", cam.eye() + forward * 0.05),
            ("far", cam.eye() + forward * 700.0),
        ];
        for (name, center) in cases {
            let half = if name == "near" { 0.01 } else { 5.0 };
            let (min, max) = aabb_around(center, half);
            assert!(
                !f.intersects_aabb(min, max),
                "box far past the {name} plane must be culled"
            );
        }
    }

    /// A box straddling each of the six planes is kept whole: it
    /// has corners on both sides of the plane, so no single plane
    /// has all eight corners outside it.
    #[test]
    fn aabb_straddling_each_plane() {
        let cam = OrbitCamera::default();
        let f = frustum_yaw0();
        let (right, _) = cam.ground_axes();
        let forward = view_forward(&cam);
        let up = Vec3::new(0.0, 0.70710678, -0.70710678);
        let target = cam.target;
        let eye = cam.eye();
        // Left/right: the frustum half-width at target depth is
        // ~28.7; boxes spanning 20..40 along the right axis cross it.
        let (min, max) = (
            target + right * 20.0 - Vec3::splat(2.0),
            target + right * 40.0 + Vec3::splat(2.0),
        );
        assert!(f.intersects_aabb(min, max), "straddling the right plane");
        let (min, max) = (
            target - right * 40.0 - Vec3::splat(2.0),
            target - right * 20.0 + Vec3::splat(2.0),
        );
        assert!(f.intersects_aabb(min, max), "straddling the left plane");
        // Top/bottom: half-height at target depth is ~16.2 along
        // the up axis; boxes spanning 12..25 along it cross it.
        let (min, max) = (
            target + up * 12.0 - Vec3::splat(2.0),
            target + up * 25.0 + Vec3::splat(2.0),
        );
        assert!(f.intersects_aabb(min, max), "straddling the top plane");
        let (min, max) = (
            target - up * 25.0 - Vec3::splat(2.0),
            target - up * 12.0 + Vec3::splat(2.0),
        );
        assert!(f.intersects_aabb(min, max), "straddling the bottom plane");
        // Near: a box centred 2.5 in front of the eye with
        // half-extent 2.5 spans the near plane (0.1).
        let (min, max) = aabb_around(eye + forward * 2.5, 2.5);
        assert!(f.intersects_aabb(min, max), "straddling the near plane");
        // Far: a box centred on the far plane with half-extent 50
        // spans it (600).
        let (min, max) = aabb_around(eye + forward * 600.0, 50.0);
        assert!(f.intersects_aabb(min, max), "straddling the far plane");
    }

    #[test]
    fn aabb_behind_camera() {
        let cam = OrbitCamera::default();
        let f = frustum_yaw0();
        let forward = view_forward(&cam);
        let (min, max) = aabb_around(cam.eye() - forward * 10.0, 1.0);
        assert!(
            !f.intersects_aabb(min, max),
            "a box 10 units behind the camera must be culled"
        );
    }

    #[test]
    fn aabb_containing_eye() {
        let cam = OrbitCamera::default();
        let f = frustum_yaw0();
        // A box around the eye straddles every plane (the eye is
        // 0.1 in front of the near plane, and the box extends past
        // it), so it is kept — the camera's own chunk is never
        // culled.
        let (min, max) = aabb_around(cam.eye(), 5.0);
        assert!(
            f.intersects_aabb(min, max),
            "a box containing the eye must be kept"
        );
    }

    #[test]
    fn aabb_degenerate_point() {
        let cam = OrbitCamera::default();
        let f = frustum_yaw0();
        let forward = view_forward(&cam);
        // A zero-size box is a point test.
        assert!(
            f.intersects_aabb(Vec3::ZERO, Vec3::ZERO),
            "degenerate box at the target is inside"
        );
        let beyond = cam.eye() + forward * 700.0;
        assert!(
            !f.intersects_aabb(beyond, beyond),
            "degenerate box beyond the far plane is outside"
        );
        let eye = cam.eye();
        assert!(
            !f.intersects_aabb(eye, eye),
            "degenerate box at the eye is before the near plane"
        );
    }

    /// City kept-chunk sets measured by Slice 0 (audit §1,
    /// `frustum_counts.json`, target = player tile (2,141) ->
    /// world (2, 1.0, -141), 3 levels, 144 chunks). At yaw 0 the
    /// camera sits north of the target looking grid-south: only
    /// the six south-edge chunks are kept. If the y→z sign in
    /// `ChunkAabb::for_chunk` were flipped, the north edge would
    /// be kept instead and this test would fail.
    #[test]
    fn y_z_sign_regression_yaw0() {
        let cam = OrbitCamera::new(Vec3::new(2.0, 1.0, -141.0));
        let f = Frustum::from_camera(&cam, 16.0 / 9.0);
        let scale = WorldScale::default();
        let mut kept = Vec::new();
        for cx in 0..12 {
            for cy in 0..12 {
                let (min, max) = ChunkAabb::for_chunk([cx, cy], 3, scale);
                if f.intersects_aabb(min, max) {
                    kept.push([cx, cy]);
                }
            }
        }
        assert_eq!(
            kept,
            vec![[0, 10], [0, 11], [1, 10], [1, 11], [2, 10], [2, 11]],
            "yaw 0 must keep exactly the six south-edge chunks"
        );
    }

    /// The same city, yaw 180 (looking grid-north into the city):
    /// 33 chunks kept, including the north chunks that yaw 0
    /// culls. Together with the yaw-0 test this pins the sign in
    /// both directions.
    #[test]
    fn y_z_sign_regression_yaw180() {
        let mut cam = OrbitCamera::new(Vec3::new(2.0, 1.0, -141.0));
        cam.yaw_deg = 180.0;
        let f = Frustum::from_camera(&cam, 16.0 / 9.0);
        let scale = WorldScale::default();
        let mut kept = Vec::new();
        for cx in 0..12 {
            for cy in 0..12 {
                let (min, max) = ChunkAabb::for_chunk([cx, cy], 3, scale);
                if f.intersects_aabb(min, max) {
                    kept.push([cx, cy]);
                }
            }
        }
        assert_eq!(
            kept,
            vec![
                [0, 6],
                [0, 7],
                [0, 8],
                [0, 9],
                [0, 10],
                [0, 11],
                [1, 6],
                [1, 7],
                [1, 8],
                [1, 9],
                [1, 10],
                [1, 11],
                [2, 6],
                [2, 7],
                [2, 8],
                [2, 9],
                [2, 10],
                [2, 11],
                [3, 6],
                [3, 7],
                [3, 8],
                [3, 9],
                [3, 10],
                [3, 11],
                [4, 6],
                [4, 7],
                [4, 8],
                [4, 9],
                [5, 6],
                [5, 7],
                [5, 8],
                [6, 6],
                [6, 7],
            ],
            "yaw 180 must keep exactly the 33 north-facing chunks"
        );
    }

    /// `ChunkAabb::for_chunk` in mesher world space (plan §1.3):
    /// x from grid x, y (up) from the column height, z the
    /// negated/reversed grid y. Includes negative coords and a
    /// non-default scale, so `block_size` is never assumed to be
    /// 1.0.
    #[test]
    fn chunk_aabb_mapping() {
        let scale = WorldScale::default();
        assert_eq!(
            ChunkAabb::for_chunk([0, 0], 3, scale),
            (Vec3::new(0.0, 0.0, -12.0), Vec3::new(12.0, 9.0, 0.0))
        );
        assert_eq!(
            ChunkAabb::for_chunk([0, 11], 3, scale),
            (Vec3::new(0.0, 0.0, -144.0), Vec3::new(12.0, 9.0, -132.0))
        );
        assert_eq!(
            ChunkAabb::for_chunk([-1, -1], 3, scale),
            (Vec3::new(-12.0, 0.0, 0.0), Vec3::new(0.0, 9.0, 12.0))
        );
        assert_eq!(
            ChunkAabb::for_chunk([0, 0], 0, scale),
            (Vec3::new(0.0, 0.0, -12.0), Vec3::new(12.0, 0.0, 0.0)),
            "zero levels is a flat box"
        );
        let big = WorldScale {
            block_size: 2.0,
            blocks_per_z_level: 4,
            ..WorldScale::default()
        };
        assert_eq!(
            ChunkAabb::for_chunk([1, 0], 2, big),
            (Vec3::new(24.0, 0.0, -24.0), Vec3::new(48.0, 16.0, 0.0))
        );
    }

    /// `from_camera` must agree with `from_view_projection` on the
    /// same matrix, checked on the Slice 0 audit's nine probe
    /// points (target (6,1,-6), yaw 45, pitch 45, d28).
    #[test]
    fn from_camera_matches_view_projection() {
        let mut cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
        cam.yaw_deg = 45.0;
        let a = Frustum::from_camera(&cam, 16.0 / 9.0);
        let b = Frustum::from_view_projection(cam.view_projection(16.0 / 9.0));
        assert_eq!(
            a, b,
            "from_camera must equal from_view_projection of the same VP"
        );
        let eye = cam.eye();
        let forward = (cam.target - eye).normalize();
        let (right, _) = cam.ground_axes();
        let up = Vec3::new(0.0, 0.70710678, -0.70710678);
        let probes = [
            (cam.target, true),
            (eye + forward * 5.0, true),
            (eye + forward * 0.2, true),
            (eye + forward * 0.05, false),
            (eye - forward * 5.0, false),
            (eye + forward * 700.0, false),
            (cam.target + right * 100.0, false),
            (cam.target + up * 100.0, false),
            (cam.target - up * 100.0, false),
        ];
        for (p, want) in probes {
            assert_eq!(
                a.contains_point(p),
                want,
                "probe {p:?} should be inside={want}"
            );
        }
    }
}
