//! FSR upscaling: engine-side inputs + pass-through upscale
//! (dispatch plan slice 1) and the caps-gated dispatch stub
//! (slice 3, PC-verified).
//!
//! Slice 1 (landed): the engine traces at render resolution
//! through hwrt, composites overlays there (D1=A), and this
//! module builds every FSR input texture on the engine
//! device — `Rg16Float` motion vectors uploaded from the
//! ring's f32 pairs, `R32Float` inverted-infinite device
//! depth converted from linear ray distance, `R8Unorm`
//! reactive mask seeded from the transparent overlay and
//! written by the overlay passes — pooled in [`FsrScratch`]
//! (held by `frame::FrameScratch`). A bilinear pass-through
//! stands in for dispatch so sizing/post/UI/capture gate on
//! the VM; post and UI run at display resolution over a
//! nearest-upscaled display depth.
//!
//! DECLARED STUB, honestly: the ffx C API signatures
//! (`ffxCreateContext` / `ffxDispatch` / `ffxDestroyContext` /
//! `ffxQuery` struct layouts) cannot be verified from any
//! local source on this VM, and the SDK/DLL must not be
//! downloaded here. So the dispatch half implements
//! everything around the call — mode/env handling, the caps
//! ladder decision, runtime DLL load, entry-point presence
//! check — and then returns a declared `Unsupported` instead
//! of calling through invented signatures. On Joey's PC,
//! with the signed DLL present, slice 2/3 fill in the
//! verified ffx structs and the hal image interop, replacing
//! the pass-through; until then an on-mode traces at render
//! resolution and pass-through upscales, logged once. FSR is
//! off by default (D1) and frame generation is out (D2).

use std::fmt;
use std::sync::OnceLock;

use hwrt::{FsrMode, FsrSupport};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsrError {
    /// FSR cannot run here; caller traces at native res.
    /// The string is the human-readable rung reason.
    Unsupported(String),
}

impl fmt::Display for FsrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FsrError::Unsupported(msg) => write!(f, "FSR unsupported: {msg}"),
        }
    }
}

impl std::error::Error for FsrError {}

/// What a requested mode + caps rung decide, before any DLL
/// is touched. Pure, unit-tested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsrDecision {
    /// Mode off: native tracing, no FSR anything.
    Off,
    /// Mode on but caps rung forbids it: native tracing with
    /// this reason for the log / Options disabled-reason.
    FallbackNative(String),
    /// Mode on and caps allow attempting DLL dispatch.
    AttemptDispatch,
}

pub fn decide(mode: FsrMode, support: FsrSupport) -> FsrDecision {
    if !mode.is_on() {
        return FsrDecision::Off;
    }
    match support {
        FsrSupport::None => FsrDecision::FallbackNative(
            "caps rung is None (no signed FSR DLL beside the executable)".into(),
        ),
        FsrSupport::Ml | FsrSupport::Analytical => FsrDecision::AttemptDispatch,
    }
}

/// Entry points the dispatch needs, by their documented ffx
/// names. Presence is checked; none are called until their
/// signatures are verified against the SDK headers on PC.
const FFX_SYMBOLS: [&[u8]; 4] = [
    b"ffxCreateContext\0",
    b"ffxDispatch\0",
    b"ffxDestroyContext\0",
    b"ffxQuery\0",
];

/// A loaded FSR DLL ready to dispatch. Construction currently
/// always ends in the declared `Unsupported` (see module
/// docs); the type exists so the engine wiring and fallback
/// ladder are final-shape.
pub struct FsrUpscaler {
    _library: libloading::Library,
    pub mode: FsrMode,
    pub support: FsrSupport,
}

impl FsrUpscaler {
    pub fn try_create(mode: FsrMode) -> Result<Self, FsrError> {
        let caps = hwrt::probe_caps()
            .map_err(|e| FsrError::Unsupported(format!("caps probe failed: {e}")))?;
        Self::try_create_with_caps(mode, caps.fsr)
    }

