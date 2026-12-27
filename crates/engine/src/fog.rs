//! Volumetric fog spike (slice 0b, plan
//! `volumetric-fog-plan-2026-12-26` §7, Joey 2026-12-26:
//! "Implement this plan"; D1 architecture deferred to this
//! spike, D3 default Off, D4 no temporal, D5 weather +
//! sun/moon + emitter beams). THROWAWAY SPIKE CODE: two
//! variants behind one switch so Joey can call D1 on
//! evidence —
//!
//! - [`FogMode::WorldGrid`]: world-aligned grid, 2x2 cells
//!   per tile, 8 layers of 0.5 tile over a 0..4 slab
//!   (plan §7.2), compute light injection, half-resolution
//!   per-pixel march, depth/class-aware upsample.
//! - [`FogMode::Froxel`]: minimal camera-frustum froxel
//!   grid (8px tiles, 64 exponential slices, plan §5),
//!   same density/masks/injection as far as the layout
//!   allows, front-to-back integration in compute,
//!   trilinear composite lookup.
//!
//! Both share: the per-tile truth classification (plan
//! §7.3 cell mask + surface mask), CPU 2D emitter
//! shadowcasting (§7.5), the shared emitter falloff
//! (`lighting::EMITTER_WGSL`), and the composite surface
//! mask. Fog-off is byte-identical: the pass does not run
//! and allocates nothing.
//!
//! Placement deviation from plan §7.1, with evidence: the
//! composite runs after fields/billboards/effect-quads
//! (still after GTAO, before look cursor / FSR upscale /
//! post / TAA), not immediately after GTAO. Reason
//! (slice-0 check): fields and blended billboards write
//! no depth (`depth_write_enabled: false` in
//! `crates/fx/src/passes.rs` and the billboard blend
//! pipeline), so at the §7.1 slot there is no per-pixel
//! depth to fog them by; the plan's §7.6 answer is an
//! in-shader march inside the fx/billboard passes, which
//! is slice-1 work. The spike instead fogs the composed
//! frame by its final depth: world and cutout billboards
//! (depth-writing) fog by their own depth exactly;
//! fields and blended billboards fog by the depth behind
//! them (over-fogged — a named spike mismatch).
//!
//! Coordinate space ("fog space"): x east tiles, y south
//! tiles, h tiles above the player level's floor-slab
//! top. One storey = 1.0 h (the mesher's 3-block level
//! with 2 blocks of headroom maps slab-top to slab-top).
//! Emitter game-space z (level + fraction) maps to
//! h = z - player_z exactly, matching
//! `lighting::world_height_for_game_z`.
//!
//! Every numeric below marked AD is an ASSISTANT DEFAULT,
//! provisional until Joey's capture review (plan §11).

use crate::camera::OrbitCamera;
use crate::capture::CaptureArgs;
use crate::render::CAPTURE_FORMAT;

// ---------------------------------------------------------------------
// Settings (spike switch; slice 2 productises into Options)
// ---------------------------------------------------------------------

/// Which spike variant runs. Default Off (plan D3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FogMode {
    #[default]
    Off,
    WorldGrid,
    Froxel,
}

impl FogMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Self::Off),
            "world" => Some(Self::WorldGrid),
            "froxel" => Some(Self::Froxel),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::WorldGrid => "world",
            Self::Froxel => "froxel",
        }
    }
}

/// Spike fog settings seated on `CaptureArgs`. The CLI /
/// env (`--fog`, `CDDA_VOXEL_FOG`) seat these in `main`;
/// `render_frame` is pure in this field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogSettings {
    pub mode: FogMode,
    /// Multiplier on the calibrated volume extinction
    /// (capture sweep knob). AD default 1.0.
    pub sigma_scale: f32,
    /// Emitter beam scattering strength, independent of
    /// extinction (plan §7.4 art control). AD default
    /// [`BEAM_STRENGTH`].
    pub beam_strength: f32,
    /// Poll-wait and record the pass wall time in
    /// `FrameStats::fog_ms` (spike instrumentation for
    /// captures/gates; off in the live loop).
    pub measure: bool,
}

impl Default for FogSettings {
    fn default() -> Self {
        Self {
            mode: FogMode::Off,
            sigma_scale: 1.0,
            beam_strength: BEAM_STRENGTH,
            measure: false,
        }
    }
}

// ---------------------------------------------------------------------
// AD constants (assistant defaults, plan §7 — Joey's to flip)
// ---------------------------------------------------------------------

/// AD: clear-weather base extinction (1/tile). Small: the
/// beam term carries clear-night visibility (plan §7.4).
pub const BASE_SIGMA: f32 = 0.02;
/// AD: horizon `fog_density` -> volume extinction scale.
/// Calibrated so the `--sky *-fog` fixture
/// (fog_density = 0.045 x sight 1.7 = 0.0765) lands at
/// sigma ~= 0.58: with the height profile's integral
/// (1.65 tiles, top fade included) that gives
/// transmittance to the ground T ~= 0.26 at pitch 45,
/// the plan §7.4 target (CPU check:
/// `transmittance_to_ground`).
pub const SIGMA_PER_HORIZON: f32 = 7.3;
/// AD: height falloff scale H (tiles), plan §7.4.
pub const HEIGHT_H: f32 = 2.0;
/// AD: slab top (tiles); density fades out 3..4.
pub const SLAB_TOP: f32 = 4.0;
/// AD: Henyey-Greenstein asymmetry g, plan §7.5.
pub const PHASE_G: f32 = 0.4;
/// AD: emitter beam strength (plan §7.4). Chosen so a
/// headlight (intensity 2.2) in clear night air adds
/// order-0.1..0.4 luminance over a several-tile beam path
/// without clipping; swept by capture.
pub const BEAM_STRENGTH: f32 = 0.02;
/// AD: sun/moon scattering gain on sigma x phase x colour.
pub const SUN_K: f32 = 0.35;
/// AD: sky-horizon ambient scattering gain on sigma.
pub const AMBIENT_K: f32 = 0.35;
/// AD: enclosed column is fog-free below this height
/// (through the roof slab: roof occupies h 1.0..1.5 in
/// fog space; 1.25 splits it — spike simplification,
/// Q3 in the plan).
pub const ENCLOSED_H: f32 = 1.25;
/// AD: march step cap (tiles) and step bounds (plan
/// §7.6: 24 steps, max step 1 tile, up to 96 grazing;
/// the spike caps step at 0.5 for beam smoothness).
pub const MARCH_MAX_STEP: f32 = 0.5;
pub const MARCH_MIN_STEPS: u32 = 24;
pub const MARCH_MAX_STEPS: u32 = 96;
/// AD: froxel slice range (view depth, tiles).
pub const FROXEL_NEAR: f32 = 0.5;
pub const FROXEL_FAR: f32 = 240.0;
pub const FROXEL_SLICES: u32 = 64;
/// World grid shape (plan §7.2): 2x2 cells/tile, 8 layers.
pub const CELLS_PER_TILE: u32 = 2;
pub const GRID_LAYERS: u32 = 8;

