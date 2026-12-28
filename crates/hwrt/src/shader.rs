//! The RT pipeline WGSL: ray generation, closest hit (with a
//! shadow ray), and miss, in one module.
//!
//! Payload protocol: `kind == 0` is a primary ray (raygen ->
//! closest-hit/miss writes color + depth); `kind == 1` is the
//! shadow ray the closest-hit shader traces toward the sun
//! (closest-hit/miss only sets `occluded`). One payload type for
//! both keeps the shader-binding-table story trivial — there is
//! exactly one intersection group and one miss shader.
//!
//! Albedo mirrors the software tracer's `tex_albedo`: texture
//! spec layers (top/side/bottom, axis-split sides, macro +
//! border blend, prop palette words) sampled at the ray-cone
//! LOD, flat cell color where the spec has no entry. Fine-prop
//! faces arrive as ordinary faces at 1/32 scale. Remaining
//! declared gaps: transparency (any-hit), billboards, emitter
//! blocks, and the software path's sky-GI/bounce terms — see
//! docs/hw-rt-pipeline.md.

use bytemuck::{Pod, Zeroable};

/// Uniform block shared by all three stages. Layout must match
/// the WGSL `Uniforms` struct exactly (vec4 rows).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct HwUniforms {
    /// xyz: eye (grid space), w: max ray distance.
    pub cam_pos: [f32; 4],
    /// xyz: forward, w: tan(fov_y / 2).
    pub cam_fwd: [f32; 4],
    /// xyz: right, w: aspect (width / height).
    pub cam_right: [f32; 4],
    /// xyz: up, w: unused.
    pub cam_up: [f32; 4],
    /// xy: viewport size, z: shadows enabled (0/1),
    /// w: AO shade mode (AoShade: 0 occupancy, 1 RTAO,
    /// 2 none — GTAO post pass owns AO).
    pub params: [u32; 4],
    /// x: level_blocks (side-face v span), y: textures present
    /// (0/1), z: cone-LOD bias, w: cone-LOD NdotV weight.
    pub tex_params: [f32; 4],
    /// Previous frame camera for motion vectors: xyz eye,
    /// w: has-previous (0/1; 0 => MVs are zero).
    pub prev_cam_pos: [f32; 4],
    /// xyz: previous forward, w: tan(prev fov_y / 2).
    pub prev_cam_fwd: [f32; 4],
    /// xyz: previous right, w: previous aspect.
    pub prev_cam_right: [f32; 4],
    /// xyz: previous up, w: unused.
    pub prev_cam_up: [f32; 4],
    /// xy: sub-pixel jitter in pixels, z: motion/reactive
    /// outputs enabled (0/1; 0 binds 1x1 dummies and the
    /// stores are skipped), w: unused.
    pub jitter: [f32; 4],
}

/// Per-face GPU record; indexed by chunk offset + primitive/2.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct FaceGpu {
    /// xyz: outward normal, w: unused.
    pub normal: [f32; 4],
    pub color: [f32; 4],
    /// x: material_id, y: lit_level, z: FLAG_* bits, w: unused.
    pub meta: [u32; 4],
    /// xyz: cell min corner (coarse grid space), w: cell size.
    pub cell: [f32; 4],
}

/// Full RT WGSL: the shared emitter block (lighting::EMITTER_WGSL,
/// verbatim — same string the SW tracer embeds) + this module's
/// stages. Built once per pipeline creation.
pub fn hw_rt_wgsl() -> String {
    format!(
        "enable wgpu_ray_tracing_pipeline;\nenable primitive_index;\n{}\n{}\n{}\n{}",
        lighting::SKY_WGSL,
        lighting::EMITTER_WGSL,
        lighting::BACKGROUND_WGSL,
        HW_RT_WGSL_BODY
    )
}

