//! Black-unseen background policy (Joey, 2026-12-24): the sky
//! box is for lighting and for a player who is outside. Where
//! the player cannot see, the background is black tiles, not
//! sky. Plan: `black-unseen-sky-policy-plan-2026-12-24.md`
//! (D1-D7 all recommended A).
//!
//! This module is the one shared implementation every renderer
//! consumes: the policy type, the per-tile classification grid,
//! the CPU oracle, the GPU uniform block, and the WGSL
//! classifier. It is deliberately separate from
//! [`crate::SkyUniforms`] — the frozen 128-byte sky block keeps
//! feeding geometry lighting (GI / sun / hemisphere / bake
//! ceilings) exactly as before; only the *background* colour
//! choice changes, and only here.
//!
//! Classification (D1, true per-tile ray classification): a
//! primary ray that misses all geometry is walked through the
//! classification grid (one class per game tile):
//!
//! - `Pass` — Visible or Memorized (D4: memorized gaps pass
//!   through; the ray may continue to sky).
//! - `Hidden` — `Visibility::Hidden` (BLANK / unknown lit /
//!   unseen). First Hidden tile traversed => black.
//! - `Enclosed` — cut-open building volume (footprint at the
//!   player's z, cut roof column above, wall-cut columns when
//!   that lane lands). Gaps inside a cut-open building read
//!   black even for a player outside looking in.
//!
//! Escape rule (player outside, Auto; horizon rule, Joey
//! fix-first 2026-12-24): sky only where the primary ray
//! genuinely escapes upward — heading up (`rd.z > 0`, above
//! the horizon) and crossing no Hidden/Enclosed tile. Every
//! downward or level ray that misses geometry is unknown
//! ground/tiles => black (D3), wherever it exits the grid:
//! the old side-exit-above-ground-plane sky painted a pale
//! frame/wall around the bubble edge outdoors. A level ray
//! (`rd.z == 0`) is black: the horizon line itself is
//! unknown tiles.
//!
//! Player inside (Auto) or `ForceBlack`: black immediately, no
//! grid walk (D2: no window exception — seen exterior geometry
//! still renders, only the background is black). `ForceSky`:
//! the legacy sky background, unchanged (D5 fixture default).
//!
//! Geometry always wins: raster paints the classified
//! background first and draws geometry over it; RT classifies
//! only on a primary miss. Hidden tiles produce no geometry
//! and never occlude seen geometry behind them.
//!
//! Coordinates: grid space (x east, y south in tile units;
//! z up in block units, one game level = `level_blocks`
//! blocks). The grid AABB is the light grid's x/y extent with
//! z clipped to the rendered levels.

use crate::mapping::Visibility;
use crate::LightGrid;

/// How the background is chosen for a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundMode {
    /// Live rule: sky only where the classification walk
    /// escapes, and only when the player is outside.
    Auto,
    /// Legacy sky background everywhere (fixture default, D5).
    #[default]
    ForceSky,
    /// Black background everywhere (capture/debug override).
    ForceBlack,
}

impl BackgroundMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "sky" => Some(Self::ForceSky),
            "black" => Some(Self::ForceBlack),
            _ => None,
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            Self::Auto => 0,
            Self::ForceSky => 1,
            Self::ForceBlack => 2,
        }
    }
}

/// The frame's background policy: mode plus the player facts
/// Auto needs. `player_tile` is the actual player tile (game
/// coords), never the camera target; `player_outside` is the
/// game's verdict (`TileLight.outside` = `is_outside &&
/// !is_roofed`) at that tile. Live seating derives both from
/// the wire scene; a live snapshot with no `outside[]` data
/// fails closed (`player_outside = false` => black).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackgroundPolicy {
    pub mode: BackgroundMode,
    pub player_tile: Option<[i32; 3]>,
    pub player_outside: bool,
}

impl Default for BackgroundPolicy {
    /// Fixture default (D5): legacy sky, no player facts.
    fn default() -> Self {
        Self {
            mode: BackgroundMode::ForceSky,
            player_tile: None,
            player_outside: false,
        }
    }
}

impl BackgroundPolicy {
    pub fn auto(player_tile: [i32; 3], player_outside: bool) -> Self {
        Self {
            mode: BackgroundMode::Auto,
            player_tile: Some(player_tile),
            player_outside,
        }
    }

    /// True when this policy can ever show sky this frame.
    /// Drives the raster clear colour (black when false).
    pub fn can_show_sky(&self) -> bool {
        match self.mode {
            BackgroundMode::ForceSky => true,
            BackgroundMode::ForceBlack => false,
            BackgroundMode::Auto => self.player_outside,
        }
    }

    /// The flip key for TAA reset / HW ring drain (D6): a hard
    /// flip on mode or inside/outside verdict. Grid-content
    /// changes alone are NOT a flip (they arrive every
    /// snapshot; resetting on them would kill live TAA).
    pub fn flip_key(&self) -> (u32, bool) {
        (self.mode.as_u32(), self.player_outside)
    }
}