// ---------------------------------------------------------------------
// CPU reference mirror (house pattern: exact-value tests)
// ---------------------------------------------------------------------

/// Volume extinction at ground level for a horizon
/// `fog_density` (plan §7.4 calibration).
pub fn sigma_ground(horizon_fog_density: f32, sigma_scale: f32) -> f32 {
    (BASE_SIGMA + SIGMA_PER_HORIZON * horizon_fog_density.max(0.0)) * sigma_scale.max(0.0)
}

/// Height factor: exp(-h/H) with the 3..4 top fade
/// (plan §7.4). Zero below ground.
pub fn height_factor(h: f32) -> f32 {
    if h < 0.0 {
        return 0.0;
    }
    let fade = 1.0 - smoothstep(3.0, SLAB_TOP, h);
    (-h / HEIGHT_H).exp() * fade
}

pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Henyey-Greenstein phase, 4pi-normalised so isotropic
/// (g = 0) is exactly 1. `cos_theta` is the cosine
/// between the light's propagation direction and the
/// outgoing direction toward the eye.
pub fn phase_hg(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    (1.0 - g2) / (1.0 + g2 - 2.0 * g * cos_theta).powf(1.5)
}

/// One energy-conserving march step (Hillaire, plan §5):
/// returns (added inscatter, transmittance multiplier)
/// for a step of length `dt` through medium with
/// extinction `sigma` and scattered light `s` per tile.
/// The sigma -> 0 limit is `s * dt` (beams do not divide
/// by zero, plan §7.6).
pub fn march_step(s: [f32; 3], sigma: f32, dt: f32) -> ([f32; 3], f32) {
    let t = (-sigma * dt).exp();
    let k = if sigma > 1e-4 {
        (1.0 - t) / sigma
    } else {
        dt
    };
    ([s[0] * k, s[1] * k, s[2] * k], t)
}

/// Transmittance from the camera to a ground point
/// (h = 0) at the given pitch, integrating the height
/// profile along the ray from slab top to ground.
/// Numeric Simpson integration, 4096 panels — the CPU
/// calibration check the plan §8 asks for at pitch
/// 20/45/85.
pub fn transmittance_to_ground(pitch_deg: f32, sigma0: f32) -> f32 {
    let sin_pitch = pitch_deg.to_radians().sin().max(1e-4);
    // Optical depth = integral sigma0 * height_factor(h)
    // dh / sin(pitch), h from 0 to SLAB_TOP.
    let n = 4096usize;
    let dh = SLAB_TOP / n as f32;
    let mut sum = 0.0f64;
    for i in 0..=n {
        let h = i as f32 * dh;
        let w = if i == 0 || i == n {
            1.0
        } else if i % 2 == 1 {
            4.0
        } else {
            2.0
        };
        sum += w * height_factor(h) as f64;
    }
    let integral = sum * dh as f64 / 3.0;
    (-(sigma0 as f64) * integral / sin_pitch as f64).exp() as f32
}

/// The lit-band luminance ceiling (lid A), mirroring
/// treebuild's `lit_factor` (crates/treebuild/src/
/// render.rs): DARK 0.25 ... BRIGHT 1.0, MEMORIZED 0.5,
/// BLANK/unknown 0.
pub fn lit_factor(lit: proto::LitLevel) -> f32 {
    match lit {
        proto::LitLevel::DARK => 0.25,
        proto::LitLevel::LOW => 0.45,
        proto::LitLevel::BRIGHT_ONLY => 0.65,
        proto::LitLevel::LIT => 0.85,
        proto::LitLevel::BRIGHT => 1.0,
        proto::LitLevel::MEMORIZED => 0.5,
        _ => 0.0,
    }
}

// ---------------------------------------------------------------------
// Truth classification (plan §7.3)
// ---------------------------------------------------------------------

/// Per-column truth class codes (stored in the class
/// texture's R channel, nearest lookup only).
pub mod class_code {
    pub const LIT: u8 = 0;
    pub const DARK: u8 = 1;
    pub const ENCLOSED: u8 = 2;
    pub const MEMORIZED: u8 = 3;
    pub const HIDDEN: u8 = 4;
}

/// Classify one tile column from its player-level tile:
/// hidden / memorized by visibility, enclosed by the
/// game's outside verdict, dark by lit band.
pub fn classify_tile(t: lighting::TileLight) -> u8 {
    use lighting::Visibility::*;
    match t.visibility() {
        Hidden => class_code::HIDDEN,
        Memorized => class_code::MEMORIZED,
        Visible => {
            if !t.outside {
                class_code::ENCLOSED
            } else if t.lit == proto::LitLevel::DARK {
                class_code::DARK
            } else {
                class_code::LIT
            }
        }
    }
}

/// The classification grid the GPU reads: one RGBA8 texel
/// per tile column at the player level —
/// R = class code, G = lit_factor x 255, B = outside,
/// A = occluding.
pub struct ClassGrid {
    pub origin: [i32; 2],
    pub size: [u32; 2],
    pub data: Vec<[u8; 4]>,
}

impl ClassGrid {
    pub fn texel(&self, x: i32, y: i32) -> [u8; 4] {
        let (lx, ly) = (x - self.origin[0], y - self.origin[1]);
        if lx < 0 || ly < 0 || lx >= self.size[0] as i32 || ly >= self.size[1] as i32 {
            // Fail closed: outside the classified extent is
            // hidden (no fog, untouched surface).
            return [class_code::HIDDEN, 0, 0, 0];
        }
        self.data[(ly as u32 * self.size[0] + lx as u32) as usize]
    }
    pub fn occluding(&self, x: i32, y: i32) -> bool {
        self.texel(x, y)[3] != 0
    }
}

