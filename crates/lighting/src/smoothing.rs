//! Gates 7.3 + 7.4 — no light leaking *and* smoothing. These two
//! gates constrain each other, so the scheme is designed for both at
//! once and documented here in full.
//!
//! ## The scheme: air-side face sampling with in-plane vertex averaging
//!
//! Light is per-tile game data. This crate **never recomputes FOV and
//! never propagates light engine-side** — no flood fill, no blur over
//! the tile grid. All smoothing is *sampling* of the game's values at
//! face/vertex positions, under three rules:
//!
//! 1. **A face takes its light from the air side.** Every visible face
//!    lies between a solid tile `S` and the tile in front of the face,
//!    `A = S + normal`. The face's centre light is `A`'s game light —
//!    full stop. A wall between a lit room and a dark room therefore
//!    has a bright face toward the lit room and a dark face toward the
//!    dark room, from the *same* wall block: the two sides never mix,
//!    because neither side's sample ever reads across the wall plane.
//!    (Per-block baking cannot express this — a `Block` has one color —
//!    which is why the precise path is the per-vertex baker in
//!    `bake.rs`; the per-block baker is documented there as the
//!    tile-centre approximation.)
//! 2. **A vertex averages only air-side, in-plane neighbours.** A face
//!    vertex touches up to 4 tiles *in the plane parallel to the face,
//!    on the air side of it* (offsets `0 / -1` along the face's two
//!    in-plane axes from `A`). The vertex light is the mean of those
//!    tiles' raw samples, **skipping** any tile that is occluding
//!    (a wall tile is never an air-side light source), `Hidden`
//!    (never-seen light must not bleed into a seen face), or
//!    `Memorized` when the centre is `Visible` and vice versa
//!    (the memory boundary stays a boundary). Because the sampler is
//!    the whole stored grid — the same cross-chunk pattern the mesher
//!    uses via `VoxelSampler` — vertices on a chunk border average
//!    tiles from *both* chunks, so a gradient crossing a border is
//!    interpolated identically to one inside a chunk: no seam.
//! 3. **Top/bottom faces** follow the same rule with the air side
//!    above/below: a floor slab's top face samples the tile itself
//!    (the floor tile's airspace is its own tile — the slab occupies
//!    only the bottom block of its z-level) averaged in-plane over
//!    its horizontal neighbours, again skipping occluders/hidden.
//!    In code this falls out of the general rule if the caller passes
//!    the floor tile as both `S` and `A` for its top face; the helper
//!    [`top_face_vertex_light`] does exactly that.
//!
//! What this does *not* do: a 1-tile-thick diagonal corner can still
//! show the average of diagonally-touching air tiles at the shared
//! vertex — that is interpolation *within* the air side, not leaking
//! through a wall, and it is bounded to one vertex.
//!
//! 4. **A visible face with a hidden air side takes its own tile's
//!    light** (2026-12-24, Joey: fix the black diorama sides;
//!    viewing must not invent or destroy light). Rule 1 reads the
//!    air tile, but when that tile is `Hidden` (BLANK/unseen
//!    exterior grass, basement rock) while the face's own tile is
//!    `Visible`, the face the diorama camera sees is a visible
//!    face whose light the ceiling destroyed to multiplier 0 —
//!    pure-black building sides at noon. The fallback is the own
//!    tile's raw sample: the game stamps an opaque shell tile
//!    with its best lit face's value (lit=BRIGHT/outside=false at
//!    noon is the sunlit exterior face), so the exterior side
//!    reads sunlit, a midnight wall reads its own LOW, and a
//!    Visible DARK tile stays in the DARK band. One exception,
//!    mirroring the enclosed-rim rule: a sheltered occluding
//!    tile facing a *sheltered* hidden tile (basement wall
//!    against rock, divider against a hidden interior) takes
//!    the enclosed ambient instead, so a hidden interior face
//!    never reads as sunlit. `Memorized` is untouched in both
//!    directions (memorized air keeps its presentation;
//!    a memorized own tile facing hidden air stays black), and
//!    a `Hidden` own tile stays black/unmeshed — the fallback
//!    lights only faces of tiles the game already shows.