/// HDR variant (plan phase 2): same display-encoded
/// shading, stored to `rgba16float` after one
/// extended-sRGB decode at the final colour store (after
/// the transparent-overlay mix, so the mix stays in the
/// encoded space both payloads were shaded in). Derived
/// by anchored replacement; anchors asserted.
pub fn hw_rt_wgsl_hdr() -> String {
    let mut src = hw_rt_wgsl();
    let storage =
        "@group(0) @binding(3) var color_out: texture_storage_2d<rgba8unorm, write>;";
    assert!(src.contains(storage), "HDR HW-RT anchor missing: storage");
    src = src.replacen(
        storage,
        "@group(0) @binding(3) var color_out: texture_storage_2d<rgba16float, write>;",
        1,
    );
    let store = "textureStore(color_out, vec2<i32>(id.xy), payload.color);";
    assert!(src.contains(store), "HDR HW-RT anchor missing: final store");
    src = src.replacen(
        store,
        "textureStore(color_out, vec2<i32>(id.xy), vec4<f32>(srgb_to_linear_ext(payload.color.rgb), payload.color.a));",
        1,
    );
    // Appended, not prepended: the module starts with
    // `enable` directives, which must stay first.
    format!("{src}\n{}", treebuild::render::SRGB_TO_LINEAR_EXT_WGSL)
}

const HW_RT_WGSL_BODY: &str = r#"
struct Uniforms {
    cam_pos: vec4<f32>,
    cam_fwd: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    params: vec4<u32>,
    tex_params: vec4<f32>,
    prev_cam_pos: vec4<f32>,
    prev_cam_fwd: vec4<f32>,
    prev_cam_right: vec4<f32>,
    prev_cam_up: vec4<f32>,
    jitter: vec4<f32>,
}

struct Face {
    normal: vec4<f32>,
    color: vec4<f32>,
    data: vec4<u32>,
    cell: vec4<f32>,
}

struct Payload {
    color: vec4<f32>,
    depth: f32,
    kind: u32,
    occluded: u32,
    pad: u32,
}

@group(0) @binding(0) var tlas: acceleration_structure;
@group(0) @binding(1) var<uniform> u: Uniforms;
@group(0) @binding(2) var<storage, read> faces: array<Face>;
@group(0) @binding(3) var color_out: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(4) var<storage, read_write> depth_out: array<f32>;
@group(0) @binding(5) var tex_array: texture_2d_array<f32>;
@group(0) @binding(6) var tex_samp: sampler;
@group(0) @binding(7) var<storage, read> mat_layers: array<vec4<u32>>;
@group(0) @binding(8) var macro_array: texture_2d_array<f32>;
@group(0) @binding(9) var<storage, read> mat_macros: array<vec4<u32>>;
@group(0) @binding(10) var<storage, read> mat_blends: array<vec4<u32>>;
@group(0) @binding(11) var<storage, read> mat_side_split: array<vec2<u32>>;
@group(0) @binding(12) var<storage, read> instance_offsets: array<u32>;
@group(0) @binding(13) var motion_out: texture_storage_2d<rg32float, write>;
@group(0) @binding(14) var<uniform> emitters_u: EmitterUniforms;
@group(0) @binding(15) var<uniform> sky_u: SkyUniforms;
// FSR reactive-mask source: transparent-overlay alpha per
// pixel (0 where the opaque/cutout hit won). Written only
// when motion outputs are on (u.jitter.z), like motion_out.
@group(0) @binding(16) var reactive_out: texture_storage_2d<r32float, write>;
// Black-unseen (2026-12-24): background classification on
// primary miss only (lighting::BACKGROUND_WGSL).
@group(0) @binding(17) var<uniform> bg_u: BackgroundUniforms;
@group(0) @binding(18) var<storage, read> bg_grid: array<u32>;

var<ray_payload> payload: Payload;
var<incoming_ray_payload> incoming: Payload;
var<ray_payload> shadow_payload: Payload;
var<ray_payload> overlay_payload: Payload;

const KIND_PRIMARY: u32 = 0u;
const KIND_SHADOW: u32 = 1u;
// RayDesc flag: terminate on first hit (shadow rays only need
// any occluder, not the closest one).
const FLAG_TERMINATE_ON_FIRST_HIT: u32 = 0x4u;
const FLAG_MEMORIZED: u32 = 8u;