/// Build the class grid from the frame's lighting scene.
/// No lighting scene = no truth data: every column in a
/// camera-centred extent reads lit/outside/BRIGHT (the
/// fixture default the background policy also uses —
/// declared, never silent: fog on a truth-less fixture
/// is a showcase mode).
pub fn build_class_grid(args: &CaptureArgs, player_z: i32) -> ClassGrid {
    match &args.lighting {
        Some(lit) => {
            let g = &lit.grid;
            let size = [g.size[0] as u32, g.size[1] as u32];
            let mut data = Vec::with_capacity((size[0] * size[1]) as usize);
            for y in 0..size[1] as i32 {
                for x in 0..size[0] as i32 {
                    let t = g.get(g.origin[0] + x, g.origin[1] + y, player_z);
                    data.push([
                        classify_tile(t),
                        (lit_factor(t.lit) * 255.0).round() as u8,
                        u8::from(t.outside),
                        u8::from(t.occluding),
                    ]);
                }
            }
            ClassGrid {
                origin: [g.origin[0], g.origin[1]],
                size,
                data,
            }
        }
        None => {
            let extent = 80i32;
            let origin = [
                args.camera_target.0.floor() as i32 - extent / 2,
                args.camera_target.1.floor() as i32 - extent / 2,
            ];
            ClassGrid {
                origin,
                size: [extent as u32, extent as u32],
                data: vec![[class_code::LIT, 255, 1, 0]; (extent * extent) as usize],
            }
        }
    }
}

// ---------------------------------------------------------------------
// Emitter occlusion: CPU 2D shadowcast (plan §7.5)
// ---------------------------------------------------------------------

/// Is the straight line from `from` to `to` (fog-space
/// xy, tiles) blocked by an occluding tile column?
/// Samples every 0.25 tile; the endpoint tiles themselves
/// never block (a lamp on a wall tile still shines out;
/// the target tile's own wall is the surface, not a
/// blocker). 2D per player level — height is ignored
/// (plan Q4 named limit).
pub fn shadowcast_blocked(class: &ClassGrid, from: [f32; 2], to: [f32; 2]) -> bool {
    let d = [to[0] - from[0], to[1] - from[1]];
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if len < 1e-4 {
        return false;
    }
    let from_tile = [from[0].floor() as i32, from[1].floor() as i32];
    let to_tile = [to[0].floor() as i32, to[1].floor() as i32];
    let steps = (len / 0.25).ceil() as i32;
    for i in 1..steps {
        let t = i as f32 / steps as f32;
        let p = [from[0] + d[0] * t, from[1] + d[1] * t];
        let tile = [p[0].floor() as i32, p[1].floor() as i32];
        if tile == from_tile || tile == to_tile {
            continue;
        }
        if class.occluding(tile[0], tile[1]) {
            return true;
        }
    }
    false
}

/// Per-tile emitter visibility bitmask (bit i = emitter i
/// visible from that tile column), for the injection
/// shader. Emitters are in fog space. Only tiles within
/// an emitter's range are tested; the rest stay 0.
pub fn emitter_visibility_masks(
    class: &ClassGrid,
    emitters_fog: &[lighting::Emitter],
) -> Vec<u32> {
    let mut masks = vec![0u32; (class.size[0] * class.size[1]) as usize];
    for (i, e) in emitters_fog.iter().enumerate().take(16) {
        let from = [e.position[0], e.position[1]];
        let r = e.range.ceil() as i32;
        let (cx, cy) = (from[0].floor() as i32, from[1].floor() as i32);
        for ty in (cy - r)..=(cy + r) {
            for tx in (cx - r)..=(cx + r) {
                let (lx, ly) = (tx - class.origin[0], ty - class.origin[1]);
                if lx < 0 || ly < 0 || lx >= class.size[0] as i32 || ly >= class.size[1] as i32 {
                    continue;
                }
                let to = [tx as f32 + 0.5, ty as f32 + 0.5];
                if !shadowcast_blocked(class, from, to) {
                    masks[(ly as u32 * class.size[0] + lx as u32) as usize] |= 1 << i;
                }
            }
        }
    }
    masks
}