use crate::grid::LightSampler;
use crate::mapping::{LightSample, Visibility};

/// Face directions in grid space, same order as `mesher`'s
/// `FACE_DIRS`: 0:+X 1:-X 2:+Y(south) 3:-Y(north) 4:+Z(up) 5:-Z(down).
pub const FACE_DIRS: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

fn axis_of(dir: [i32; 3]) -> usize {
    (0..3).find(|&a| dir[a] != 0).unwrap()
}

/// Centre light of the face of solid tile `solid` in direction `di`
/// (an index into [`FACE_DIRS`]). Rule 1 only — no averaging —
/// plus the rule-4 visible-face fallback when the air side is
/// hidden.
pub fn face_light<S: LightSampler + ?Sized>(s: &S, solid: [i32; 3], di: usize) -> LightSample {
    let d = FACE_DIRS[di];
    let air = [solid[0] + d[0], solid[1] + d[1], solid[2] + d[2]];
    if s.tile_light(air[0], air[1], air[2]).visibility() == Visibility::Hidden {
        if let Some(sample) = visible_face_fallback(s, solid, air) {
            return sample;
        }
    }
    air_side_sample(s, air)
}

/// Rule 4: the sample for a face whose air-side tile is
/// `Hidden` but whose own tile is `Visible` — the own tile's
/// raw sample, or the enclosed ambient when a sheltered
/// occluding tile faces a sheltered hidden tile (basement
/// rock / hidden interior: that face is an enclosed face and
/// must not take the shell's sunlit value). `None` when the
/// own tile is not `Visible` (hidden stays black, memorized
/// presentation unchanged).
fn visible_face_fallback<S: LightSampler + ?Sized>(
    s: &S,
    solid: [i32; 3],
    air: [i32; 3],
) -> Option<LightSample> {
    let own = s.tile_light(solid[0], solid[1], solid[2]);
    if own.visibility() != Visibility::Visible {
        return None;
    }
    let air_tile = s.tile_light(air[0], air[1], air[2]);
    if !own.outside && own.occluding && !air_tile.outside {
        Some(enclosed_ambient_sample(s, solid, None))
    } else {
        Some(own.raw_sample())
    }
}

/// The presented-aware sample of a single air-side tile: `Hidden`
/// reads black, `Memorized` reads its (unsmoothed) presented sample,
/// `Visible` reads its raw sample. Smoothing callers that average
/// must use raw samples + a visibility decision instead — see
/// [`vertex_light`], which returns both.
pub fn air_side_sample<S: LightSampler + ?Sized>(s: &S, air: [i32; 3]) -> LightSample {
    let t = s.tile_light(air[0], air[1], air[2]);
    match t.visibility() {
        Visibility::Hidden => LightSample::BLACK,
        Visibility::Memorized => crate::mapping::presented_sample(t),
        Visibility::Visible => t.raw_sample(),
    }
}

/// Vertex light for one vertex of the face of `solid` in direction
/// `di`. `corner` selects the vertex: its two entries are `0` or `1`
/// along the face's in-plane axes (ordered as the axes appear, low
/// axis first) — e.g. for a `+X` face the in-plane axes are `y, z`,
/// so `corner = [0, 1]` is the low-y / high-z vertex.
///
/// Returns `(sample, visibility)`: for `Visible` faces `sample` is
/// the smoothed raw average (multiply the albedo by it); for
/// `Memorized` faces `sample` is the centre tile's presented sample
/// and the caller must *also* desaturate the albedo (see
/// `bake::shade_vertex` for the reference composition); for `Hidden`
/// the sample is black.
pub fn vertex_light<S: LightSampler + ?Sized>(
    s: &S,
    solid: [i32; 3],
    di: usize,
    corner: [i32; 2],
) -> (LightSample, Visibility) {
    let d = FACE_DIRS[di];
    let air = [solid[0] + d[0], solid[1] + d[1], solid[2] + d[2]];
    vertex_light_from_air(s, air, di, corner)
}