    pub fn try_create_with_caps(mode: FsrMode, support: FsrSupport) -> Result<Self, FsrError> {
        match decide(mode, support) {
            FsrDecision::Off => Err(FsrError::Unsupported("FSR mode is off".into())),
            FsrDecision::FallbackNative(reason) => Err(FsrError::Unsupported(reason)),
            FsrDecision::AttemptDispatch => {
                let path = hwrt::fsr_dll_path().ok_or_else(|| {
                    FsrError::Unsupported(
                        "caps allowed FSR but the signed DLL path vanished".into(),
                    )
                })?;
                // SAFETY: loading a DLL runs its initializers;
                // this is AMD's signed FSR DLL beside the exe,
                // the documented distribution. Symbol lookups
                // below are presence checks only — nothing is
                // called through an unverified signature.
                let library = unsafe { libloading::Library::new(&path) }.map_err(|e| {
                    FsrError::Unsupported(format!("loading {}: {e}", path.display()))
                })?;
                for symbol in FFX_SYMBOLS {
                    let found: Result<libloading::Symbol<*const ()>, _> =
                        unsafe { library.get(symbol) };
                    if found.is_err() {
                        return Err(FsrError::Unsupported(format!(
                            "{} lacks entry point {}",
                            path.display(),
                            String::from_utf8_lossy(&symbol[..symbol.len() - 1])
                        )));
                    }
                }
                Err(FsrError::Unsupported(
                    "FSR DLL present with ffx entry points, but dispatch signatures \
                     are unverified on this machine; PC verification against the \
                     SDK 2.4 headers is required before calling through them"
                        .into(),
                ))
            }
        }
    }
}

/// Is FSR dispatch actually live (an upscaler running
/// on the frame)? Today: never — dispatch is the
/// declared stub above and every mode falls back to
/// native tracing. This is the one switch the TAA
/// effective-AA decision (`video::taa_effective`) reads:
/// when dispatch lands, this returns true while an
/// upscaler is active and TAA stands down (FSR's own
/// temporal accumulation owns the frame).
pub fn dispatch_live() -> bool {
    false
}

/// Attempt FSR creation once per process for `mode`; returns
/// the fallback reason to log, or `None` when mode is off.
/// (When dispatch lands, this caches the upscaler instead.)
pub fn attempt_once(mode: FsrMode) -> Option<String> {
    if !mode.is_on() {
        return None;
    }
    static ATTEMPT: OnceLock<Option<String>> = OnceLock::new();
    ATTEMPT
        .get_or_init(|| match FsrUpscaler::try_create(mode) {
            Ok(_) => None,
            Err(FsrError::Unsupported(reason)) => Some(reason),
        })
        .clone()
}

// ---------------------------------------------------------------------
// Slice 1: engine-side FSR inputs + pass-through upscale
// ---------------------------------------------------------------------

/// Reactive-mask ceiling: AMD's guidance clamps reactive
/// alpha around 0.9 so history is never fully discarded by
/// one overlay pixel.
pub const REACTIVE_MAX: f32 = 0.9;

/// Near plane for the inverted-infinite depth conversion,
/// matching the engine projection (`fxwire::RtDepthConvert`
/// uses the same 0.1).
pub const FSR_NEAR: f32 = 0.1;

/// Resolve the effective FSR mode: `CDDA_VOXEL_FSR` in the
/// environment overrides the caller's mode (env first, until
/// the slice-4 Options row becomes the caller). Pure form for
/// tests; [`effective_mode`] reads the environment.
pub fn resolve_mode(args_mode: FsrMode, env: Option<&str>) -> FsrMode {
    match env {
        Some(value) => FsrMode::parse_env(Some(value)),
        None => args_mode,
    }
}

pub fn effective_mode(args_mode: FsrMode) -> FsrMode {
    resolve_mode(args_mode, std::env::var("CDDA_VOXEL_FSR").ok().as_deref())
}

/// Log a native-resolution fallback once per process (raster
/// renderer, software tracer, hwrt failure): FSR is hw-RT-only
/// in v1, and the reason must be visible, not silent.
pub fn log_native_fallback_once(reason: &str) {
    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("[fsr] {reason}; tracing at native resolution");
    }
}