/// One tile's background class. Stored one byte per tile on
/// the CPU, packed four per `u32` for the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TileClass {
    Pass = 0,
    Hidden = 1,
    Enclosed = 2,
}

/// The classification grid: dense per-tile classes over the
/// light grid's x/y extent and the rendered z levels, plus
/// the AABB facts the walk needs. `version` is a content hash
/// for GPU upload caching (grid rebuilds are per-frame cheap;
/// uploads happen only on change).
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundGrid {
    /// Game coords of tile (0,0,0) in the grid.
    pub origin: [i32; 3],
    /// Tile counts per axis.
    pub size: [u32; 3],
    /// Blocks per game level (z tile height in block units).
    pub level_blocks: f32,
    /// Grid AABB z base in absolute block units:
    /// `(origin_z - min_game_z) * level_blocks` — the same
    /// block-z space every renderer's ray origin uses.
    pub aabb_min_block_z: f32,
    /// Player ground plane in absolute block units:
    /// `(player_z - min_game_z) * level_blocks`. Retained in
    /// the uniform layout; the horizon rule no longer reads
    /// it (downward/level exits are black at any height).
    pub player_ground_block_z: f32,
    pub classes: Vec<u8>,
    pub version: u64,
}

impl BackgroundGrid {
    /// An empty grid (no tiles): the walk degenerates to the
    /// no-AABB rule. Used when a frame has no light grid.
    pub fn empty(level_blocks: f32) -> Self {
        Self {
            origin: [0, 0, 0],
            size: [0, 0, 0],
            level_blocks,
            aabb_min_block_z: 0.0,
            player_ground_block_z: 0.0,
            classes: Vec::new(),
            version: 0,
        }
    }

    pub fn class_at(&self, x: i32, y: i32, z: i32) -> TileClass {
        let (lx, ly, lz) = (
            x - self.origin[0],
            y - self.origin[1],
            z - self.origin[2],
        );
        if lx < 0
            || ly < 0
            || lz < 0
            || lx >= self.size[0] as i32
            || ly >= self.size[1] as i32
            || lz >= self.size[2] as i32
        {
            return TileClass::Pass;
        }
        match self.classes
            [((lz as u32 * self.size[1] + ly as u32) * self.size[0] + lx as u32) as usize]
        {
            1 => TileClass::Hidden,
            2 => TileClass::Enclosed,
            _ => TileClass::Pass,
        }
    }

    /// Pack classes four-per-u32 for the GPU storage buffer.
    /// Always at least one word so the buffer is never empty.
    pub fn packed(&self) -> Vec<u32> {
        let mut out = vec![0u32; self.classes.len().div_ceil(4).max(1)];
        for (i, &c) in self.classes.iter().enumerate() {
            out[i / 4] |= (c as u32) << ((i % 4) * 8);
        }
        out
    }