/// [`vertex_light`] starting from the air-side tile directly — the
/// form the mesh baker uses, since a mesh vertex knows its air tile
/// (solid tile + normal) more readily than the solid tile alone.
pub fn vertex_light_from_air<S: LightSampler + ?Sized>(
    s: &S,
    air: [i32; 3],
    di: usize,
    corner: [i32; 2],
) -> (LightSample, Visibility) {
    let centre = s.tile_light(air[0], air[1], air[2]);
    let vis = centre.visibility();
    if vis != Visibility::Visible {
        // No smoothing across the memory / hidden boundary (rule 2);
        // a visible face with a hidden air side takes the rule-4
        // own-tile fallback instead of black.
        if vis == Visibility::Hidden {
            let d = FACE_DIRS[di];
            let solid = [air[0] - d[0], air[1] - d[1], air[2] - d[2]];
            if let Some(sample) = visible_face_fallback(s, solid, air) {
                return (sample, Visibility::Visible);
            }
        }
        return (air_side_sample(s, air), vis);
    }
    let d = FACE_DIRS[di];
    let axis = axis_of(d);
    let in_plane: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
    // Reconstruct the vertex's grid corner from the face-local
    // corner, then delegate to the precise grid-corner form.
    let mut grid_corner = air;
    // The face plane sits between solid and air: along `axis` the
    // corner coordinate is air's coordinate when the face normal
    // points negative (face is air's low side) and air+1 when it
    // points positive (face is solid's high side = plane at solid+1).
    grid_corner[axis] = if d[axis] > 0 {
        air[axis]
    } else {
        air[axis] + 1
    };
    // Wait: for d>0, solid = air-1, plane = solid+1 = air. For d<0,
    // solid = air+1, plane = solid = air+1. Correct as written.
    for (k, &ax) in in_plane.iter().enumerate() {
        grid_corner[ax] = air[ax] + corner[k];
    }
    vertex_light_at_grid_corner(s, air, di, grid_corner)
}

/// Precise vertex light: `grid_corner` is the vertex position in
/// *tile-grid corner coordinates* (integers; tile `(x,y,z)` spans
/// corners `[x, x+1] x [y, y+1] x [z, z+1]`). The tiles touching the
/// vertex on the air side are, per in-plane axis, `corner-1` and
/// `corner` — intersected with the air side of the face plane.
/// This is the function the mesh baker calls.
pub fn vertex_light_at_grid_corner<S: LightSampler + ?Sized>(
    s: &S,
    air: [i32; 3],
    di: usize,
    grid_corner: [i32; 3],
) -> (LightSample, Visibility) {
    let centre = s.tile_light(air[0], air[1], air[2]);
    let vis = centre.visibility();
    if vis != Visibility::Visible {
        // Rule 4: a visible face with a hidden air side takes
        // its own tile's sample (or the enclosed ambient for a
        // sheltered shell facing sheltered hidden tiles)
        // instead of the black ceiling. No vertex averaging:
        // the hidden side contributes no samples to average.
        if vis == Visibility::Hidden {
            let d = FACE_DIRS[di];
            let solid = [air[0] - d[0], air[1] - d[1], air[2] - d[2]];
            if let Some(sample) = visible_face_fallback(s, solid, air) {
                return (sample, Visibility::Visible);
            }
        }
        return (air_side_sample(s, air), vis);
    }
    let d = FACE_DIRS[di];
    let axis = axis_of(d);
    let in_plane: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
    let mut samples: Vec<LightSample> = Vec::with_capacity(4);
    // Top/bottom faces (axis == z): average the 2x2 tiles touching
    // the vertex in the horizontal plane. Side faces: light does not
    // vary within a z-level (it is per-tile data), so averaging
    // "vertically" would mix *floors* — instead average only the 2
    // tiles touching the vertex along the horizontal in-plane axis,
    // at the air tile's own level.
    let offsets: Vec<[i32; 2]> = if axis == 2 {
        vec![[0, 0], [0, -1], [-1, 0], [-1, -1]]
    } else {
        vec![[0, 0], [-1, 0]]
    };
    for off in offsets {
        let mut p = air;
        p[in_plane[0]] = grid_corner[in_plane[0]] + off[0];
        if axis == 2 {
            p[in_plane[1]] = grid_corner[in_plane[1]] + off[1];
        }
        // For side faces in_plane[1] is z: keep the air tile's level.
        p[axis] = air[axis];
        let t = s.tile_light(p[0], p[1], p[2]);
        if t.occluding {
            continue; // a wall tile is never an air-side source
        }
        if t.visibility() != Visibility::Visible {
            continue; // hidden/memorized never bleed into visible
        }
        samples.push(t.raw_sample());
    }
    if samples.is_empty() {
        // The centre itself was filtered (cannot happen for a
        // non-occluding centre, but an occluding *air* tile means the
        // face is internal — fall back to the centre raw sample).
        return (centre.raw_sample(), vis);
    }
    (LightSample::average(&samples), vis)
}