/// Convert a game-space emitter (east, north, z-levels)
/// to fog space (east, south, h above player slab top).
pub fn emitter_to_fog(e: &lighting::Emitter, player_z: i32) -> lighting::Emitter {
    let mut out = *e;
    out.position = [e.position[0], -e.position[1], e.position[2] - player_z as f32];
    let d = [e.direction[0], -e.direction[1], e.direction[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if l > 0.0 {
        out.direction = [d[0] / l, d[1] / l, d[2] / l];
    }
    out
}

// ---------------------------------------------------------------------
// WGSL (shared injection + march + composite; EMITTER_WGSL included)
// ---------------------------------------------------------------------

/// Uniform rows (vec4 each):
/// 0 eye_fog.xyz, sigma | 1 sun_dir_fog.xyz, sun_k |
/// 2 sun_color.xyz, beam | 3 moon_dir_fog.xyz, moon_k |
/// 4 moon_color.xyz, ambient_k | 5 ambient_color.xyz, g |
/// 6 grid_origin.xy, grid_size.xy |
/// 7 cam_right.xyz, tan_half | 8 cam_up.xyz, aspect |
/// 9 cam_fwd.xyz, slab_top_blocks |
/// 10 viewport.xy, half_viewport.xy |
/// 11 froxel_dims.xyz, mode | 12 froxel_near, froxel_far,
/// enclosed_h, height_h | 13 eye_world.xyz, max_step
const FOG_WGSL_COMMON: &str = r#"
struct FogU { rows: array<vec4<f32>, 14> };
@group(0) @binding(0) var<uniform> u: FogU;
@group(0) @binding(1) var<uniform> eu: EmitterUniforms;
@group(0) @binding(2) var class_tex: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> occ_masks: array<u32>;
@group(0) @binding(4) var grid_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(5) var grid_tex: texture_3d<f32>;
@group(0) @binding(6) var grid_samp: sampler;
@group(0) @binding(7) var depth_tex: texture_depth_2d;
@group(0) @binding(8) var color_tex: texture_2d<f32>;
@group(0) @binding(9) var half_fog_tex: texture_2d<f32>;
@group(0) @binding(10) var half_depth_tex: texture_2d<f32>;

fn eye_fog() -> vec3<f32> { return u.rows[0].xyz; }
fn sigma0() -> f32 { return u.rows[0].w; }
fn grid_origin() -> vec2<f32> { return u.rows[6].xy; }
fn grid_size() -> vec2<f32> { return u.rows[6].zw; }

// Class texel: r = code/255, g = lit_factor, b = outside,
// a = occluding. Nearest by construction (textureLoad).
// Outside the classified extent: hidden (fail closed).
fn class_at(tile: vec2<i32>) -> vec4<f32> {
    let o = vec2<i32>(grid_origin());
    let l = tile - o;
    let s = vec2<i32>(grid_size());
    if (l.x < 0 || l.y < 0 || l.x >= s.x || l.y >= s.y) {
        return vec4<f32>(4.0 / 255.0, 0.0, 0.0, 0.0);
    }
    return textureLoad(class_tex, l, 0);
}
fn class_code(c: vec4<f32>) -> i32 { return i32(c.r * 255.0 + 0.5); }

fn occ_mask_at(tile: vec2<i32>) -> u32 {
    let o = vec2<i32>(grid_origin());
    let l = tile - o;
    let s = vec2<i32>(grid_size());
    if (l.x < 0 || l.y < 0 || l.x >= s.x || l.y >= s.y) { return 0u; }
    return occ_masks[u32(l.y * s.x + l.x)];
}

fn height_factor(h: f32) -> f32 {
    if (h < 0.0) { return 0.0; }
    let fade = 1.0 - smoothstep(3.0, 4.0, h);
    return exp(-h / u.rows[12].w) * fade;
}

fn phase_hg(cos_theta: f32) -> f32 {
    let g = u.rows[5].w;
    let g2 = g * g;
    return (1.0 - g2) / pow(1.0 + g2 - 2.0 * g * cos_theta, 1.5);
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Light injection at one fog-space point (plan §7.5):
// returns (scattered light per tile, extinction).
// Cell mask (§7.3): hidden/memorized zero everywhere;
// enclosed zero below enclosed_h; dark extinction only.
fn inject_at(p: vec3<f32>) -> vec4<f32> {
    let tile = vec2<i32>(floor(p.xy));
    let c = class_at(tile);
    let code = class_code(c);
    if (code == 3 || code == 4) { return vec4<f32>(0.0); }
    if (code == 2 && p.z < u.rows[12].z) { return vec4<f32>(0.0); }
    let sigma = sigma0() * height_factor(p.z);
    if (code == 1) { return vec4<f32>(0.0, 0.0, 0.0, sigma); }
    let view_dir = normalize(p - eye_fog());
    var s = vec3<f32>(0.0);
    // Sun / moon (unshadowed in v1, plan §7.5 named limit).
    s += sigma * phase_hg(dot(u.rows[1].xyz, view_dir)) * u.rows[2].xyz * u.rows[1].w;
    s += sigma * phase_hg(dot(u.rows[3].xyz, view_dir)) * u.rows[4].xyz * u.rows[3].w;
    // Sky-horizon ambient.
    s += sigma * u.rows[5].xyz * u.rows[4].w;
    // Emitters: shared falloff x beam_strength x phase,
    // CPU shadowcast visibility per tile column.
    let mask = occ_mask_at(tile);
    let count = emitter_count(eu);
    for (var i = 0; i < count; i = i + 1) {
        let vis = select(0.0, 1.0, (mask & (1u << u32(i))) != 0u);
        if (vis == 0.0) { continue; }
        let term = emitter_term(eu, i, p, vis);
        let to_cell = p - emitter_pos(eu, i);
        let dl = length(to_cell);
        var cos_theta = 0.0;
        if (dl > 1e-5) { cos_theta = dot(to_cell / dl, -view_dir); }
        s += u.rows[2].w * phase_hg(cos_theta) * term;
    }
    // Lid A at injection: scattered luminance capped by
    // the tile's lit factor (above-roof enclosed air caps
    // at 1 — it is outdoor air over the roof).
    var cap = c.g;
    if (code == 2) { cap = 1.0; }
    let lum = luminance(s);
    if (lum > cap && lum > 1e-6) { s *= cap / lum; }
    return vec4<f32>(s, sigma);
}

// Projected depth -> view depth zv (engine near/far).
fn view_depth(d: f32) -> f32 {
    let near = 0.1;
    let far = 600.0;
    return far * near / (far - d * (far - near));
}

// Full-res pixel + projected depth -> fog-space surface
// point and view depth.
fn surface_fog(px: vec2<i32>, d: f32) -> vec4<f32> {
    let vp = u.rows[10].xy;
    let zv = view_depth(d);
    let ndc = vec2<f32>(
        ((f32(px.x) + 0.5) / vp.x) * 2.0 - 1.0,
        1.0 - ((f32(px.y) + 0.5) / vp.y) * 2.0
    );
    let ax = ndc.x * u.rows[7].w * u.rows[8].w;
    let ay = ndc.y * u.rows[7].w;
    let w = u.rows[13].xyz
        + u.rows[7].xyz * (ax * zv)
        + u.rows[8].xyz * (ay * zv)
        + u.rows[9].xyz * zv;
    // Mesher world (east, up-blocks, north) -> fog space.
    let f = vec3<f32>(w.x, -w.z, (w.y - u.rows[9].w) * 0.5);
    return vec4<f32>(f, zv);
}
"#;

const FOG_INJECT_WGSL: &str = r#"
@compute @workgroup_size(4, 4, 2)
fn inject_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(grid_out);
    if (gid.x >= dims.x || gid.y >= dims.y || gid.z >= dims.z) { return; }
    let p = vec3<f32>(
        grid_origin().x + (f32(gid.x) + 0.5) * 0.5,
        grid_origin().y + (f32(gid.y) + 0.5) * 0.5,
        (f32(gid.z) + 0.5) * 0.5
    );
    textureStore(grid_out, vec3<i32>(gid), inject_at(p));
}
"#;

const FOG_FROXEL_WGSL: &str = r#"
// One thread per froxel column: inject + integrate
// front-to-back (plan §5). Stores (inscatter, T).
@compute @workgroup_size(8, 8)
fn froxel_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(grid_out);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let uv = vec2<f32>(
        (f32(gid.x) + 0.5) / f32(dims.x),
        (f32(gid.y) + 0.5) / f32(dims.y)
    );
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let ax = ndc.x * u.rows[7].w * u.rows[8].w;
    let ay = ndc.y * u.rows[7].w;
    let ray_len_per_zv = sqrt(1.0 + ax * ax + ay * ay);
    let near_f = u.rows[12].x;
    let far_f = u.rows[12].y;
    let slices = f32(dims.z);
    var acc_s = vec3<f32>(0.0);
    var acc_t = 1.0;
    for (var z = 0u; z < dims.z; z = z + 1u) {
        let f0 = f32(z) / slices;
        let f1 = (f32(z) + 1.0) / slices;
        let zv0 = near_f * pow(far_f / near_f, f0);
        let zv1 = near_f * pow(far_f / near_f, f1);
        let zv = sqrt(zv0 * zv1);
        let w = u.rows[13].xyz
            + u.rows[7].xyz * (ax * zv)
            + u.rows[8].xyz * (ay * zv)
            + u.rows[9].xyz * zv;
        let p = vec3<f32>(w.x, -w.z, (w.y - u.rows[9].w) * 0.5);
        let cell = inject_at(p);
        let dt = (zv1 - zv0) * ray_len_per_zv;
        let sigma = cell.w;
        let t_step = exp(-sigma * dt);
        var k = dt;
        if (sigma > 1e-4) { k = (1.0 - t_step) / sigma; }
        acc_s += acc_t * cell.xyz * k;
        acc_t *= t_step;
        textureStore(grid_out, vec3<i32>(i32(gid.x), i32(gid.y), i32(z)),
                     vec4<f32>(acc_s, acc_t));
    }
}
"#;

const FOG_MARCH_WGSL: &str = r#"
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

struct MarchOut {
    @location(0) fog: vec4<f32>,
    @location(1) depth: vec4<f32>,
};

fn hash_px(px: vec2<i32>) -> f32 {
    var h = u32(px.x) * 374761393u + u32(px.y) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    return f32(h ^ (h >> 16u)) / 4294967295.0;
}

// Half-resolution march (plan §7.6): slab entry to
// surface, energy-conserving accumulation.
@fragment fn march_main(@builtin(position) pos: vec4<f32>) -> MarchOut {
    var out: MarchOut;
    let half_px = vec2<i32>(pos.xy);
    let vp = vec2<i32>(u.rows[10].xy);
    let px = clamp(half_px * 2 + vec2<i32>(1, 1), vec2<i32>(0, 0), vp - vec2<i32>(1, 1));
    let d = textureLoad(depth_tex, px, 0);
    if (d >= 0.999999) {
        out.fog = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        out.depth = vec4<f32>(600.0, 0.0, 0.0, 0.0);
        return out;
    }
    let surf = surface_fog(px, d);
    let eye = eye_fog();
    let to_surf = surf.xyz - eye;
    let t_surf = length(to_surf);
    let dir = to_surf / max(t_surf, 1e-5);
    // Slab h in [0, 4] intersection.
    var t0 = 0.0;
    var t1 = t_surf;
    if (abs(dir.z) > 1e-5) {
        let ta = (0.0 - eye.z) / dir.z;
        let tb = (4.0 - eye.z) / dir.z;
        t0 = max(t0, min(ta, tb));
        t1 = min(t1, max(ta, tb));
    } else if (eye.z < 0.0 || eye.z > 4.0) {
        t1 = t0;
    }
    var acc_s = vec3<f32>(0.0);
    var acc_t = 1.0;
    if (t1 > t0) {
        let len = t1 - t0;
        let steps = clamp(i32(ceil(len / u.rows[13].w)), 24, 96);
        let dt = len / f32(steps);
        let jitter = hash_px(half_px);
        for (var i = 0; i < steps; i = i + 1) {
            let t = t0 + (f32(i) + jitter) * dt;
            let p = eye + dir * t;
            // World grid sample: cells 2/tile, layers 0.5.
            let uvw = vec3<f32>(
                (p.x - grid_origin().x) / grid_size().x,
                (p.y - grid_origin().y) / grid_size().y,
                p.z / 4.0
            );
            var cell = vec4<f32>(0.0);
            if (all(uvw >= vec3<f32>(0.0)) && all(uvw <= vec3<f32>(1.0))) {
                cell = textureSampleLevel(grid_tex, grid_samp, uvw, 0.0);
            }
            let sigma = cell.w;
            let t_step = exp(-sigma * dt);
            var k = dt;
            if (sigma > 1e-4) { k = (1.0 - t_step) / sigma; }
            acc_s += acc_t * cell.xyz * k;
            acc_t *= t_step;
        }
    }
    out.fog = vec4<f32>(acc_s, acc_t);
    out.depth = vec4<f32>(surf.w, 0.0, 0.0, 0.0);
    return out;
}
"#;

const FOG_COMPOSITE_WGSL: &str = r#"
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

// Depth/class-aware upsample of the half-res march.
fn sample_half(px: vec2<i32>, zv: f32) -> vec4<f32> {
    let half_size = vec2<i32>(u.rows[10].zw);
    let base = px / 2;
    var sum = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let hp = clamp(base + vec2<i32>(dx, dy),
                           vec2<i32>(0, 0), half_size - vec2<i32>(1, 1));
            let hd = textureLoad(half_depth_tex, hp, 0).x;
            let w = 1.0 / (0.25 + abs(hd - zv));
            sum += textureLoad(half_fog_tex, hp, 0) * w;
            wsum += w;
        }
    }
    return sum / max(wsum, 1e-5);
}