@ray_generation
fn ray_generation(
    @builtin(ray_invocation_id) id: vec3<u32>,
) {
    let viewport = vec2<f32>(f32(u.params.x), f32(u.params.y));
    let px = (f32(id.x) + 0.5 + u.jitter.x) / viewport.x;
    let py = (f32(id.y) + 0.5 + u.jitter.y) / viewport.y;
    let ndc = vec2<f32>(px * 2.0 - 1.0, 1.0 - py * 2.0);
    let dir = normalize(
        u.cam_fwd.xyz
        + u.cam_right.xyz * (ndc.x * u.cam_right.w * u.cam_fwd.w)
        + u.cam_up.xyz * (ndc.y * u.cam_fwd.w)
    );
    // SW two-trace transparency: opaque/cutout primary (mask 1),
    // transparent overlay (mask 2) blended over it by cell alpha
    // when nearer. Cutout alpha holes continue the trace from
    // the hole (closest-hit sets pad=1): wgpu31/naga WGSL has no
    // ignoreIntersection, so any-hit cannot reject — declared
    // deviation, re-trace instead (bounded continuations).
    payload = Payload(vec4<f32>(0.0), u.cam_pos.w, KIND_PRIMARY, 0u, 0u);
    var t_min = 0.001;
    for (var cont = 0; cont < 8; cont = cont + 1) {
        payload.pad = 0u;
        let desc = RayDesc(0u, 0x1u, t_min, u.cam_pos.w, u.cam_pos.xyz, dir);
        traceRay(tlas, desc, &payload);
        if (payload.pad == 0u) {
            break;
        }
        t_min = payload.depth + 0.001;
    }
    overlay_payload = Payload(vec4<f32>(0.0), u.cam_pos.w, KIND_PRIMARY, 0u, 0u);
    t_min = 0.001;
    for (var cont = 0; cont < 8; cont = cont + 1) {
        overlay_payload.pad = 0u;
        let desc = RayDesc(0u, 0x2u, t_min, u.cam_pos.w, u.cam_pos.xyz, dir);
        traceRay(tlas, desc, &overlay_payload);
        if (overlay_payload.pad == 0u) {
            break;
        }
        t_min = overlay_payload.depth + 0.001;
    }
    var reactive_alpha = 0.0;
    if (overlay_payload.depth < payload.depth) {
        let a = overlay_payload.color.a;
        payload.color = vec4<f32>(
            mix(payload.color.rgb, overlay_payload.color.rgb, a),
            1.0,
        );
        payload.depth = overlay_payload.depth;
        reactive_alpha = a;
    }
    let idx = id.y * u.params.x + id.x;
    // GPU handover (Step 3): color/motion/reactive are
    // storage textures composition reads directly; depth
    // stays a storage buffer for the existing converters.
    textureStore(color_out, vec2<i32>(id.xy), payload.color);
    depth_out[idx] = payload.depth;
    // Motion vector: reproject the hit point (sky: the
    // max-depth point, rotation-only in effect) into the
    // previous camera; MV = prev_pixel - curr_pixel, in
    // render-resolution pixels. Zero without a previous frame.
    // Jitter-free (FSR slice 0): the ray sampled at
    // pixel + jitter, so curr_pixel includes the jitter —
    // subtracting the integer pixel instead would leave
    // MV ~= jitter on a static camera, which is neither FSR
    // convention (jitter-free MVs, or jitter-cancellation
    // with the previous jitter included).
    var mv = vec2<f32>(0.0);
    if (u.prev_cam_pos.w != 0.0) {
        let hit = u.cam_pos.xyz + dir * payload.depth;
        let rel = hit - u.prev_cam_pos.xyz;
        let prev_depth = dot(rel, u.prev_cam_fwd.xyz);
        if (prev_depth > 1e-4) {
            let ndc_x = dot(rel, u.prev_cam_right.xyz)
                / (prev_depth * u.prev_cam_right.w * u.prev_cam_fwd.w);
            let ndc_y = dot(rel, u.prev_cam_up.xyz)
                / (prev_depth * u.prev_cam_fwd.w);
            let prev_px = vec2<f32>(
                (ndc_x * 0.5 + 0.5) * viewport.x - 0.5,
                (0.5 - ndc_y * 0.5) * viewport.y - 0.5,
            );
            mv = prev_px - (vec2<f32>(f32(id.x), f32(id.y)) + u.jitter.xy);
        }
    }
    if (u.jitter.z != 0.0) {
        textureStore(motion_out, vec2<i32>(id.xy), vec4<f32>(mv, 0.0, 0.0));
        textureStore(
            reactive_out,
            vec2<i32>(id.xy),
            vec4<f32>(reactive_alpha, 0.0, 0.0, 0.0),
        );
    }
}