/// Top-face vertex light for a floor tile: the air side is the tile
/// itself, in-plane axes are `x, y` at the tile's own z. Equivalent
/// to calling [`vertex_light_at_grid_corner`] with `di = 4 (+Z)` and
/// `air = tile`, provided the caller treats the slab's solid tile as
/// the tile *below* the airspace — for a floor slab there is no tile
/// below in light terms, so this helper encodes rule 3 directly:
/// average the tile and its horizontal neighbours touching the
/// vertex, skipping occluders/hidden/memorized mismatches.
pub fn top_face_vertex_light<S: LightSampler + ?Sized>(
    s: &S,
    tile: [i32; 3],
    grid_corner_xy: [i32; 2],
) -> (LightSample, Visibility) {
    let centre = s.tile_light(tile[0], tile[1], tile[2]);
    let vis = centre.visibility();
    if vis != Visibility::Visible {
        return (air_side_sample(s, tile), vis);
    }
    // Enclosed shell top (2026-12-24, Joey's call): a sheltered
    // occluding tile (a wall under its roof — explicit level
    // above or the implicit roof_result roof the cutaway removes
    // visually only) must not take its own lit value on its top
    // face. The game stamps shell tiles lit=BRIGHT (the opaque
    // tile takes its best lit face's light, the sunlit exterior
    // face), so own-tile sampling made the cutaway wall-top rim
    // glow at multiplier 1.0 against the room's LOW 0.28. The
    // top face under a roof follows the room: the enclosed
    // ambient of the sheltered non-occluding tiles around it.
    if !centre.outside && centre.occluding {
        return (enclosed_ambient_sample(s, tile, Some(grid_corner_xy)), vis);
    }
    let mut samples = Vec::with_capacity(4);
    for &ox in &[0, -1] {
        for &oy in &[0, -1] {
            let p = [grid_corner_xy[0] + ox, grid_corner_xy[1] + oy, tile[2]];
            let t = s.tile_light(p[0], p[1], p[2]);
            if t.occluding || t.visibility() != Visibility::Visible {
                continue;
            }
            // A sheltered top face never averages exterior
            // (outside) neighbours: sunlight does not leak across
            // the shell into the room's edge vertices.
            if !centre.outside && t.outside {
                continue;
            }
            samples.push(t.raw_sample());
        }
    }
    if samples.is_empty() {
        return (centre.raw_sample(), vis);
    }
    (LightSample::average(&samples), vis)
}