    fn compute_version(&mut self) {
        // FNV-1a over the shape + classes; enough to gate
        // uploads (a collision only skips one re-upload of a
        // same-shape grid, and the next snapshot re-hashes).
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |b: u8| {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for v in self
            .origin
            .iter()
            .copied()
            .chain(self.size.iter().map(|&s| s as i32))
        {
            for b in v.to_le_bytes() {
                mix(b);
            }
        }
        for &c in &self.classes {
            mix(c);
        }
        self.version = h;
    }
}

/// Build the classification grid from the frame's light grid.
///
/// - `visible_top_z`: highest rendered game level (the
///   cutaway top). Levels above it are not classified — the
///   walk exits through the grid top into sky, matching the
///   rendered world (cut-away roofs do not blacken the sky).
/// - `enclosed`: extra Enclosed tiles (cut-open building
///   volume), game coords. Enclosed wins over Pass but not
///   over Hidden (both read black; Hidden is the stronger
///   statement).
/// - `player_z`: the player's game level, for the ground
///   plane. Fixture Auto with no player passes the cutaway
///   level.
/// - `min_game_z`: the world's lowest game level; block z 0
///   sits at its base (the mesher/tree convention).
pub fn build_background_grid(
    light: &LightGrid,
    visible_top_z: i32,
    enclosed: &[[i32; 3]],
    player_z: i32,
    min_game_z: i32,
    level_blocks: f32,
) -> BackgroundGrid {
    // Clip the bottom to one level below the player: a ray
    // that reaches below the player's ground plane heading
    // down is unknown ground (black) whatever class it
    // crosses there, so deeper levels cannot change the
    // verdict — and the full bubble is 21 levels deep.
    // (Slice-5 measurement: unclipped build+pack was
    // ~40 ms/frame in a debug build at 132x132x12.)
    let bottom = light.origin[2].max(player_z - 1);
    let origin = [light.origin[0], light.origin[1], bottom];
    let top = visible_top_z.min(light.origin[2] + light.size[2] as i32 - 1);
    let size_z = (top - origin[2] + 1).max(0) as u32;
    let size = [light.size[0] as u32, light.size[1] as u32, size_z];
    let mut classes = vec![TileClass::Pass as u8; (size[0] * size[1] * size[2]) as usize];
    for z in 0..size[2] as i32 {
        for y in 0..size[1] as i32 {
            for x in 0..size[0] as i32 {
                let t = light.get(origin[0] + x, origin[1] + y, origin[2] + z);
                if t.visibility() == Visibility::Hidden {
                    classes[((z as u32 * size[1] + y as u32) * size[0] + x as u32) as usize] =
                        TileClass::Hidden as u8;
                }
            }
        }
    }
    for &[x, y, z] in enclosed {
        let (lx, ly, lz) = (x - origin[0], y - origin[1], z - origin[2]);
        if lx >= 0
            && ly >= 0
            && lz >= 0
            && lx < size[0] as i32
            && ly < size[1] as i32
            && lz < size[2] as i32
        {
            let i = ((lz as u32 * size[1] + ly as u32) * size[0] + lx as u32) as usize;
            if classes[i] == TileClass::Pass as u8 {
                classes[i] = TileClass::Enclosed as u8;
            }
        }
    }
    let mut grid = BackgroundGrid {
        origin,
        size,
        level_blocks,
        aabb_min_block_z: (origin[2] - min_game_z) as f32 * level_blocks,
        player_ground_block_z: (player_z - min_game_z) as f32 * level_blocks,
        classes,
        version: 0,
    };
    grid.compute_version();
    grid
}

/// First-person classification grid (plan Phase 1, item 4):
/// sky for upward rays crossing no `Hidden` tile, indoors or
/// out; level/downward misses black. The caller seats the
/// policy as `Auto` with `player_outside = true` (the FP
/// rule has no inside/outside gate — real roofs occlude, so
/// an indoor upward ray that escapes through a window or a
/// missing roof legitimately reaches sky), and this grid
/// carries the `Hidden` classes the walk must not cross.
///
/// Differences from [`build_background_grid`] (the orbit
/// grid, unchanged):
/// - No `Enclosed` class: nothing is cut open in FP, so no
///   cut-open volume needs blackening.
/// - A `Hidden` tile ABOVE the player that the game marks
///   `outside` is Pass, not Hidden: it is unseen outdoor air,
///   which the FP scene policy leaves empty (item 3 — do not
///   black out the sky). A `Hidden` tile above that is NOT
///   outside (enclosed/roofed volume above, e.g. an unseen
///   upper storey) stays Hidden: an upward ray escaping
///   through where its roof slab is missing reads black, not
///   sky. Where the slab exists it is geometry and occludes
///   before the background is ever classified.
/// - `Hidden` at/below the player stays Hidden (the black
///   volume / black floor geometry occludes first; the class
///   is the backstop for rays over/around it).
/// - The classified z range is the ±1 window around the
///   player (clipped to the light grid), matching the stored
///   snapshot window the FP build keeps whole.
pub fn build_background_grid_fp(
    light: &LightGrid,
    player_z: i32,
    min_game_z: i32,
    level_blocks: f32,
) -> BackgroundGrid {
    let bottom = light.origin[2].max(player_z - 1);
    let top = (player_z + 1).min(light.origin[2] + light.size[2] as i32 - 1);
    let origin = [light.origin[0], light.origin[1], bottom];
    let size_z = (top - origin[2] + 1).max(0) as u32;
    let size = [light.size[0] as u32, light.size[1] as u32, size_z];
    let mut classes = vec![TileClass::Pass as u8; (size[0] * size[1] * size[2]) as usize];
    for z in 0..size[2] as i32 {
        let game_z = origin[2] + z;
        for y in 0..size[1] as i32 {
            for x in 0..size[0] as i32 {
                let t = light.get(origin[0] + x, origin[1] + y, game_z);
                if t.visibility() != Visibility::Hidden {
                    continue;
                }
                // Unseen outdoor air above the player: empty
                // by policy, so the walk passes to sky.
                if game_z > player_z && t.outside {
                    continue;
                }
                classes[((z as u32 * size[1] + y as u32) * size[0] + x as u32) as usize] =
                    TileClass::Hidden as u8;
            }
        }
    }
    let mut grid = BackgroundGrid {
        origin,
        size,
        level_blocks,
        aabb_min_block_z: (origin[2] - min_game_z) as f32 * level_blocks,
        player_ground_block_z: (player_z - min_game_z) as f32 * level_blocks,
        classes,
        version: 0,
    };
    grid.compute_version();
    grid
}

/// The GPU uniform block for the classifier. Separate from
/// `SkyUniforms` (frozen); 64 bytes, four vec4 rows.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackgroundUniforms {
    /// mode (0 auto / 1 sky / 2 black), player_outside,
    /// grid size x, grid size y (as u32 in f32 rows? no —
    /// kept as u32 fields; WGSL mirrors this layout).
    pub mode: u32,
    pub player_outside: u32,
    pub size_x: u32,
    pub size_y: u32,
    pub size_z: u32,
    pub _pad0: u32,
    pub level_blocks: f32,
    pub player_ground_block_z: f32,
    /// Grid AABB min in grid space (x/y tile units, z block
    /// units): origin x, origin y, 0 (z is origin-relative),
    /// unused.
    pub aabb_min: [f32; 4],
    /// Grid AABB max: origin+size x/y, size_z*level_blocks, 0.
    pub aabb_max: [f32; 4],
}