fn lit_factor(lit: u32) -> f32 {
    // Protocol LitLevel: 0 dark, 1 low, 2 bright-only, 3 lit,
    // 4 bright, 5 memorized. Blank (6) never reaches geometry.
    // Same table as the software tracer's lit_factor.
    switch lit {
        case 0u: { return 0.25; }
        case 1u: { return 0.45; }
        case 2u: { return 0.65; }
        case 3u: { return 0.85; }
        case 4u: { return 1.0; }
        case 5u: { return 0.5; }
        default: { return 0.85; }
    }
}


// SW lit_band_floor: interior probe floor per lit band.
fn lit_band_floor(lit: u32) -> f32 {
    switch lit {
        case 0u: { return 0.06; }
        case 1u: { return 0.18; }
        case 2u: { return 0.34; }
        case 3u: { return 0.54; }
        case 4u: { return 0.80; }
        default: { return 0.0; }
    }
}

const FLAG_CUTOUT: u32 = 2u;
const BLEND_HALF: f32 = 0.5;

// Ray-cone LOD, the software tracer's cone_lod_adj with the
// per-face adjustment log2(cell_size) (fine faces: -5, the
// FINE_LOD_ADJUST mirror).
fn cone_lod(t: f32, n_dot_v: f32, cell_size: f32) -> f32 {
    let dims = textureDimensions(tex_array, 0u);
    let delta = 0.5 * log2(f32(dims.x * dims.y));
    let spread = atan(2.0 * u.cam_fwd.w / f32(u.params.y));
    let w_hit = max(spread * t, 1e-4);
    let cosang = max(abs(n_dot_v), 1e-4);
    var lod = delta + log2(w_hit) - u.tex_params.w * log2(cosang)
        + u.tex_params.z + log2(max(cell_size, 1e-6));
    if lod != lod {
        lod = 0.0;
    }
    let max_mip = f32(textureNumLevels(tex_array) - 1u);
    return clamp(lod, 0.0, max_mip);
}

// Port of the software tracer's tex_albedo (treebuild render):
// palette words, top/side/bottom + axis-split sides, macro top
// with border height-blend, cutout alpha fallback to flat.
// `hitp`/`voxel_min` are coarse grid space (the software
// shader's wpos; its tree_origin is already folded in here).
fn tex_albedo(face: Face, hitp: vec3<f32>, lod: f32) -> vec4<f32> {
    let flat = face.color;
    if u.tex_params.y == 0.0 {
        return flat;
    }
    let material_id = face.data.x;
    if material_id >= arrayLength(&mat_layers) {
        return flat;
    }
    let ml = mat_layers[material_id];
    if ml.w == 0u {
        return flat;
    }
    if (ml.x & 0xC0000000u) == 0x40000000u {
        let first = ml.x & 0xFFFu;
        let slot = (ml.x >> 12u) & 0x3FFFFu;
        let dims = textureDimensions(tex_array, 0u);
        let per = dims.x * dims.y;
        let layer = first + slot / per;
        let texel_idx = slot % per;
        let xy = vec2<i32>(i32(texel_idx % dims.x), i32(texel_idx / dims.x));
        let texel = textureLoad(tex_array, xy, i32(layer), 0);
        if (face.data.z & FLAG_CUTOUT) != 0u && texel.a < 0.5 {
            return vec4<f32>(flat.rgb, texel.a);
        }
        return texel;
    }
    let n = face.normal.xyz;
    let voxel_min = face.cell.xyz;
    var uv = vec2<f32>(0.0, 0.0);
    var layer = ml.y;
    if abs(n.z) > 0.5 {
        uv = vec2<f32>(hitp.x, hitp.y);
        layer = select(ml.z, ml.x, n.z > 0.0);
        if n.z > 0.0 && material_id < arrayLength(&mat_macros) {
            let mm = mat_macros[material_id];
            if mm.w != 0u {
                let muv = vec2<f32>(hitp.x, hitp.y) / f32(mm.z);
                let mlod = max(lod - log2(f32(mm.z)), 0.0);
                let mt = textureSampleLevel(macro_array, tex_samp, muv, i32(mm.x), mlod);
                var top = mt;
                if material_id < arrayLength(&mat_blends) {
                    let mb = mat_blends[material_id];
                    if mb.w != 0u {
                        let nmt = textureSampleLevel(macro_array, tex_samp, muv, i32(mb.x), mlod);
                        let own_h = textureSampleLevel(macro_array, tex_samp, muv, i32(mm.y), mlod).r;
                        let nbr_h = textureSampleLevel(macro_array, tex_samp, muv, i32(mb.y), mlod).r;
                        var dist = 0.0;
                        if mb.z == 0u {
                            dist = (voxel_min.x + face.cell.w) - hitp.x;
                        } else if mb.z == 1u {
                            dist = hitp.x - voxel_min.x;
                        } else if mb.z == 2u {
                            dist = (voxel_min.y + face.cell.w) - hitp.y;
                        } else {
                            dist = hitp.y - voxel_min.y;
                        }
                        let wgt = clamp(0.5 - dist / (2.0 * BLEND_HALF), 0.0, 1.0);
                        if nbr_h + wgt * 2.0 > own_h + (1.0 - wgt) * 2.0 {
                            top = nmt;
                        }
                    }
                }
                if (face.data.z & FLAG_CUTOUT) != 0u && top.a < 0.5 {
                    return vec4<f32>(flat.rgb, top.a);
                }
                return top;
            }
        }
    } else if abs(n.x) > 0.5 {
        uv = vec2<f32>(hitp.y, 1.0 - fract(hitp.z / max(u.tex_params.x, 0.001)));
        if material_id < arrayLength(&mat_side_split) {
            layer = mat_side_split[material_id].x;
        }
    } else {
        uv = vec2<f32>(hitp.x, 1.0 - fract(hitp.z / max(u.tex_params.x, 0.001)));
        if material_id < arrayLength(&mat_side_split) {
            layer = mat_side_split[material_id].y;
        }
    }
    let texel = textureSampleLevel(tex_array, tex_samp, uv, i32(layer), lod);
    if (face.data.z & FLAG_CUTOUT) != 0u && texel.a < 0.5 {
        return vec4<f32>(flat.rgb, texel.a);
    }
    return texel;
}