/// CPU reference for the depth conversion the GPU pass below
/// runs: linear ray distance `t` at `pixel` (traced with
/// sub-pixel `jitter`) to inverted-infinite device depth
/// `d = near / view_z`, where view-Z is `t` projected onto
/// the view axis through the jittered ray direction (the same
/// cos correction `fxwire::RtDepthConvert` applies, plus the
/// jitter the tracer actually sampled with). Sky/miss
/// (`t >= max_dist`) is 0, the far value of an inverted
/// infinite projection.
pub fn inverted_infinite_depth(
    t: f32,
    pixel: (u32, u32),
    jitter: [f32; 2],
    size: (u32, u32),
    tan_half_fov_y: f32,
    aspect: f32,
    max_dist: f32,
) -> f32 {
    if t >= max_dist {
        return 0.0;
    }
    let px = (pixel.0 as f32 + 0.5 + jitter[0]) / size.0.max(1) as f32;
    let py = (pixel.1 as f32 + 0.5 + jitter[1]) / size.1.max(1) as f32;
    let ndc_x = px * 2.0 - 1.0;
    let ndc_y = 1.0 - py * 2.0;
    let ax = ndc_x * tan_half_fov_y * aspect;
    let ay = ndc_y * tan_half_fov_y;
    let view_z = t / (1.0 + ax * ax + ay * ay).sqrt();
    FSR_NEAR / view_z
}

/// f32 -> f16 bits, round-to-nearest-even, clamped to the
/// f16 finite range (motion vectors are pixel-space and
/// finite; NaN maps to 0 rather than poisoning the texture).
/// Hand-rolled to avoid a new direct dependency for one
/// conversion; unit-tested against known bit patterns.
pub fn f32_to_f16(value: f32) -> u16 {
    if value.is_nan() {
        return 0;
    }
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x7f_ffff;
    if exp == 0xff {
        // Infinity clamps to the largest finite f16.
        return sign | 0x7bff;
    }
    let e = exp - 127 + 15;
    if e >= 31 {
        return sign | 0x7bff;
    }
    if e <= 0 {
        // Subnormal f16 (or zero): shift the implicit bit in.
        if e < -10 {
            return sign;
        }
        let m = frac | 0x80_0000;
        let shift = (14 - e) as u32;
        let mut half = (m >> shift) as u16;
        let rem = m & ((1u32 << shift) - 1);
        let halfway = 1u32 << (shift - 1);
        if rem > halfway || (rem == halfway && half & 1 == 1) {
            half += 1;
        }
        return sign | half;
    }
    let mut half = sign | ((e as u16) << 10) | ((frac >> 13) as u16);
    let rem = frac & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && half & 1 == 1) {
        half += 1;
        // Rounding can carry into the exponent; if it reaches
        // the infinity encoding, clamp back to max finite.
        if half & 0x7c00 == 0x7c00 {
            half = sign | 0x7bff;
        }
    }
    half
}