impl BackgroundUniforms {
    pub fn new(policy: &BackgroundPolicy, grid: &BackgroundGrid) -> Self {
        Self {
            mode: policy.mode.as_u32(),
            player_outside: policy.player_outside as u32,
            size_x: grid.size[0],
            size_y: grid.size[1],
            size_z: grid.size[2],
            _pad0: 0,
            level_blocks: grid.level_blocks,
            player_ground_block_z: grid.player_ground_block_z,
            aabb_min: [
                grid.origin[0] as f32,
                grid.origin[1] as f32,
                grid.aabb_min_block_z,
                0.0,
            ],
            aabb_max: [
                (grid.origin[0] + grid.size[0] as i32) as f32,
                (grid.origin[1] + grid.size[1] as i32) as f32,
                grid.aabb_min_block_z + grid.size[2] as f32 * grid.level_blocks,
                0.0,
            ],
        }
    }

    /// Four u32 rows (64 bytes) for `queue.write_buffer` —
    /// the lighting crate stays bytemuck-free like
    /// `SkyUniforms::as_rows`.
    pub fn as_rows(&self) -> [[u32; 4]; 4] {
        [
            [self.mode, self.player_outside, self.size_x, self.size_y],
            [
                self.size_z,
                self._pad0,
                self.level_blocks.to_bits(),
                self.player_ground_block_z.to_bits(),
            ],
            self.aabb_min.map(f32::to_bits),
            self.aabb_max.map(f32::to_bits),
        ]
    }

    /// The no-grid default: ForceSky (legacy background).
    pub fn force_sky() -> Self {
        Self::new(
            &BackgroundPolicy::default(),
            &BackgroundGrid::empty(3.0),
        )
    }
}

/// CPU oracle: classify one primary ray. `ro`/`rd` in grid
/// space (x east, y south tile units; z up block units,
/// absolute block z). Returns true
/// for sky, false for black. The WGSL classifier mirrors
/// this exactly; gates compare GPU output against it.
pub fn classify_background(
    policy: &BackgroundPolicy,
    grid: &BackgroundGrid,
    ro: [f32; 3],
    rd: [f32; 3],
) -> bool {
    match policy.mode {
        BackgroundMode::ForceSky => return true,
        BackgroundMode::ForceBlack => return false,
        BackgroundMode::Auto => {
            if !policy.player_outside {
                return false;
            }
        }
    }
    let u = BackgroundUniforms::new(policy, grid);
    classify_walk(grid, &u, ro, rd)
}

fn classify_walk(grid: &BackgroundGrid, u: &BackgroundUniforms, ro: [f32; 3], rd: [f32; 3]) -> bool {
    let bmin = [u.aabb_min[0], u.aabb_min[1], u.aabb_min[2]];
    let bmax = [u.aabb_max[0], u.aabb_max[1], u.aabb_max[2]];
    if grid.size.iter().any(|&s| s == 0) {
        return rd[2] > 0.0;
    }
    // Slab test against the grid AABB.
    let mut t_enter = 0.0f32;
    let mut t_exit = f32::INFINITY;
    let mut exit_axis = 3usize;
    for axis in 0..3 {
        if rd[axis].abs() < 1e-9 {
            if ro[axis] < bmin[axis] || ro[axis] > bmax[axis] {
                return rd[2] > 0.0;
            }
        } else {
            let inv = 1.0 / rd[axis];
            let mut t0 = (bmin[axis] - ro[axis]) * inv;
            let mut t1 = (bmax[axis] - ro[axis]) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            if t0 > t_enter {
                t_enter = t0;
            }
            if t1 < t_exit {
                t_exit = t1;
                exit_axis = axis;
            }
        }
    }
    if t_exit < t_enter.max(0.0) {
        // Never enters: up is sky, down is unknown ground.
        return rd[2] > 0.0;
    }
    // DDA over tiles (x/y size 1, z size level_blocks).
    let cell = [1.0f32, 1.0, grid.level_blocks];
    let start = [
        ro[0] + rd[0] * t_enter.max(0.0),
        ro[1] + rd[1] * t_enter.max(0.0),
        ro[2] + rd[2] * t_enter.max(0.0),
    ];
    let mut tile = [0i32; 3];
    let mut step = [0i32; 3];
    let mut t_max = [f32::INFINITY; 3];
    let mut t_delta = [f32::INFINITY; 3];
    for axis in 0..3 {
        let local = (start[axis] - bmin[axis]) / cell[axis];
        tile[axis] = (local.floor() as i32).clamp(0, grid.size[axis] as i32 - 1);
        if rd[axis] > 1e-9 {
            step[axis] = 1;
            let boundary = bmin[axis] + (tile[axis] + 1) as f32 * cell[axis];
            t_max[axis] = t_enter.max(0.0) + (boundary - start[axis]) / rd[axis];
            t_delta[axis] = cell[axis] / rd[axis];
        } else if rd[axis] < -1e-9 {
            step[axis] = -1;
            let boundary = bmin[axis] + tile[axis] as f32 * cell[axis];
            t_max[axis] = t_enter.max(0.0) + (boundary - start[axis]) / rd[axis];
            t_delta[axis] = -cell[axis] / rd[axis];
        }
    }
    // Bounded walk: at most size_x+size_y+size_z steps.
    let max_steps = grid.size[0] + grid.size[1] + grid.size[2] + 3;
    for _ in 0..max_steps {
        let class = grid.classes
            [((tile[2] as u32 * grid.size[1] + tile[1] as u32) * grid.size[0] + tile[0] as u32)
                as usize];
        if class != TileClass::Pass as u8 {
            return false;
        }
        // Advance along the nearest boundary.
        let axis = if t_max[0] <= t_max[1] && t_max[0] <= t_max[2] {
            0
        } else if t_max[1] <= t_max[2] {
            1
        } else {
            2
        };
        if t_max[axis] > t_exit {
            break;
        }
        tile[axis] += step[axis];
        t_max[axis] += t_delta[axis];
        if tile[axis] < 0 || tile[axis] >= grid.size[axis] as i32 {
            // Exited the grid on this axis.
            return exit_is_sky(rd);
        }
    }
    // Walk exhausted inside Pass tiles: the horizon rule
    // decides (exit_axis only picks where, not the colour).
    let _ = exit_axis;
    exit_is_sky(rd)
}