@closest_hit @incoming_payload(incoming)
fn closest_hit(
    @builtin(primitive_index) primitive_index: u32,
    @builtin(instance_index) instance_index: u32,
    @builtin(ray_t_current_max) hit_t: f32,
    @builtin(world_ray_origin) ray_origin: vec3<f32>,
    @builtin(world_ray_direction) ray_dir: vec3<f32>,
) {
    if (incoming.kind == KIND_SHADOW) {
        incoming.occluded = 1u;
        incoming.depth = hit_t;
        return;
    }
    let face = faces[instance_offsets[instance_index] + primitive_index / 2u];
    let normal = face.normal.xyz;
    let hit_point = ray_origin + ray_dir * hit_t;
    if ((face.data.z & 1024u) != 0u) {
        // Active depicted light source: flat emitter
        // colour, not the palette texel (SW parity).
        var src = face.color.rgb;
        if ((face.data.z & FLAG_MEMORIZED) != 0u) {
            let lum = dot(src, vec3<f32>(0.299, 0.587, 0.114));
            src = mix(src, vec3<f32>(lum), 0.6);
        }
        incoming.color = vec4<f32>(src * 2.2, face.color.a);
        incoming.depth = hit_t;
        return;
    }
    let lod = cone_lod(hit_t, dot(normal, -ray_dir), face.cell.w);
    let albedo4 = tex_albedo(face, hit_point, lod);
    if ((face.data.z & FLAG_CUTOUT) != 0u && albedo4.a < 0.5) {
        // Cutout hole: raygen continues past this hit.
        incoming.pad = 1u;
        incoming.depth = hit_t;
        return;
    }
    var albedo = albedo4.rgb;
    // SW shade() Option B composition, ported term for term
    // (treebuild render shade): memorized pre-desaturation,
    // emissive unlit, hemisphere indirect (AO-scoped), sun+moon
    // direct with one dominant-source shadow ray, overcast
    // collapse, interior floor, water sheen/spec, emitters into
    // direct, lit-band luminance cap on the sum, memorized
    // second-stage desaturation. Declared deviation: no
    // fine_light_normal slope tilt (axis normal shades fine
    // faces; texture selection already used it in SW too).
    if ((face.data.z & FLAG_MEMORIZED) != 0u) {
        let lum = dot(albedo, vec3<f32>(0.299, 0.587, 0.114));
        albedo = mix(albedo, vec3<f32>(lum), 0.6);
    }
    if ((face.data.z & 512u) != 0u) {
        incoming.color = vec4<f32>(albedo * 2.2, face.color.a);
        incoming.depth = hit_t;
        return;
    }
    if ((face.data.z & 4u) != 0u) {
        incoming.color = vec4<f32>(albedo * 1.6, face.color.a);
        incoming.depth = hit_t;
        return;
    }
    let sky_factor = select(0.0, 1.0, (face.data.z & 32u) != 0u);
    // Sheltered shell top (2026-12-24, SW parity): up face of a
    // sheltered occluding cell (bit 7) clamps floor/cap to the
    // enclosed LOW band.
    let eff_lit = select(face.data.y, min(face.data.y, 1u), normal.z > 0.5 && (face.data.z & 128u) != 0u);
    let face_sky = select(sky_factor, 1.0, normal.z > 0.5 && (face.data.z & 64u) != 0u);
    let hemi = mix(sky_u.ground_col.xyz, sky_u.zenith.xyz, normal.z * 0.5 + 0.5);
    let cap = lit_factor(eff_lit);
    // AO shade mode (u.params.w, AoShade): 1 = RTAO, same
    // 8 fixed cosine-weighted hemisphere dirs, radius 2,
    // linear falloff, strength 0.85 as SW shade()'s
    // rtao_ao (assistant defaults). Axis normal only here
    // (no fine slope tilt — declared hwrt deviation), so
    // the tangent frame matches SW coarse hits exactly.
    // 0 = legacy occupancy count in face.data.w (Base);
    // 2 = no shade AO (GTAO mode: the engine depth post
    // pass owns AO, no double AO).
    var ao = 1.0;
    if (u.params.w == 0u) {
        ao = 1.0 - 0.10 * f32(face.data.w);
    }
    if (u.params.w == 1u) {
        let radius = 2.0;
        var a = vec3<f32>(0.0, 0.0, 1.0);
        if (abs(normal.z) > 0.9) {
            a = vec3<f32>(1.0, 0.0, 0.0);
        }
        let t1 = normalize(cross(a, normal));
        let t2 = cross(normal, t1);
        let dirs = array<vec4<f32>, 8>(
            vec4<f32>(0.9063, 0.0, 0.4226, 0.0820),
            vec4<f32>(-0.9063, 0.0, 0.4226, 0.0820),
            vec4<f32>(0.0, 0.9063, 0.4226, 0.0820),
            vec4<f32>(0.0, -0.9063, 0.4226, 0.0820),
            vec4<f32>(0.3536, 0.3536, 0.8660, 0.1680),
            vec4<f32>(-0.3536, 0.3536, 0.8660, 0.1680),
            vec4<f32>(0.3536, -0.3536, 0.8660, 0.1680),
            vec4<f32>(-0.3536, -0.3536, 0.8660, 0.1680),
        );
        var occ = 0.0;
        for (var i = 0; i < 8; i = i + 1) {
            let d = dirs[i];
            let rd = normalize(t1 * d.x + t2 * d.y + normal * d.z);
            shadow_payload = Payload(vec4<f32>(0.0), 0.0, KIND_SHADOW, 0u, 0u);
            let desc = RayDesc(
                FLAG_TERMINATE_ON_FIRST_HIT,
                0x1u,
                0.001,
                radius,
                hit_point + normal * 0.02,
                rd,
            );
            traceRay(tlas, desc, &shadow_payload);
            if (shadow_payload.occluded != 0u) {
                occ = occ + d.w * clamp(1.0 - shadow_payload.depth / radius, 0.0, 1.0);
            }
        }
        ao = 1.0 - 0.85 * occ;
    }
    var indirect = hemi * sky_u.zenith.w;
    var direct = vec3<f32>(0.0);
    let sun_c = sky_u.sun_color.xyz;
    let moon_c = sky_u.moon_color.xyz;
    let sun_i = dot(sun_c, vec3<f32>(0.299, 0.587, 0.114));
    let moon_i = dot(moon_c, vec3<f32>(0.299, 0.587, 0.114));
    let dom_i = max(sun_i, moon_i);
    if (dom_i < 0.18) {
        indirect = indirect + hemi * dom_i;
    } else {
        let moon_dom = moon_i > sun_i;
        var dom_vis = 1.0;
        if (u.params.z != 0u) {
            let dom_dir = select(sky_u.sun_dir.xyz, sky_u.moon_dir.xyz, moon_dom);
            shadow_payload = Payload(vec4<f32>(0.0), 0.0, KIND_SHADOW, 0u, 0u);
            let desc = RayDesc(
                FLAG_TERMINATE_ON_FIRST_HIT,
                0x1u,
                0.001,
                u.cam_pos.w,
                hit_point + normal * 0.01,
                dom_dir,
            );
            traceRay(tlas, desc, &shadow_payload);
            dom_vis = select(1.0, 0.0, shadow_payload.occluded != 0u);
        }
        let sun_vis = select(dom_vis, 1.0, moon_dom);
        let moon_vis = select(1.0, dom_vis, moon_dom);
        direct = direct + (sun_c * max(dot(normal, sky_u.sun_dir.xyz), 0.0) * sun_vis
            + moon_c * max(dot(normal, sky_u.moon_dir.xyz), 0.0) * moon_vis) * face_sky;
    }
    indirect = indirect * ao;
    if (sky_factor == 0.0) {
        let fl = lit_band_floor(eff_lit);
        if (fl > 0.0) {
            let hemi_lum = dot(hemi, vec3<f32>(0.299, 0.587, 0.114));
            let tint = clamp(hemi / max(hemi_lum, 1e-4), vec3<f32>(0.0), vec3<f32>(2.0));
            indirect = max(indirect, tint * fl);
        }
    }
    // Wall-cutaway stub cut face (Joey 2026-12-24):
    // FLAG_CUT_STUB (bit 8) up faces darken, mirroring
    // raster + SW RT.
    if ((face.data.z & 256u) != 0u && normal.z > 0.5) {
        albedo = albedo * 0.6;
    }
    var spec_add = 0.0;
    if ((face.data.z & 16u) != 0u && normal.z > 0.5) {
        let v = -ray_dir;
        let fres = pow(1.0 - max(dot(normal, v), 0.0), 3.0);
        albedo = mix(albedo, vec3<f32>(0.55, 0.65, 0.75), fres * 0.45);
        let hv = normalize(sky_u.sun_dir.xyz + v);
        spec_add = pow(max(dot(normal, hv), 0.0), 64.0) * 0.35;
    }
    // Addendum 11 emitters into direct, before the cap (SW).
    let ecount = emitter_count(emitters_u);
    for (var i = 0; i < ecount; i = i + 1) {
        let epos = emitter_pos(emitters_u, i);
        let to_e = epos - hit_point;
        let d = length(to_e);
        var vis = 1.0;
        if (u.params.z != 0u && d > 1e-3) {
            shadow_payload = Payload(vec4<f32>(0.0), 0.0, KIND_SHADOW, 0u, 0u);
            let desc = RayDesc(
                FLAG_TERMINATE_ON_FIRST_HIT,
                0x1u,
                0.001,
                u.cam_pos.w,
                hit_point + normal * 0.01,
                to_e / d,
            );
            traceRay(tlas, desc, &shadow_payload);
            // 0.6 self-shadow guard, mirroring SW RT (lamp head
            // voxels must not shadow their own pool).
            if (shadow_payload.occluded != 0u && shadow_payload.depth < d - 0.6) {
                vis = 0.0;
            }
        }
        direct = direct + emitter_term(emitters_u, i, hit_point, vis);
    }
    let total = direct + indirect;
    let total_lum = dot(total, vec3<f32>(0.299, 0.587, 0.114));
    var capped = total;
    if (total_lum > cap) {
        capped = total * (cap / total_lum);
    }
    var rgb = albedo * capped;
    if ((face.data.z & FLAG_MEMORIZED) != 0u) {
        let clum = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
        rgb = mix(vec3<f32>(clum), rgb, 0.30);
    }
    incoming.color = vec4<f32>(rgb + vec3<f32>(spec_add) * cap, face.color.a);
    incoming.depth = hit_t;
}