// Composite with the surface mask (plan §7.3): sky/black
// untouched; hidden/memorized untouched; enclosed below
// roof height untouched; dark extinction only; lit
// colour*T + S with added luminance capped at the band
// ceiling (lid A).
@fragment fn composite_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let col = textureLoad(color_tex, px, 0);
    let d = textureLoad(depth_tex, px, 0);
    if (d >= 0.999999) { return col; }
    let surf = surface_fog(px, d);
    let eye = eye_fog();
    let toward_eye = normalize(eye - surf.xyz);
    let probe = surf.xyz + toward_eye * 0.05;
    let c = class_at(vec2<i32>(floor(probe.xy)));
    let code = class_code(c);
    if (code == 3 || code == 4) { return col; }
    if (code == 2 && surf.z < u.rows[12].z) { return col; }

    var fog: vec4<f32>;
    if (u.rows[11].w > 0.5) {
        // Froxel trilinear lookup at the pixel's depth.
        let vp = u.rows[10].xy;
        let uv = (vec2<f32>(px) + vec2<f32>(0.5)) / vp;
        let near_f = u.rows[12].x;
        let far_f = u.rows[12].y;
        let slices = u.rows[11].z;
        let f = clamp(log(max(surf.w, near_f) / near_f) / log(far_f / near_f), 0.0, 1.0);
        let wz = f * (slices - 1.0) / slices + 0.5 / slices;
        fog = textureSampleLevel(grid_tex, grid_samp, vec3<f32>(uv, wz), 0.0);
    } else {
        fog = sample_half(px, surf.w);
    }
    let t = clamp(fog.w, 0.0, 1.0);
    let extinguished = col.rgb * t;
    if (code == 1) {
        // DARK: extinction only, never brightens.
        return vec4<f32>(extinguished, col.a);
    }
    var cap = c.g;
    if (code == 2) { cap = 1.0; }
    var s = max(fog.xyz, vec3<f32>(0.0));
    let allowed = max(cap - luminance(extinguished), 0.0);
    let s_lum = luminance(s);
    if (s_lum > allowed && s_lum > 1e-6) { s *= allowed / s_lum; }
    return vec4<f32>(extinguished + s, col.a);
}
"#;