fn exit_is_sky(rd: [f32; 3]) -> bool {
    // Horizon rule: only an upward ray escapes to sky. Top
    // exits imply rd.z > 0 and bottom exits rd.z < 0, so one
    // test covers every exit face; downward/level side exits
    // are unknown tiles (black), not a sky frame.
    rd[2] > 0.0
}

/// WGSL classifier shared by raster / SW RT / HW RT. The
/// including shader must declare, before this string:
///
/// ```wgsl
/// @group(G) @binding(B) var<uniform> bg_u: BackgroundUniforms;
/// @group(G) @binding(B+1) var<storage, read> bg_grid: array<u32>;
/// ```
///
/// (struct comes from this string, so declarations use it via
/// WGSL's module-scope forward reference — verified by the
/// renderer gates' pipeline creation.)
pub const BACKGROUND_WGSL: &str = r#"
struct BackgroundUniforms {
    mode: u32,
    player_outside: u32,
    size_x: u32,
    size_y: u32,
    size_z: u32,
    _pad0: u32,
    level_blocks: f32,
    player_ground_block_z: f32,
    aabb_min: vec4<f32>,
    aabb_max: vec4<f32>,
};

fn bg_class_at(tile: vec3<i32>) -> u32 {
    let idx = (u32(tile.z) * bg_u.size_y + u32(tile.y)) * bg_u.size_x + u32(tile.x);
    let word = bg_grid[idx / 4u];
    return (word >> ((idx % 4u) * 8u)) & 0xffu;
}

fn bg_exit_is_sky(rd: vec3<f32>) -> bool {
    // Horizon rule (mirror of exit_is_sky): only an upward
    // ray escapes to sky; downward/level exits are black.
    return rd.z > 0.0;
}