/// f16 bits -> f32 (gate readback of the MV texture).
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x3ff) as f32;
    match exp {
        0 => sign * (frac / 1024.0) * f32::powi(2.0, -14),
        31 => {
            if frac == 0.0 {
                sign * f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => sign * (1.0 + frac / 1024.0) * f32::powi(2.0, exp - 15),
    }
}

/// One frame's FSR input textures on the engine device,
/// pooled in [`FsrScratch`] and reused across frames of the
/// same sizes. Color is the composition's own render-res
/// texture (not held here); these are the three inputs the
/// composition does not already produce.
pub struct FsrInputs {
    pub mode: FsrMode,
    pub render_size: (u32, u32),
    pub display_size: (u32, u32),
    pub jitter: [f32; 2],
    pub reset: bool,
    /// `Rg16Float`, render res, jitter-free MVs in pixels.
    pub motion: wgpu::Texture,
    /// `R32Float`, render res, inverted-infinite device depth.
    pub depth: wgpu::Texture,
    /// `R8Unorm`, render res, reactive mask (seeded from the
    /// transparent overlay, max-blended by overlay passes).
    pub reactive: wgpu::Texture,
}

impl FsrInputs {
    pub fn motion_view(&self) -> wgpu::TextureView {
        self.motion.create_view(&Default::default())
    }
    pub fn depth_view(&self) -> wgpu::TextureView {
        self.depth.create_view(&Default::default())
    }
    pub fn reactive_view(&self) -> wgpu::TextureView {
        self.reactive.create_view(&Default::default())
    }
}

/// Step 3 convert pass: hwrt motion (Rg32Float) + reactive
/// alpha (R32Float) -> FSR inputs (Rg16Float + R8Unorm
/// clamped to REACTIVE_MAX), one MRT pass. Replaces the CPU
/// f32->f16 / clamp uploads.
const MV_CONVERT_SHADER: &str = r#"
@group(0) @binding(0) var motion_src: texture_2d<f32>;
@group(0) @binding(1) var reactive_src: texture_2d<f32>;
struct VsOut { @builtin(position) clip: vec4<f32> };
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let x = f32(i32(vi & 1u) * 4 - 1);
    let y = f32(i32(vi >> 1u) * 4 - 1);
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    return out;
}
struct FsOut {
    @location(0) motion: vec2<f32>,
    @location(1) reactive: f32,
};
@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> FsOut {
    let px = vec2<i32>(pos.xy);
    var out: FsOut;
    out.motion = textureLoad(motion_src, px, 0).xy;
    out.reactive = clamp(textureLoad(reactive_src, px, 0).x, 0.0, 0.9);
    return out;
}
"#;

struct FsrPipelines {
    depth_convert: wgpu::RenderPipeline,
    depth_convert_layout: wgpu::BindGroupLayout,
    mv_convert: wgpu::RenderPipeline,
    mv_convert_layout: wgpu::BindGroupLayout,
    upscale: wgpu::RenderPipeline,
    upscale_layout: wgpu::BindGroupLayout,
    upscale_sampler: wgpu::Sampler,
    display_depth: wgpu::RenderPipeline,
    display_depth_layout: wgpu::BindGroupLayout,
}

const DEPTH_CONVERT_SHADER: &str = r#"
struct U {
    tan_aspect: vec2<f32>,   // tan(half fov y), aspect
    viewport: vec2<f32>,     // render size
    jitter: vec2<f32>,       // sub-pixel jitter applied to the trace
    max_dist: f32, near: f32,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> dist: array<f32>;

struct VsOut { @builtin(position) clip: vec4<f32> };
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    return out;
}

@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) f32 {
    let px = vec2<i32>(pos.xy);
    let idx = px.y * i32(u.viewport.x) + px.x;
    let t = dist[idx];
    if (t >= u.max_dist) { return 0.0; }
    // Jittered ray direction, exactly as raygen built it:
    // sampled at pixel + jitter.
    let ndc = vec2<f32>(
        ((pos.x + u.jitter.x) / u.viewport.x) * 2.0 - 1.0,
        1.0 - ((pos.y + u.jitter.y) / u.viewport.y) * 2.0
    );
    let ax = ndc.x * u.tan_aspect.x * u.tan_aspect.y;
    let ay = ndc.y * u.tan_aspect.x;
    let view_z = t / sqrt(1.0 + ax * ax + ay * ay);
    return u.near / view_z;
}
"#;

const UPSCALE_SHADER: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct VsOut { @builtin(position) clip: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let x = f32(i32(vi & 1u) * 4 - 1);
    let y = f32(i32(vi & 2u) * 2 - 1);
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}
@fragment fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, input.uv);
}
"#;