@miss @incoming_payload(incoming)
fn miss(
    @builtin(world_ray_origin) ray_origin: vec3<f32>,
    @builtin(world_ray_direction) ray_dir: vec3<f32>,
) {
    if (incoming.kind == KIND_SHADOW) {
        incoming.occluded = 0u;
        return;
    }
    // Black-unseen: classify the primary miss — black
    // where the player cannot see, sky where the walk
    // escapes (or ForceSky). Shadow misses returned above,
    // unchanged.
    if !bg_is_sky(ray_origin, ray_dir) {
        incoming.color = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        incoming.depth = u.cam_pos.w;
        return;
    }
    // Shared sky function (lighting::SKY_WGSL), grid space.
    let rgb = sky_color(ray_dir, ray_dir.z, sky_u);
    incoming.color = vec4<f32>(rgb, 1.0);
    incoming.depth = u.cam_pos.w;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_struct_layouts_match_wgsl_rows() {
        // 11 vec4 rows of uniforms, 4 vec4 rows per face.
        assert_eq!(std::mem::size_of::<HwUniforms>(), 11 * 16);
        assert_eq!(std::mem::size_of::<FaceGpu>(), 4 * 16);
    }
}

/// GPU mip generation for texture arrays: the compute twin of
/// treebuild's CPU `lod::mip_chain` (premultiplied 2x2
/// downsample + alpha-coverage rescale to level 0's mean
/// alpha). Modes: 0 = sum level-0 alpha per layer into
/// `sums[layer]`; 1 = downsample src mip to dst mip, summing
/// generated alpha into `sums[layers + layer]`; 2 = rescale
/// alpha coverage (src = generated mip, dst = scratch array
/// the caller copies back). Only level 0 crosses the bus.
pub const MIP_WGSL: &str = r#"
struct Params {
    src_size: u32,
    dst_size: u32,
    layers: u32,
    mode: u32,
}