// ---------------------------------------------------------------------
// GPU pass
// ---------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FogUniforms {
    rows: [[f32; 4]; 14],
}

fn fog_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    use wgpu::BindingType as BT;
    let vis = wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::FRAGMENT;
    let tex = |dim: wgpu::TextureViewDimension, filterable: bool| BT::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable },
        view_dimension: dim,
        multisampled: false,
    };
    let entries: Vec<wgpu::BindGroupLayoutEntry> = vec![
        (0, BT::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
        (1, BT::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
        (2, tex(wgpu::TextureViewDimension::D2, false)),
        (3, BT::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
        (4, BT::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba16Float,
            view_dimension: wgpu::TextureViewDimension::D3,
        }),
        (5, tex(wgpu::TextureViewDimension::D3, true)),
        (6, BT::Sampler(wgpu::SamplerBindingType::Filtering)),
        (7, BT::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        }),
        (8, tex(wgpu::TextureViewDimension::D2, false)),
        (9, tex(wgpu::TextureViewDimension::D2, false)),
        (10, tex(wgpu::TextureViewDimension::D2, false)),
    ]
    .into_iter()
    .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty,
        count: None,
    })
    .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fog-layout"),
        entries: &entries,
    })
}

fn shader(device: &wgpu::Device, stage: &str) -> wgpu::ShaderModule {
    let src = format!("{}\n{}\n{}", lighting::EMITTER_WGSL, FOG_WGSL_COMMON, stage);
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("fog-shader"),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    })
}