const DISPLAY_DEPTH_SHADER: &str = r#"
struct U { render_size: vec2<f32>, display_size: vec2<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_depth_2d;
struct VsOut { @builtin(position) clip: vec4<f32> };
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    return out;
}
struct FsOut { @builtin(frag_depth) z: f32 };
@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> FsOut {
    // Nearest source texel: display depth for post DoF must
    // not blend across silhouettes.
    let src_px = min(
        vec2<i32>(pos.xy * u.render_size / u.display_size),
        vec2<i32>(u.render_size) - vec2<i32>(1)
    );
    var out: FsOut;
    out.z = textureLoad(src, src_px, 0);
    return out;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DepthConvertUniforms {
    tan_aspect: [f32; 2],
    viewport: [f32; 2],
    jitter: [f32; 2],
    max_dist: f32,
    near: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DisplayDepthUniforms {
    render_size: [f32; 2],
    display_size: [f32; 2],
}

fn input_texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

impl FsrPipelines {
    fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let uniform_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let make = |label: &str,
                    shader_src: &str,
                    layout: &wgpu::BindGroupLayout,
                    targets: &[Option<wgpu::ColorTargetState>],
                    depth_format: Option<wgpu::TextureFormat>| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(shader_src.into()),
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &[Some(layout)],
                        immediate_size: 0,
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets,
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: depth_format.map(|format| wgpu::DepthStencilState {
                    format,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let depth_convert_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fsr-depth-convert-layout"),
                entries: &[
                    uniform_entry(0),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let depth_convert = make(
            "fsr-depth-convert",
            DEPTH_CONVERT_SHADER,
            &depth_convert_layout,
            &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::R32Float,
                blend: None,
                write_mask: wgpu::ColorWrites::RED,
            })],
            None,
        );

        let upscale_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fsr-upscale-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let upscale = make(
            "fsr-pass-through-upscale",
            UPSCALE_SHADER,
            &upscale_layout,
            &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            None,
        );
        let upscale_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fsr-upscale-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let display_depth_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fsr-display-depth-layout"),
                entries: &[
                    uniform_entry(0),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let display_depth = make(
            "fsr-display-depth",
            DISPLAY_DEPTH_SHADER,
            &display_depth_layout,
            &[],
            Some(wgpu::TextureFormat::Depth32Float),
        );

        let mv_convert_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fsr-mv-convert-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let mv_convert = make(
            "fsr-mv-convert",
            MV_CONVERT_SHADER,
            &mv_convert_layout,
            &[
                Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rg16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN,
                }),
                Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::RED,
                }),
            ],
            None,
        );

        Self {
            depth_convert,
            depth_convert_layout,
            mv_convert,
            mv_convert_layout,
            upscale,
            upscale_layout,
            upscale_sampler,
            display_depth,
            display_depth_layout,
        }
    }
}

/// Pooled FSR state held by `frame::FrameScratch`: input
/// textures + pipelines reused across frames, the display
/// depth texture, and the native-fallback latch (once the
/// software tracer/raster has forced native for this session,
/// later frames skip the render-res attempt entirely).
#[derive(Default)]
pub struct FsrScratch {
    pub inputs: Option<FsrInputs>,
    display_depth: Option<((u32, u32), wgpu::Texture, wgpu::TextureView)>,
    pipelines: Option<FsrPipelines>,
    /// HDR plan phase 1: the format `pipelines` was built
    /// for; a flip rebuilds instead of silently reusing
    /// the first format forever.
    pipelines_format: Option<wgpu::TextureFormat>,
    pub native_fallback: bool,
}

impl FsrScratch {
    fn pipelines(
        &mut self,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
    ) -> &FsrPipelines {
        if self.pipelines_format != Some(color_format) {
            self.pipelines = None;
            self.pipelines_format = Some(color_format);
        }
        self.pipelines
            .get_or_insert_with(|| FsrPipelines::new(device, color_format))
    }