// True = sky background, false = black. Mirror of
// lighting::background::classify_background. ro/rd in grid
// space (x east, y south tiles; z up absolute blocks).
fn bg_is_sky(ro: vec3<f32>, rd: vec3<f32>) -> bool {
    if bg_u.mode == 1u {
        return true;
    }
    if bg_u.mode == 2u || bg_u.player_outside == 0u {
        return false;
    }
    if bg_u.size_x == 0u || bg_u.size_y == 0u || bg_u.size_z == 0u {
        return rd.z > 0.0;
    }
    let bmin = bg_u.aabb_min.xyz;
    let bmax = bg_u.aabb_max.xyz;
    var t_enter = 0.0;
    var t_exit = 1e30;
    var exit_axis = 2u;
    for (var axis = 0u; axis < 3u; axis++) {
        let r = rd[axis];
        if abs(r) < 1e-9 {
            if ro[axis] < bmin[axis] || ro[axis] > bmax[axis] {
                return rd.z > 0.0;
            }
        } else {
            let inv = 1.0 / r;
            var t0 = (bmin[axis] - ro[axis]) * inv;
            var t1 = (bmax[axis] - ro[axis]) * inv;
            if t0 > t1 {
                let tmp = t0;
                t0 = t1;
                t1 = tmp;
            }
            t_enter = max(t_enter, t0);
            if t1 < t_exit {
                t_exit = t1;
                exit_axis = axis;
            }
        }
    }
    if t_exit < max(t_enter, 0.0) {
        return rd.z > 0.0;
    }
    let t_start = max(t_enter, 0.0);
    let start = ro + rd * t_start;
    let cell = vec3<f32>(1.0, 1.0, bg_u.level_blocks);
    let size = vec3<i32>(i32(bg_u.size_x), i32(bg_u.size_y), i32(bg_u.size_z));
    var tile = vec3<i32>(0, 0, 0);
    var step = vec3<i32>(0, 0, 0);
    var t_max = vec3<f32>(1e30, 1e30, 1e30);
    var t_delta = vec3<f32>(1e30, 1e30, 1e30);
    for (var axis = 0u; axis < 3u; axis++) {
        let local = (start[axis] - bmin[axis]) / cell[axis];
        tile[axis] = clamp(i32(floor(local)), 0, size[axis] - 1);
        if rd[axis] > 1e-9 {
            step[axis] = 1;
            let boundary = bmin[axis] + f32(tile[axis] + 1) * cell[axis];
            t_max[axis] = t_start + (boundary - start[axis]) / rd[axis];
            t_delta[axis] = cell[axis] / rd[axis];
        } else if rd[axis] < -1e-9 {
            step[axis] = -1;
            let boundary = bmin[axis] + f32(tile[axis]) * cell[axis];
            t_max[axis] = t_start + (boundary - start[axis]) / rd[axis];
            t_delta[axis] = -cell[axis] / rd[axis];
        }
    }
    let max_steps = bg_u.size_x + bg_u.size_y + bg_u.size_z + 3u;
    for (var i = 0u; i < max_steps; i++) {
        if bg_class_at(tile) != 0u {
            return false;
        }
        var axis = 0u;
        if t_max[0] <= t_max[1] && t_max[0] <= t_max[2] {
            axis = 0u;
        } else if t_max[1] <= t_max[2] {
            axis = 1u;
        } else {
            axis = 2u;
        }
        if t_max[axis] > t_exit {
            break;
        }
        tile[axis] += step[axis];
        t_max[axis] += t_delta[axis];
        if tile[axis] < 0 || tile[axis] >= size[axis] {
            return bg_exit_is_sky(rd);
        }
    }
    _ = exit_axis;
    return bg_exit_is_sky(rd);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TileLight;
    use proto::LitLevel;

    fn tile(lit: LitLevel, seen: u8) -> TileLight {
        TileLight::new(lit, seen)
    }

    /// 10x10x2 grid, all Visible, origin (0,0,0), player z 0.
    fn open_grid() -> (LightGrid, BackgroundGrid) {
        let mut light = LightGrid::new([0, 0, 0], [10, 10, 2]);
        for z in 0..2 {
            for y in 0..10 {
                for x in 0..10 {
                    light.set(x, y, z, tile(LitLevel::BRIGHT, 1));
                }
            }
        }
        let grid = build_background_grid(&light, 1, &[], 0, 0, 3.0);
        (light, grid)
    }

    fn auto_outside() -> BackgroundPolicy {
        BackgroundPolicy::auto([5, 5, 0], true)
    }

    #[test]
    fn inside_is_black_everywhere() {
        let (_, grid) = open_grid();
        let inside = BackgroundPolicy::auto([5, 5, 0], false);
        for rd in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.5], [0.0, 1.0, -1.0]] {
            assert!(!classify_background(&inside, &grid, [5.5, 5.5, 1.5], rd));
        }
    }

    #[test]
    fn force_modes_ignore_grid() {
        let (_, grid) = open_grid();
        assert!(classify_background(
            &BackgroundPolicy::default(),
            &grid,
            [5.5, 5.5, 1.5],
            [0.0, 0.0, -1.0]
        ));
        let black = BackgroundPolicy {
            mode: BackgroundMode::ForceBlack,
            ..Default::default()
        };
        assert!(!classify_background(&black, &grid, [5.5, 5.5, 1.5], [0.0, 0.0, 1.0]));
    }

    #[test]
    fn outside_escape_up_is_sky() {
        let (_, grid) = open_grid();
        // Straight up through Pass tiles exits the top.
        assert!(classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [0.0, 0.0, 1.0]));
        // Shallow up exits a side heading above the horizon.
        assert!(classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.2]));
    }

    #[test]
    fn outside_hidden_tile_is_black() {
        let (mut light, _) = open_grid();
        light.set(7, 5, 0, tile(LitLevel::BLANK, 0));
        let grid = build_background_grid(&light, 1, &[], 0, 0, 3.0);
        // Ray east through the Hidden tile at x=7.
        assert!(!classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.0]));
        // Ray west-up never touches it: upward escape is sky.
        assert!(classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [-1.0, 0.0, 0.1]));
    }

    #[test]
    fn outside_unknown_ground_is_black() {
        let (_, grid) = open_grid();
        // Downward ray exits the bottom.
        assert!(!classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [0.3, 0.0, -1.0]));
        // Shallow down exits the side below the player's
        // ground plane (player on z=1, ground block z=3).
        let (light, _) = open_grid();
        let grid = build_background_grid(&light, 1, &[], 1, 0, 3.0);
        assert!(!classify_background(&auto_outside(), &grid, [9.5, 5.5, 3.1], [1.0, 0.0, -0.5]));
    }

    #[test]
    fn enclosed_cutaway_is_black() {
        let (light, _) = open_grid();
        let grid = build_background_grid(&light, 1, &[[7, 5, 0], [7, 5, 1]], 0, 0, 3.0);
        assert_eq!(grid.class_at(7, 5, 0), TileClass::Enclosed);
        assert!(!classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.0]));
    }

    #[test]
    fn memorized_passes_through() {
        let (mut light, _) = open_grid();
        light.set(7, 5, 0, tile(LitLevel::MEMORIZED, 0));
        light.set(7, 5, 1, tile(LitLevel::MEMORIZED, 0));
        let grid = build_background_grid(&light, 1, &[], 0, 0, 3.0);
        assert_eq!(grid.class_at(7, 5, 0), TileClass::Pass);
        assert!(classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.1]));
    }

    #[test]
    fn unseen_seen_zero_is_hidden() {
        let (mut light, _) = open_grid();
        light.set(7, 5, 0, tile(LitLevel::BRIGHT, 0));
        let grid = build_background_grid(&light, 1, &[], 0, 0, 3.0);
        assert_eq!(grid.class_at(7, 5, 0), TileClass::Hidden);
    }

    #[test]
    fn no_aabb_rays_follow_direction() {
        let (_, grid) = open_grid();
        // Eye far outside the grid, ray missing it entirely.
        assert!(classify_background(&auto_outside(), &grid, [50.0, 5.5, 1.5], [0.0, 0.0, 1.0]));
        assert!(!classify_background(&auto_outside(), &grid, [50.0, 5.5, 1.5], [0.0, 0.0, -1.0]));
        // Empty grid degenerates the same way.
        let empty = BackgroundGrid::empty(3.0);
        assert!(classify_background(&auto_outside(), &empty, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
        assert!(!classify_background(&auto_outside(), &empty, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]));
    }

    #[test]
    fn pitch_extremes() {
        let (_, grid) = open_grid();
        // Near-vertical down (pitch 85 looking down): black.
        assert!(!classify_background(&auto_outside(), &grid, [5.5, 5.5, 20.0], [0.09, 0.0, -1.0]));
        // Near-vertical up: sky.
        assert!(classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [0.09, 0.0, 1.0]));
        // Horizontal (horizon line): unknown tiles, black.
        assert!(!classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.0]));
    }

    #[test]
    fn horizon_rule_downward_side_exit_above_ground_is_black() {
        // The outdoor sky-frame case (Joey fix-first,
        // 2026-12-24): a downward primary ray side-exiting
        // well above the player's ground plane used to paint
        // sky, reading as a pale wall around the bubble edge.
        // Unknown tiles beyond the bubble are black; sky is
        // only where the ray genuinely escapes upward.
        let (_, grid) = open_grid();
        assert!(!classify_background(
            &auto_outside(),
            &grid,
            [5.5, 5.5, 5.0],
            [1.0, 0.0, -0.2]
        ));
        // Rooftop: player on z=1 (ground block z=3), downward
        // background over the roof edge is black too.
        let (light, _) = open_grid();
        let grid = build_background_grid(&light, 1, &[], 1, 0, 3.0);
        assert!(!classify_background(
            &auto_outside(),
            &grid,
            [5.5, 5.5, 5.5],
            [1.0, 0.0, -0.2]
        ));
    }

    #[test]
    fn horizon_rule_level_ray_is_black() {
        // rd.z == 0 exactly: the horizon line itself is
        // unknown tiles, not sky.
        let (_, grid) = open_grid();
        assert!(!classify_background(
            &auto_outside(),
            &grid,
            [5.5, 5.5, 1.5],
            [1.0, 0.0, 0.0]
        ));
        assert!(!classify_background(
            &auto_outside(),
            &grid,
            [50.0, 5.5, 1.5],
            [1.0, 0.0, 0.0]
        ));
    }

    #[test]
    fn horizon_rule_upward_escape_is_sky() {
        let (_, grid) = open_grid();
        // Upward side exit (the pitch-20 sky strip).
        assert!(classify_background(
            &auto_outside(),
            &grid,
            [5.5, 5.5, 1.5],
            [1.0, 0.0, 0.2]
        ));
        // Upward top exit.
        assert!(classify_background(
            &auto_outside(),
            &grid,
            [5.5, 5.5, 1.5],
            [0.2, 0.0, 1.0]
        ));
    }

    #[test]
    fn horizon_rule_upward_through_hidden_or_enclosed_is_black() {
        let (mut light, _) = open_grid();
        light.set(7, 5, 0, tile(LitLevel::BLANK, 0));
        let grid = build_background_grid(&light, 1, &[], 0, 0, 3.0);
        assert!(!classify_background(
            &auto_outside(),
            &grid,
            [5.5, 5.5, 1.5],
            [1.0, 0.0, 0.1]
        ));
        let (light, _) = open_grid();
        let grid = build_background_grid(&light, 1, &[[7, 5, 0]], 0, 0, 3.0);
        assert!(!classify_background(
            &auto_outside(),
            &grid,
            [5.5, 5.5, 1.5],
            [1.0, 0.0, 0.1]
        ));
    }

    #[test]
    fn visible_top_clips_grid() {
        let (light, _) = open_grid();
        // Cutaway top z=0: only one level classified; up exits.
        let grid = build_background_grid(&light, 0, &[], 0, 0, 3.0);
        assert_eq!(grid.size[2], 1);
        assert!(classify_background(&auto_outside(), &grid, [5.5, 5.5, 1.5], [0.0, 0.0, 1.0]));
    }

    #[test]
    fn packed_roundtrip() {
        let (mut light, _) = open_grid();
        light.set(1, 0, 0, tile(LitLevel::BLANK, 0));
        let grid = build_background_grid(&light, 1, &[[2, 0, 0]], 0, 0, 3.0);
        let packed = grid.packed();
        let class = |i: usize| (packed[i / 4] >> ((i % 4) * 8)) & 0xff;
        assert_eq!(class(1), TileClass::Hidden as u32);
        assert_eq!(class(2), TileClass::Enclosed as u32);
        assert_eq!(class(0), TileClass::Pass as u32);
    }

    #[test]
    fn grid_build_perf_full_bubble() {
        // Slice-5 measurement (print only): full 132x132x21
        // bubble classification build + pack, the per-frame
        // CPU cost when the player is outside.
        let mut light = LightGrid::new([-66, -66, -10], [132, 132, 21]);
        for z in -10..11 {
            for y in -66..66 {
                for x in -66..66 {
                    light.set(x, y, z, tile(LitLevel::BRIGHT, 1));
                }
            }
        }
        let t0 = std::time::Instant::now();
        let mut total = 0u64;
        for _ in 0..20 {
            let grid = build_background_grid(&light, 1, &[], 0, -10, 3.0);
            total = total.wrapping_add(grid.version);
            std::hint::black_box(grid.packed());
        }
        let per = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;
        println!("background grid build+pack (132x132 bubble, clipped): {per:.3} ms/frame (checksum {total})");
    }

    /// FP policy as the engine seats it: Auto, outside gate
    /// forced open (real roofs occlude instead).
    fn fp_policy() -> BackgroundPolicy {
        BackgroundPolicy::auto([5, 5, 0], true)
    }

    #[test]
    fn fp_upward_sky_level_and_down_black() {
        let (light, _) = open_grid();
        let grid = build_background_grid_fp(&light, 0, 0, 3.0);
        // Upward, indoors or out (no outside gate): sky.
        assert!(classify_background(&fp_policy(), &grid, [5.5, 5.5, 1.5], [0.0, 0.0, 1.0]));
        assert!(classify_background(&fp_policy(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.2]));
        // Level and downward misses: black.
        assert!(!classify_background(&fp_policy(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.0]));
        assert!(!classify_background(&fp_policy(), &grid, [5.5, 5.5, 1.5], [0.3, 0.0, -1.0]));
    }

    #[test]
    fn fp_hidden_at_player_z_blackens_upward_crossing() {
        let (mut light, _) = open_grid();
        light.set(7, 5, 0, tile(LitLevel::BLANK, 0));
        let grid = build_background_grid_fp(&light, 0, 0, 3.0);
        assert_eq!(grid.class_at(7, 5, 0), TileClass::Hidden);
        // Shallow-up ray crossing the Hidden tile: black.
        assert!(!classify_background(&fp_policy(), &grid, [5.5, 5.5, 1.5], [1.0, 0.0, 0.1]));
        // Upward ray missing it: sky.
        assert!(classify_background(&fp_policy(), &grid, [5.5, 5.5, 1.5], [-1.0, 0.0, 0.1]));
    }

    #[test]
    fn fp_unseen_outside_air_above_passes_enclosed_above_blackens() {
        // Hidden + outside above: unseen outdoor air, left
        // empty by the scene policy — Pass, sky through it.
        let (mut light, _) = open_grid();
        light.set(7, 5, 1, tile(LitLevel::BLANK, 0).outside(true));
        let grid = build_background_grid_fp(&light, 0, 0, 3.0);
        assert_eq!(grid.class_at(7, 5, 1), TileClass::Pass);
        assert!(classify_background(&fp_policy(), &grid, [5.5, 5.5, 2.5], [1.0, 0.0, 0.5]));
        // Hidden + not outside above: enclosed unseen volume
        // — an upward ray through it reads black.
        let (mut light, _) = open_grid();
        light.set(7, 5, 1, tile(LitLevel::BLANK, 0).outside(false));
        let grid = build_background_grid_fp(&light, 0, 0, 3.0);
        assert_eq!(grid.class_at(7, 5, 1), TileClass::Hidden);
        assert!(!classify_background(&fp_policy(), &grid, [5.5, 5.5, 2.5], [1.0, 0.0, 0.5]));
    }

    #[test]
    fn uniforms_layout_is_64_bytes() {
        assert_eq!(std::mem::size_of::<BackgroundUniforms>(), 64);
    }
}