@group(0) @binding(0) var src: texture_2d_array<f32>;
@group(0) @binding(1) var dst: texture_storage_2d_array<rgba8unorm, write>;
@group(0) @binding(2) var<storage, read_write> sums: array<atomic<u32>>;
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.z >= p.layers {
        return;
    }
    if p.mode == 0u {
        if id.x >= p.src_size || id.y >= p.src_size {
            return;
        }
        let a = textureLoad(src, vec2<i32>(id.xy), i32(id.z), 0).a;
        atomicAdd(&sums[id.z], u32(round(a * 255.0)));
        return;
    }
    if id.x >= p.dst_size || id.y >= p.dst_size {
        return;
    }
    if p.mode == 1u {
        var sum = vec4<f32>(0.0);
        for (var dy = 0u; dy < 2u; dy++) {
            for (var dx = 0u; dx < 2u; dx++) {
                let sx = min(id.x * 2u + dx, p.src_size - 1u);
                let sy = min(id.y * 2u + dy, p.src_size - 1u);
                let px = textureLoad(src, vec2<i32>(vec2<u32>(sx, sy)), i32(id.z), 0);
                sum += vec4<f32>(px.rgb * px.a, px.a);
            }
        }
        let mean_a = sum.a / 4.0;
        var rgb = vec3<f32>(0.0);
        if mean_a > 0.001 {
            rgb = (sum.rgb / 4.0) / mean_a;
        }
        textureStore(dst, id.xy, id.z, vec4<f32>(rgb, mean_a));
        atomicAdd(&sums[p.layers + id.z], u32(round(mean_a * 255.0)));
        return;
    }
    // Mode 2: alpha-coverage rescale. src_size carries the
    // level-0 edge (target mean denominator), dst_size the
    // generated level's edge.
    let px = textureLoad(src, vec2<i32>(id.xy), i32(id.z), 0);
    let target_mean = f32(atomicLoad(&sums[id.z])) / f32(p.src_size * p.src_size);
    let cur_mean = f32(atomicLoad(&sums[p.layers + id.z])) / f32(p.dst_size * p.dst_size);
    var out = px;
    if target_mean > 0.0 && cur_mean > 0.0 && target_mean < 255.0 {
        let factor = target_mean / cur_mean;
        if abs(factor - 1.0) >= 1e-6 {
            let a = clamp(round(px.a * 255.0 * factor), 0.0, 255.0) / 255.0;
            var rgb = px.rgb;
            if a <= 0.0 {
                rgb = vec3<f32>(0.0);
            }
            out = vec4<f32>(rgb, a);
        }
    }
    textureStore(dst, id.xy, id.z, out);
}
"#;