    /// Build (or reuse) the input textures for one hwrt frame
    /// and fill them: MV upload (f32 -> Rg16Float), depth
    /// conversion (linear t -> R32Float inverted-infinite),
    /// reactive seed (transparent-overlay alpha clamped to
    /// [`REACTIVE_MAX`]). The overlay passes max-blend their
    /// alpha into the reactive texture afterwards.
    pub fn prepare_inputs(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &crate::rt::RtFrameOut,
        display_size: (u32, u32),
        color_format: wgpu::TextureFormat,
    ) {
        let render_size = frame.size;
        let reuse = self
            .inputs
            .as_ref()
            .is_some_and(|i| i.render_size == render_size && i.display_size == display_size);
        if !reuse {
            // No STORAGE_BINDING on the inputs: FSR reads them
            // as sampled images (SHADER_READ_ONLY_OPTIMAL),
            // and Rg16Float storage is optional in Vulkan
            // (absent on lavapipe). Only the slice-3 output
            // texture needs storage (GENERAL).
            self.inputs = Some(FsrInputs {
                mode: frame.fsr_mode,
                render_size,
                display_size,
                jitter: frame.jitter,
                reset: frame.reset,
                motion: input_texture(
                    device,
                    "fsr-motion-vectors",
                    render_size,
                    wgpu::TextureFormat::Rg16Float,
                    wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
                depth: input_texture(
                    device,
                    "fsr-depth",
                    render_size,
                    wgpu::TextureFormat::R32Float,
                    wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
                reactive: input_texture(
                    device,
                    "fsr-reactive-mask",
                    render_size,
                    wgpu::TextureFormat::R8Unorm,
                    wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
            });
        }
        let inputs = self.inputs.as_mut().expect("inputs prepared");
        inputs.mode = frame.fsr_mode;
        inputs.jitter = frame.jitter;
        inputs.reset = frame.reset;
        let (width, height) = render_size;

        // Motion + reactive convert pass (Step 3): hwrt
        // Rg32Float/R32Float textures -> Rg16Float/R8Unorm
        // FSR inputs, reactive clamped to REACTIVE_MAX in
        // shader. No CPU upload. The caller guarantees the
        // HW frame carries both textures (FSR branch check).
        {
            let (mv_convert_layout, mv_convert) = {
                let pipelines = self.pipelines(device, color_format);
                (
                    pipelines.mv_convert_layout.clone(),
                    pipelines.mv_convert.clone(),
                )
            };
            let motion_src = frame
                .motion
                .as_ref()
                .expect("FSR inputs require HW motion texture")
                .create_view(&Default::default());
            let reactive_src = frame
                .reactive
                .as_ref()
                .expect("FSR inputs require HW reactive texture")
                .create_view(&Default::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fsr-mv-convert-bg"),
                layout: &mv_convert_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&motion_src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&reactive_src),
                    },
                ],
            });
            let inputs = self.inputs.as_ref().expect("inputs prepared");
            let motion_view = inputs.motion.create_view(&Default::default());
            let reactive_view = inputs.reactive.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fsr-mv-convert-encoder"),
            });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("fsr-mv-convert-pass"),
                    color_attachments: &[
                        Some(wgpu::RenderPassColorAttachment {
                            view: &motion_view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        }),
                        Some(wgpu::RenderPassColorAttachment {
                            view: &reactive_view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        }),
                    ],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&mv_convert);
                pass.set_bind_group(0, &bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            queue.submit([encoder.finish()]);
        }

        // Depth conversion pass over the tracer's linear
        // distance buffer. Pipeline handles are cloned: the
        // depth view below borrows self.inputs.
        let (depth_convert_layout, depth_convert) = {
            let pipelines = self.pipelines(device, color_format);
            (
                pipelines.depth_convert_layout.clone(),
                pipelines.depth_convert.clone(),
            )
        };
        use wgpu::util::DeviceExt;
        let uniforms = DepthConvertUniforms {
            tan_aspect: [
                (frame.camera.fov_y_deg.to_radians() * 0.5).tan(),
                frame.camera.aspect,
            ],
            viewport: [width as f32, height as f32],
            jitter: frame.jitter,
            max_dist: frame.max_dist,
            near: FSR_NEAR,
        };
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fsr-depth-convert-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fsr-depth-convert-bg"),
            layout: &depth_convert_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: frame.depth.as_entire_binding(),
                },
            ],
        });
        let depth_view = self.inputs.as_ref().expect("inputs").depth_view();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fsr-depth-convert-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fsr-depth-convert-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &depth_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&depth_convert);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }

    /// Pass-through bilinear upscale (slice 1 stand-in for
    /// dispatch): render-res composed color -> display-res
    /// texture in the composition format. Slice 3 replaces
    /// this call with `ffxDispatch` over [`FsrInputs`].
    pub fn upscale_pass_through(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Texture,
        display_size: (u32, u32),
        color_format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        let out = input_texture(
            device,
            "fsr-upscaled",
            display_size,
            color_format,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let out_view = out.create_view(&Default::default());
        let src_view = src.create_view(&Default::default());
        let pipelines = self.pipelines(device, color_format);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fsr-upscale-bg"),
            layout: &pipelines.upscale_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&pipelines.upscale_sampler),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fsr-upscale-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fsr-pass-through-upscale-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipelines.upscale);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        out
    }

    /// Display-resolution projected depth for post (D1=A):
    /// nearest-upscale of the render-res projected depth the
    /// overlay passes tested against. Pooled by display size.
    pub fn display_depth_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        render_depth_view: &wgpu::TextureView,
        render_size: (u32, u32),
        display_size: (u32, u32),
        color_format: wgpu::TextureFormat,
    ) -> wgpu::TextureView {
        let reuse = self
            .display_depth
            .as_ref()
            .is_some_and(|(size, _, _)| *size == display_size);
        if !reuse {
            let texture = input_texture(
                device,
                "fsr-display-depth",
                display_size,
                wgpu::TextureFormat::Depth32Float,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let view = texture.create_view(&Default::default());
            self.display_depth = Some((display_size, texture, view));
        }
        let (display_depth_layout, display_depth_pipeline) = {
            let pipelines = self.pipelines(device, color_format);
            (
                pipelines.display_depth_layout.clone(),
                pipelines.display_depth.clone(),
            )
        };
        use wgpu::util::DeviceExt;
        let uniforms = DisplayDepthUniforms {
            render_size: [render_size.0 as f32, render_size.1 as f32],
            display_size: [display_size.0 as f32, display_size.1 as f32],
        };
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fsr-display-depth-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fsr-display-depth-bg"),
            layout: &display_depth_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(render_depth_view),
                },
            ],
        });
        let view = self
            .display_depth
            .as_ref()
            .expect("display depth")
            .2
            .clone();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("fsr-display-depth-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fsr-display-depth-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&display_depth_pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_ladder() {
        assert_eq!(decide(FsrMode::Off, FsrSupport::Ml), FsrDecision::Off);
        assert_eq!(decide(FsrMode::Off, FsrSupport::None), FsrDecision::Off);
        assert!(matches!(
            decide(FsrMode::Quality, FsrSupport::None),
            FsrDecision::FallbackNative(_)
        ));
        assert_eq!(
            decide(FsrMode::Quality, FsrSupport::Ml),
            FsrDecision::AttemptDispatch
        );
        assert_eq!(
            decide(FsrMode::Performance, FsrSupport::Analytical),
            FsrDecision::AttemptDispatch
        );
    }

    #[test]
    fn no_dll_rung_falls_back_cleanly() {
        // The VM path: caps rung None => declared Unsupported,
        // never a panic, whatever mode was requested.
        for mode in [
            FsrMode::Quality,
            FsrMode::Balanced,
            FsrMode::Performance,
            FsrMode::UltraPerformance,
        ] {
            match FsrUpscaler::try_create_with_caps(mode, FsrSupport::None) {
                Err(FsrError::Unsupported(reason)) => {
                    assert!(reason.contains("DLL"), "reason: {reason}");
                }
                Ok(_) => panic!("FSR created without a DLL rung"),
            }
        }
    }

    #[test]
    fn off_mode_never_attempts() {
        assert!(attempt_once(FsrMode::Off).is_none());
        assert!(matches!(
            FsrUpscaler::try_create_with_caps(FsrMode::Off, FsrSupport::Ml),
            Err(FsrError::Unsupported(_))
        ));
    }

    #[test]
    fn env_override_wins_over_args_mode() {
        assert_eq!(resolve_mode(FsrMode::Quality, None), FsrMode::Quality);
        assert_eq!(
            resolve_mode(FsrMode::Off, Some("performance")),
            FsrMode::Performance
        );
        assert_eq!(resolve_mode(FsrMode::Quality, Some("off")), FsrMode::Off);
    }

    #[test]
    fn f16_conversion_known_values() {
        assert_eq!(f32_to_f16(0.0), 0x0000);
        assert_eq!(f32_to_f16(1.0), 0x3c00);
        assert_eq!(f32_to_f16(-2.0), 0xc000);
        assert_eq!(f32_to_f16(0.5), 0x3800);
        assert_eq!(f32_to_f16(65504.0), 0x7bff);
        assert_eq!(f32_to_f16(1.0e9), 0x7bff, "clamps to max finite");
        assert_eq!(f32_to_f16(f32::INFINITY), 0x7bff);
        assert_eq!(f32_to_f16(f32::NAN), 0);
        // Smallest subnormal f16 is 2^-24.
        assert_eq!(f32_to_f16(f32::powi(2.0, -24)), 0x0001);
        // Round-trip within f16 precision across MV range.
        for v in [0.25f32, -0.166_666_7, 3.141_59, -123.456, 1000.0, 0.001] {
            let back = f16_to_f32(f32_to_f16(v));
            assert!(
                (back - v).abs() <= v.abs() * 0.001 + 1e-6,
                "round-trip {v} -> {back}"
            );
        }
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
    }

    #[test]
    fn inverted_depth_reference_values() {
        let size = (100, 100);
        let tan = (55f32.to_radians() * 0.5).tan();
        // Sky/miss is the inverted-infinite far value.
        assert_eq!(
            inverted_infinite_depth(1000.0, (50, 50), [0.0, 0.0], size, tan, 1.0, 1000.0),
            0.0
        );
        // Centre pixel at t = near: view_z ~ near, d ~ 1.
        let centre_near =
            inverted_infinite_depth(FSR_NEAR, (50, 50), [0.0, 0.0], size, tan, 1.0, 1000.0);
        assert!(
            (centre_near - 1.0).abs() < 0.01,
            "centre near {centre_near}"
        );
        // Farther is smaller (inverted), and d = near/view_z
        // at the centre where view_z ~ t.
        let d10 = inverted_infinite_depth(10.0, (50, 50), [0.0, 0.0], size, tan, 1.0, 1000.0);
        let d20 = inverted_infinite_depth(20.0, (50, 50), [0.0, 0.0], size, tan, 1.0, 1000.0);
        assert!((d10 - 0.01).abs() < 0.0005, "d10 {d10}");
        assert!(d20 < d10 && (d10 / d20 - 2.0).abs() < 0.01);
        // Same ray distance at the corner: view_z is smaller
        // (cos correction), so inverted depth is larger.
        let corner = inverted_infinite_depth(10.0, (0, 0), [0.0, 0.0], size, tan, 1.0, 1000.0);
        assert!(corner > d10, "corner {corner} vs centre {d10}");
        // Jitter moves the sample: corner pixel jittered
        // toward centre has smaller inverted depth.
        let jittered = inverted_infinite_depth(10.0, (0, 0), [0.5, 0.5], size, tan, 1.0, 1000.0);
        assert!(jittered < corner, "jittered {jittered} vs corner {corner}");
    }
}

/// Every WGSL module this module hands to wgpu, for the
/// naga validation gate (readback-removal Step 1).
pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![
        ("fsr-depth-convert", DEPTH_CONVERT_SHADER.to_string()),
        ("fsr-upscale", UPSCALE_SHADER.to_string()),
        ("fsr-display-depth", DISPLAY_DEPTH_SHADER.to_string()),
        ("fsr-mv-convert", MV_CONVERT_SHADER.to_string()),
    ]
}