/// The enclosed ambient around a sheltered occluding tile: the
/// average raw sample of the visible, sheltered
/// (`outside == false`), non-occluding tiles touching the
/// vertex corner (or, with no corner, the tile's 4 neighbours).
/// The outer corner of a wall tile touches no room tile, so the
/// search widens to Chebyshev distance 2 from the tile before
/// giving up; the final fallback is the centre sample capped at
/// the LOW band top (0.28) — an enclosed top face with no room
/// tile in reach still must not read as sunlit. A lamp-lit room
/// keeps its level: the room tiles carry LIT and the average
/// follows them.
pub fn enclosed_ambient_sample<S: LightSampler + ?Sized>(
    s: &S,
    tile: [i32; 3],
    grid_corner_xy: Option<[i32; 2]>,
) -> LightSample {
    let collect = |positions: &[[i32; 3]]| -> Vec<LightSample> {
        positions
            .iter()
            .filter_map(|p| {
                let t = s.tile_light(p[0], p[1], p[2]);
                if t.occluding || t.outside || t.visibility() != Visibility::Visible {
                    None
                } else {
                    Some(t.raw_sample())
                }
            })
            .collect()
    };
    if let Some(corner) = grid_corner_xy {
        let touching: Vec<[i32; 3]> = [0, -1]
            .iter()
            .flat_map(|&ox| {
                [0, -1]
                    .iter()
                    .map(move |&oy| [corner[0] + ox, corner[1] + oy, tile[2]])
            })
            .collect();
        let samples = collect(&touching);
        if !samples.is_empty() {
            return LightSample::average(&samples);
        }
    }
    // Widen: every tile within Chebyshev 2 of the shell tile at
    // its own level (the room is at most a wall thickness away).
    let mut ring = Vec::with_capacity(24);
    for dy in -2..=2 {
        for dx in -2..=2 {
            if dx == 0 && dy == 0 {
                continue;
            }
            ring.push([tile[0] + dx, tile[1] + dy, tile[2]]);
        }
    }
    let samples = collect(&ring);
    if !samples.is_empty() {
        return LightSample::average(&samples);
    }
    let centre = s.tile_light(tile[0], tile[1], tile[2]).raw_sample();
    LightSample::new(centre.intensity.min(0.28), centre.tint)
}

/// Smoothed *tile-centre* light used by the per-block baker: the
/// tile's own sample averaged with its 4 horizontal neighbours under
/// the same skip rules (occluding / hidden / visibility-mismatched
/// neighbours never contribute). Vertical neighbours are not averaged
/// — z-levels are separate floors; mixing them would leak light
/// through ceilings. Note this centre form *can* soften a wall tile's
/// own colour toward a neighbouring room; that is precisely why the
/// per-vertex face path above is the precise one, and the doc in
/// `bake.rs` says so.
pub fn smoothed_tile_sample<S: LightSampler + ?Sized>(
    s: &S,
    tile: [i32; 3],
) -> (LightSample, Visibility) {
    let centre = s.tile_light(tile[0], tile[1], tile[2]);
    let vis = centre.visibility();
    if vis != Visibility::Visible {
        return (air_side_sample(s, tile), vis);
    }
    // Enclosed shell (see top_face_vertex_light): a sheltered
    // occluding tile's per-block colour follows the room, not
    // its own shell BRIGHT — otherwise the per-block bake keeps
    // the glowing rim the per-vertex bake fixed.
    if !centre.outside && centre.occluding {
        return (enclosed_ambient_sample(s, tile, None), vis);
    }
    let mut samples = vec![centre.raw_sample()];
    for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        let p = [tile[0] + d[0], tile[1] + d[1], tile[2]];
        let t = s.tile_light(p[0], p[1], p[2]);
        if t.occluding || t.visibility() != Visibility::Visible {
            continue;
        }
        if !centre.outside && t.outside {
            continue;
        }
        samples.push(t.raw_sample());
    }
    (LightSample::average(&samples), vis)
}