fn dummy_2d(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fog-dummy"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn dummy_3d(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fog-dummy-3d"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// Run the spike fog pass over world+overlay `color` /
/// projected `depth_view`, returning the fogged texture
/// (and the measured pass ms when `settings.measure`).
/// Caller guarantees mode != Off.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    camera: &OrbitCamera,
    sky: &lighting::SkyUniforms,
    color: &wgpu::Texture,
    depth_view: &wgpu::TextureView,
    size: (u32, u32),
) -> (wgpu::Texture, Option<f64>) {
    use wgpu::util::DeviceExt;
    let settings = args.fog;
    let (width, height) = (size.0.max(1), size.1.max(1));
    let player_z = args.cutaway_z - 1;
    let min_game_z = args
        .lighting
        .as_ref()
        .map(|l| l.min_game_z)
        .unwrap_or(crate::world::HOUSE_MIN_GAME_Z);
    let slab_top_blocks = ((player_z - min_game_z) * 3 + 1) as f32;

    let class = build_class_grid(args, player_z);
    let emitters_fog: Vec<lighting::Emitter> = crate::frame::frame_emitters(args)
        .iter()
        .map(|e| emitter_to_fog(e, player_z))
        .collect();
    let masks = emitter_visibility_masks(&class, &emitters_fog);

    let eye_world = camera.eye();
    let eye_fog = [
        eye_world.x,
        -eye_world.z,
        (eye_world.y - slab_top_blocks) * 0.5,
    ];
    let fwd = (camera.target - eye_world).normalize_or_zero();
    let right = fwd.cross(glam::Vec3::Y).normalize_or_zero();
    let up = right.cross(fwd);

    let has_sky = args.sky.is_some();
    let sigma = sigma_ground(
        if has_sky { sky.fog_density() } else { 0.0 },
        settings.sigma_scale,
    );
    let dir_to_fog = |d: [f32; 3]| -> [f32; 3] {
        // Mesher world (east, up, north) -> fog (east,
        // south, h): y and z swap with negation, vertical
        // halved (2 blocks per h unit).
        let v = glam::Vec3::new(d[0], -d[2], d[1] * 0.5).normalize_or_zero();
        [v.x, v.y, v.z]
    };
    let (sun_dir, sun_color, sun_k) = if has_sky {
        (dir_to_fog(sky.sun_dir3()), sky.sun_color3(), SUN_K)
    } else {
        ([0.0, 0.0, 1.0], [0.0; 3], 0.0)
    };
    let (moon_dir, moon_color, moon_k) = if has_sky {
        (dir_to_fog(sky.moon_dir3()), sky.moon_color3(), SUN_K)
    } else {
        ([0.0, 0.0, 1.0], [0.0; 3], 0.0)
    };
    let ambient_color = if has_sky { sky.fog_color3() } else { [0.0; 3] };

    let half = ((width + 1) / 2, (height + 1) / 2);
    let froxel_dims = [
        ((width + 7) / 8).clamp(8, 320),
        ((height + 7) / 8).clamp(8, 180),
        FROXEL_SLICES,
    ];
    let grid_dims = match settings.mode {
        FogMode::WorldGrid => [
            class.size[0] * CELLS_PER_TILE,
            class.size[1] * CELLS_PER_TILE,
            GRID_LAYERS,
        ],
        _ => froxel_dims,
    };

    let uniforms = FogUniforms {
        rows: [
            [eye_fog[0], eye_fog[1], eye_fog[2], sigma],
            [sun_dir[0], sun_dir[1], sun_dir[2], sun_k],
            [sun_color[0], sun_color[1], sun_color[2], settings.beam_strength],
            [moon_dir[0], moon_dir[1], moon_dir[2], moon_k],
            [moon_color[0], moon_color[1], moon_color[2], AMBIENT_K],
            [ambient_color[0], ambient_color[1], ambient_color[2], PHASE_G],
            [
                class.origin[0] as f32,
                class.origin[1] as f32,
                class.size[0] as f32,
                class.size[1] as f32,
            ],
            [right.x, right.y, right.z, 30f32.to_radians().tan()],
            [up.x, up.y, up.z, width as f32 / height as f32],
            [fwd.x, fwd.y, fwd.z, slab_top_blocks],
            [width as f32, height as f32, half.0 as f32, half.1 as f32],
            [
                froxel_dims[0] as f32,
                froxel_dims[1] as f32,
                froxel_dims[2] as f32,
                if settings.mode == FogMode::Froxel { 1.0 } else { 0.0 },
            ],
            [FROXEL_NEAR, FROXEL_FAR, ENCLOSED_H, HEIGHT_H],
            [eye_world.x, eye_world.y, eye_world.z, MARCH_MAX_STEP],
        ],
    };
    let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("fog-uniforms"),
        contents: bytemuck::bytes_of(&uniforms),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let emitter_uniforms = lighting::EmitterUniforms::from_emitters(&emitters_fog);
    let ebuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("fog-emitters"),
        contents: bytemuck::cast_slice(&emitter_uniforms.as_rows()),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let occ_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("fog-occlusion"),
        contents: bytemuck::cast_slice(&masks),
        usage: wgpu::BufferUsages::STORAGE,
    });

    let class_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fog-class"),
        size: wgpu::Extent3d {
            width: class.size[0].max(1),
            height: class.size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if !class.data.is_empty() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &class_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&class.data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(class.size[0] * 4),
                rows_per_image: Some(class.size[1]),
            },
            wgpu::Extent3d {
                width: class.size[0],
                height: class.size[1],
                depth_or_array_layers: 1,
            },
        );
    }
    let grid_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fog-grid"),
        size: wgpu::Extent3d {
            width: grid_dims[0],
            height: grid_dims[1],
            depth_or_array_layers: grid_dims[2],
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let half_fog = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fog-half"),
        size: wgpu::Extent3d { width: half.0, height: half.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let half_depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fog-half-depth"),
        size: wgpu::Extent3d { width: half.0, height: half.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let out = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fog-out"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: CAPTURE_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("fog-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });
    let dummy_grid = dummy_3d(device);
    let dummy_color = dummy_2d(device, CAPTURE_FORMAT);
    let dummy_half = dummy_2d(device, wgpu::TextureFormat::Rgba16Float);
    let dummy_half_depth = dummy_2d(device, wgpu::TextureFormat::R32Float);
    let (_dummy_depth_tex, dummy_depth_view) =
        crate::render::create_depth_texture(device, (1, 1));

    let layout = fog_layout(device);
    let class_view = class_tex.create_view(&Default::default());
    let grid_view = grid_tex.create_view(&Default::default());
    let dummy_grid_view = dummy_grid.create_view(&Default::default());
    let color_view = color.create_view(&Default::default());
    let dummy_color_view = dummy_color.create_view(&Default::default());
    let half_fog_view = half_fog.create_view(&Default::default());
    let half_depth_view = half_depth.create_view(&Default::default());
    let dummy_half_view = dummy_half.create_view(&Default::default());
    let dummy_half_depth_view = dummy_half_depth.create_view(&Default::default());

    // Bind group per stage: the grid texture is storage-
    // written in injection and sampled in march/composite,
    // never both in one pass (dummies fill the other slot).
    let make_bg = |grid_out: &wgpu::TextureView,
                   grid_in: &wgpu::TextureView,
                   depth: &wgpu::TextureView,
                   col: &wgpu::TextureView,
                   hf: &wgpu::TextureView,
                   hd: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog-bg"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: ebuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&class_view) },
                wgpu::BindGroupEntry { binding: 3, resource: occ_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(grid_out) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(grid_in) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(col) },
                wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(hf) },
                wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(hd) },
            ],
        })
    };
    let inject_bg = make_bg(
        &grid_view,
        &dummy_grid_view,
        &dummy_depth_view,
        &dummy_color_view,
        &dummy_half_view,
        &dummy_half_depth_view,
    );
    let march_bg = make_bg(
        &dummy_grid_view,
        &grid_view,
        depth_view,
        &dummy_color_view,
        &dummy_half_view,
        &dummy_half_depth_view,
    );
    let composite_bg = make_bg(
        &dummy_grid_view,
        &grid_view,
        depth_view,
        &color_view,
        &half_fog_view,
        &half_depth_view,
    );

    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fog-pl"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let compute_pipeline = |stage: &str, entry: &str| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fog-compute"),
            layout: Some(&pl),
            module: &shader(device, stage),
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let render_pipeline = |stage: &str, entry: &str, targets: &[wgpu::TextureFormat]| {
        let module = shader(device, stage);
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fog-render"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                targets: &targets
                    .iter()
                    .map(|f| {
                        Some(wgpu::ColorTargetState {
                            format: *f,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })
                    })
                    .collect::<Vec<_>>(),
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    };

    let started = std::time::Instant::now();
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("fog-encoder"),
    });
    // Injection / froxel integration (compute).
    {
        let (pipeline, dispatch) = match settings.mode {
            FogMode::WorldGrid => (
                compute_pipeline(FOG_INJECT_WGSL, "inject_main"),
                [
                    grid_dims[0].div_ceil(4),
                    grid_dims[1].div_ceil(4),
                    grid_dims[2].div_ceil(2),
                ],
            ),
            _ => (
                compute_pipeline(FOG_FROXEL_WGSL, "froxel_main"),
                [grid_dims[0].div_ceil(8), grid_dims[1].div_ceil(8), 1],
            ),
        };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fog-inject"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &inject_bg, &[]);
        pass.dispatch_workgroups(dispatch[0], dispatch[1], dispatch[2]);
    }
    // Half-res march (world grid only).
    if settings.mode == FogMode::WorldGrid {
        let pipeline = render_pipeline(
            FOG_MARCH_WGSL,
            "march_main",
            &[wgpu::TextureFormat::Rgba16Float, wgpu::TextureFormat::R32Float],
        );
        let hf_view = half_fog.create_view(&Default::default());
        let hd_view = half_depth.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fog-march"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: &hf_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: &hd_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &march_bg, &[]);
        pass.draw(0..3, 0..1);
    }
    // Composite with surface mask.
    {
        let pipeline = render_pipeline(FOG_COMPOSITE_WGSL, "composite_main", &[CAPTURE_FORMAT]);
        let out_view = out.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fog-composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &composite_bg, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
    let ms = if settings.measure {
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        Some(started.elapsed().as_secs_f64() * 1000.0)
    } else {
        None
    };
    (out, ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }

    #[test]
    fn height_factor_exact_values() {
        approx(height_factor(0.0), 1.0);
        approx(height_factor(0.5), 0.7788008);
        approx(height_factor(1.0), 0.6065307);
        approx(height_factor(2.0), 0.3678794);
        approx(height_factor(3.0), 0.2231302);
        approx(height_factor(3.5), 0.0868870);
        approx(height_factor(4.0), 0.0);
        approx(height_factor(-1.0), 0.0);
    }

    #[test]
    fn phase_exact_values() {
        approx(phase_hg(1.0, PHASE_G), 3.8888889);
        approx(phase_hg(0.5, PHASE_G), 1.2678238);
        approx(phase_hg(0.0, PHASE_G), 0.6723452);
        approx(phase_hg(-0.5, PHASE_G), 0.4311143);
        approx(phase_hg(-1.0, PHASE_G), 0.3061224);
        approx(phase_hg(0.3, 0.0), 1.0);
    }

    #[test]
    fn sigma_calibration_exact() {
        // Clear: base only. Fog fixture: plan §7.4 target.
        approx(sigma_ground(0.0, 1.0), 0.02);
        approx(sigma_ground(0.0765, 1.0), 0.57845);
        approx(sigma_ground(0.0765, 0.5), 0.289225);
    }

    #[test]
    fn transmittance_to_ground_pitches() {
        // Plan §8 CPU check at pitch 20/45/85, fog-fixture
        // sigma and clear base sigma.
        let fog = sigma_ground(0.0765, 1.0);
        approx(transmittance_to_ground(20.0, fog), 0.061356);
        approx(transmittance_to_ground(45.0, fog), 0.259238);
        approx(transmittance_to_ground(85.0, fog), 0.383564);
        let clear = sigma_ground(0.0, 1.0);
        approx(transmittance_to_ground(20.0, clear), 0.908008);
        approx(transmittance_to_ground(45.0, clear), 0.954396);
        approx(transmittance_to_ground(85.0, clear), 0.967411);
        // Monotonic in pitch and sigma.
        assert!(transmittance_to_ground(20.0, fog) < transmittance_to_ground(45.0, fog));
        assert!(transmittance_to_ground(45.0, fog) < transmittance_to_ground(45.0, clear));
    }

    #[test]
    fn march_step_energy_conserving() {
        let (added, t) = march_step([1.0, 0.5, 0.25], 0.5, 0.5);
        approx(t, 0.7788008);
        approx(added[0], 0.4423984);
        approx(added[1], 0.2211992);
        approx(added[2], 0.1105996);
        // Sigma -> 0 limit: s * dt, no division blow-up.
        let (added, t) = march_step([2.0, 0.0, 0.0], 0.0, 0.5);
        approx(t, 1.0);
        approx(added[0], 1.0);
        // Thick step cannot over-brighten past s / sigma.
        let (added, _) = march_step([1.0, 1.0, 1.0], 0.5, 100.0);
        approx(added[0], 2.0);
    }

    #[test]
    fn classify_tile_truth() {
        use proto::LitLevel as L;
        let lit_out = lighting::TileLight::new(L::LIT, 255).outside(true);
        assert_eq!(classify_tile(lit_out), class_code::LIT);
        let dark_out = lighting::TileLight::new(L::DARK, 255).outside(true);
        assert_eq!(classify_tile(dark_out), class_code::DARK);
        let enclosed = lighting::TileLight::new(L::LIT, 255).outside(false);
        assert_eq!(classify_tile(enclosed), class_code::ENCLOSED);
        let dark_enclosed = lighting::TileLight::new(L::DARK, 255).outside(false);
        assert_eq!(classify_tile(dark_enclosed), class_code::ENCLOSED);
        assert_eq!(
            classify_tile(lighting::TileLight::new(L::MEMORIZED, 128).outside(true)),
            class_code::MEMORIZED
        );
        assert_eq!(classify_tile(lighting::TileLight::BLANK), class_code::HIDDEN);
        // Visible band but seen 0 fails closed hidden.
        assert_eq!(
            classify_tile(lighting::TileLight::new(L::LIT, 0).outside(true)),
            class_code::HIDDEN
        );
    }

    #[test]
    fn shadowcast_walls_block_open_does_not() {
        // 11x5 grid, occluding wall column x=5 (two-room
        // fixture shape), everything lit/outside.
        let mut data = vec![[class_code::LIT, 217, 1, 0]; 11 * 5];
        for y in 0..5 {
            data[y * 11 + 5][3] = 1;
        }
        let class = ClassGrid { origin: [0, 0], size: [11, 5], data };
        assert!(shadowcast_blocked(&class, [2.5, 2.5], [8.5, 2.5]));
        assert!(!shadowcast_blocked(&class, [2.5, 2.5], [4.5, 2.5]));
        // Endpoint tiles never block: target on the wall.
        assert!(!shadowcast_blocked(&class, [2.5, 2.5], [5.5, 2.5]));
        // Emitter on the wall shines out.
        assert!(!shadowcast_blocked(&class, [5.5, 2.5], [8.5, 2.5]));
        let e = lighting::Emitter::new([2.5, -2.5, 0.5], [1.0, 0.0, 0.0], 45.0, 14.0, 2.2, [1.0; 3]);
        let fog_e = emitter_to_fog(&e, 0);
        let masks = emitter_visibility_masks(&class, &[fog_e]);
        assert_eq!(masks[2 * 11 + 4] & 1, 1, "same room visible");
        assert_eq!(masks[2 * 11 + 8] & 1, 0, "behind wall blocked");
    }

    #[test]
    fn emitter_to_fog_space() {
        let e = lighting::Emitter::new([6.15, -17.4, 0.5], [1.0, 0.0, -0.02], 45.0, 14.0, 2.2, [1.0, 0.85, 0.62]);
        let f = emitter_to_fog(&e, 0);
        approx(f.position[0], 6.15);
        approx(f.position[1], 17.4);
        approx(f.position[2], 0.5);
        assert!(f.direction[2] < 0.0);
    }
}
