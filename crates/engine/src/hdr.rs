//! HDR output (plan 2026-12-28): the opt-in HDR path beside
//! today's SDR path, for raster, software RT and hardware RT.
//!
//! Rules (the plan's, non-negotiable):
//! - SDR stays byte-identical: same formats, same shader
//!   output, no golden changes.
//! - HDR matches SDR up to reference white (linear 1.0); only
//!   emissive light, effects, sky highlights and specular may
//!   go above 1.0.
//! - The game's lit-band cap stays: HDR never reveals what
//!   the game marks dark or unseen.
//! - Opt-in `--hdr auto|off`, default off, until it passes on
//!   real hardware.
//!
//! The composed scene texture's format is the switch
//! (`CaptureArgs::scene_format`): `Rgba8UnormSrgb` is SDR,
//! `Rgba16Float` is HDR (linear values stored directly, so
//! overlays blending decoded linear values land where the
//! sRGB target's decode-blend-encode put them, below 1.0).

/// The SDR scene format: today's composed-frame format
/// (`render::CAPTURE_FORMAT`, kept as the canonical name
/// there; this alias is for HDR-side comparisons).
pub const SDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The HDR scene format: linear half float, highlights
/// above 1.0 preserved.
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// `--hdr auto|off` (default off). `Auto` asks for HDR where
/// it can be had: the live loop chooses from the surface's
/// `format_capabilities` and falls back to today's SDR
/// surface; headless capture renders the offscreen HDR frame
/// (no surface, float readback).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HdrMode {
    #[default]
    Off,
    Auto,
}

impl HdrMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(HdrMode::Off),
            "auto" => Some(HdrMode::Auto),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            HdrMode::Off => "off",
            HdrMode::Auto => "auto",
        }
    }
}

/// Is this scene format the HDR frame?
pub fn is_hdr(format: wgpu::TextureFormat) -> bool {
    format == HDR_FORMAT
}

/// Extended sRGB decode (CPU mirror of the WGSL
/// `srgb_to_linear_ext` both RT tracers' HDR variants run at
/// the final colour store): the standard sRGB EOTF extended
/// past 1.0, so an emissive encoded value of 1.6/2.2 decodes
/// to roughly 2.9/6.0 linear — highlights need no retune.
pub fn srgb_to_linear_ext(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c.max(0.0) + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear -> sRGB-encoded (the inverse, extended): used to
/// encode HDR float readback into the 8-bit comparison PNG
/// and by the parity gate. Values above 1.0 encode above
/// 1.0; callers clamp for 8-bit output.
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

/// Encode one linear channel to an 8-bit sRGB byte, clamped
/// (the SDR presentation of an HDR value).
pub fn encode_u8(linear: f32) -> u8 {
    (linear_to_srgb(linear).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// IEEE 754 half -> f32 (float readback; the workspace has
/// no `half` dependency on the engine's own path).
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x3ff) as u32;
    let value = if exp == 0 {
        // Subnormal (or zero): frac / 1024 * 2^-14.
        (frac as f32 / 1024.0) * 2f32.powi(-14)
    } else if exp == 31 {
        if frac == 0 {
            f32::INFINITY
        } else {
            f32::NAN
        }
    } else {
        (1.0 + frac as f32 / 1024.0) * 2f32.powi(exp - 15)
    };
    if sign == 1 {
        -value
    } else {
        value
    }
}

/// Log a forced-off decision once per process (HDR forces
/// TAA and FSR off in this version; the log is the plan's
/// requirement, the once is so the live loop does not spam).
pub fn log_once(flag: &'static std::sync::atomic::AtomicBool, message: &str) {
    if !flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("[hdr] {message}");
    }
}


/// What the live loop configures the surface as, and what
/// the frame seats from it (plan phase 3).
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceChoice {
    pub format: wgpu::TextureFormat,
    pub color_space: wgpu::SurfaceColorSpace,
    pub hdr: bool,
    pub scene_format: wgpu::TextureFormat,
    /// Display tone-map headroom (unknown = 1; SDR = 1).
    pub headroom: f32,
    /// Reference-white scale for the present blit.
    pub white_scale: f32,
    /// Why this choice (logged).
    pub reason: String,
}

fn sdr_choice(caps: &wgpu::SurfaceCapabilities, reason: String) -> SurfaceChoice {
    // Today's choice, exactly.
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| f.has_srgb_suffix())
        .unwrap_or(caps.formats[0]);
    SurfaceChoice {
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        hdr: false,
        scene_format: SDR_FORMAT,
        headroom: 1.0,
        white_scale: 1.0,
        reason,
    }
}

/// Choose the surface for `--hdr auto|off` (plan phase 3).
/// Pure over queried capabilities (mock-tested).
/// Auto: `Rgba16Float`+`ExtendedSrgbLinear` when
/// `format_capabilities` advertises it, else clean SDR
/// fallback. A definitively-SDR display also falls back
/// (assistant default, unratified). Headroom unknown = 1.
/// White scale: `--paper-white` wins (nits/80); else
/// absolute scRGB (Windows) reported SDR white/80; else 1.
pub fn choose_surface(
    mode: HdrMode,
    caps: &wgpu::SurfaceCapabilities,
    info: &wgpu::DisplayHdrInfo,
    paper_white_nits: Option<f32>,
    sc_rgb_absolute: bool,
) -> SurfaceChoice {
    if mode == HdrMode::Off {
        return sdr_choice(caps, "--hdr off: SDR surface".into());
    }
    let advertised = caps.format_capabilities.iter().any(|fc| {
        fc.format == HDR_FORMAT
            && fc
                .color_spaces
                .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR)
    });
    if !advertised {
        return sdr_choice(
            caps,
            "--hdr auto: no Rgba16Float+ExtendedSrgbLinear in format_capabilities; SDR fallback"
                .into(),
        );
    }
    if info.coarse.as_ref().and_then(|c| c.high_dynamic_range) == Some(false) {
        return sdr_choice(
            caps,
            "--hdr auto: display reports definitively SDR; SDR fallback".into(),
        );
    }
    let headroom = info.tone_map_headroom().unwrap_or(1.0).max(1.0);
    let white_scale = match paper_white_nits {
        Some(nits) if nits > 0.0 => nits / 80.0,
        _ if sc_rgb_absolute => info
            .luminance
            .as_ref()
            .and_then(|l| l.sdr_white_nits)
            .filter(|n| *n > 0.0)
            .map(|n| n / 80.0)
            .unwrap_or(1.0),
        _ => 1.0,
    };
    SurfaceChoice {
        format: HDR_FORMAT,
        color_space: wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
        hdr: true,
        scene_format: HDR_FORMAT,
        headroom,
        white_scale,
        reason: format!(
            "--hdr auto: scRGB Rgba16Float+ExtendedSrgbLinear, headroom {headroom:.2}, white_scale {white_scale:.3}"
        ),
    }
}

/// The plan's roll-off (CPU mirror of the output WGSL):
/// identity at/below reference white, exponential approach
/// to headroom `h` above, hue preserved, never above `h`.
pub fn roll_off(c: [f32; 3], h: f32) -> [f32; 3] {
    let m = c[0].max(c[1]).max(c[2]);
    if m <= 1.0 || h <= 1.001 {
        let cap = h.max(1.0);
        return [c[0].clamp(0.0, cap), c[1].clamp(0.0, cap), c[2].clamp(0.0, cap)];
    }
    let r = h - 1.0;
    let mapped = 1.0 + r * (1.0 - (-(m - 1.0) / r).exp());
    let scale = mapped / m;
    [c[0].max(0.0) * scale, c[1].max(0.0) * scale, c[2].max(0.0) * scale]
}

const OUTPUT_WGSL: &str = r#"
struct U { headroom: f32, _pad0: f32, _pad1: f32, _pad2: f32 }
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
fn roll_off(c: vec3<f32>, h: f32) -> vec3<f32> {
    let m = max(c.r, max(c.g, c.b));
    if m <= 1.0 || h <= 1.001 {
        return clamp(c, vec3<f32>(0.0), vec3<f32>(max(h, 1.0)));
    }
    let r = h - 1.0;
    let mapped = 1.0 + r * (1.0 - exp(-(m - 1.0) / r));
    return max(c, vec3<f32>(0.0)) * (mapped / m);
}
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}
@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(src_tex, vec2<i32>(pos.xy), 0);
    return vec4<f32>(roll_off(c.rgb, u.headroom), c.a);
}
"#;

/// Output pass (plan phase 3): after post, before UI,
/// HDR only; UI white is never tone-mapped.
pub struct OutputPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl OutputPass {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hdr-output-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hdr-output-shader"),
            source: wgpu::ShaderSource::Wgsl(OUTPUT_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hdr-output-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hdr-output-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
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
        });
        Self { pipeline, layout }
    }

    pub fn apply(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Texture,
        size: (u32, u32),
        headroom: f32,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        let out = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("hdr-output"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("hdr-output-uniforms"),
            contents: bytemuck::cast_slice(&[headroom, 0.0, 0.0, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let src_view = src.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hdr-output-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
            ],
        });
        let out_view = out.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("hdr-output-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr-output-pass"),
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        out
    }
}

pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![
        ("hdr-output", OUTPUT_WGSL.to_string()),
        ("hdr-pattern", PATTERN_WGSL.to_string()),
    ]
}


/// Debug test pattern (plan phase 4): five vertical
/// patches at linear 0.18 / 1 / 2 / 4 / 8, left to right.
/// On the HDR display the 1.0 patch must match UI white,
/// 0.18 must match SDR mid-grey, and 2/4/8 must step up
/// toward the display peak. Headless float readback
/// verifies the patch values numerically.
pub const TEST_PATTERN_VALUES: [f32; 5] = [0.18, 1.0, 2.0, 4.0, 8.0];

const PATTERN_WGSL: &str = r#"
struct U { width: f32, _p0: f32, _p1: f32, _p2: f32 }
@group(0) @binding(0) var<uniform> u: U;
@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}
@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let idx = min(u32(pos.x / u.width * 5.0), 4u);
    var v = 0.18;
    if idx == 1u { v = 1.0; }
    if idx == 2u { v = 2.0; }
    if idx == 3u { v = 4.0; }
    if idx == 4u { v = 8.0; }
    return vec4<f32>(v, v, v, 1.0);
}
"#;

pub struct PatternPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
}

impl PatternPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hdr-pattern-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hdr-pattern-shader"),
            source: wgpu::ShaderSource::Wgsl(PATTERN_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hdr-pattern-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hdr-pattern-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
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
        });
        Self { pipeline, layout, format }
    }

    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        let out = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("hdr-pattern"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("hdr-pattern-uniforms"),
            contents: bytemuck::cast_slice(&[size.0.max(1) as f32, 0.0, 0.0, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hdr-pattern-bg"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let view = out.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("hdr-pattern-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr-pattern-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_mode_parses_and_defaults_off() {
        assert_eq!(HdrMode::default(), HdrMode::Off);
        assert_eq!(HdrMode::parse("off"), Some(HdrMode::Off));
        assert_eq!(HdrMode::parse("auto"), Some(HdrMode::Auto));
        assert_eq!(HdrMode::parse("on"), None);
        assert_eq!(HdrMode::parse(""), None);
    }

    #[test]
    fn srgb_ext_decode_matches_standard_and_extends() {
        // Standard sRGB points.
        assert!((srgb_to_linear_ext(0.0) - 0.0).abs() < 1e-6);
        assert!((srgb_to_linear_ext(1.0) - 1.0).abs() < 1e-6);
        assert!((srgb_to_linear_ext(0.5) - 0.2140).abs() < 1e-3);
        // The plan's emissive boosts decode to ~2.9 / ~6.
        assert!((srgb_to_linear_ext(1.6) - 2.9).abs() < 0.1);
        assert!((srgb_to_linear_ext(2.2) - 6.0).abs() < 0.2);
        // Round-trip through the encode.
        for c in [0.0f32, 0.01, 0.18, 0.5, 1.0, 1.6, 2.2, 8.0] {
            let back = linear_to_srgb(srgb_to_linear_ext(c));
            assert!((back - c).abs() < 1e-4, "round trip {c} -> {back}");
        }
        // Encode clamps for 8-bit.
        assert_eq!(encode_u8(0.0), 0);
        assert_eq!(encode_u8(1.0), 255);
        assert_eq!(encode_u8(6.0), 255);
        assert_eq!(encode_u8(0.18), 118);
    }

    #[test]
    fn f16_decode() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0x4000), 2.0);
        assert_eq!(f16_to_f32(0x4800), 8.0);
        assert_eq!(f16_to_f32(0xbc00), -1.0);
        assert!((f16_to_f32(0x3555) - 0.33325).abs() < 1e-3);
        assert!(f16_to_f32(0x7c00).is_infinite());
    }

    fn mock_caps(hdr: bool) -> wgpu::SurfaceCapabilities {
        let mut format_capabilities = vec![wgpu::SurfaceFormatCapabilities {
            format: wgpu::TextureFormat::Bgra8UnormSrgb,
            color_spaces: wgpu::SurfaceColorSpaces::SRGB,
        }];
        if hdr {
            format_capabilities.push(wgpu::SurfaceFormatCapabilities {
                format: wgpu::TextureFormat::Rgba16Float,
                color_spaces: wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR,
            });
        }
        wgpu::SurfaceCapabilities {
            formats: vec![wgpu::TextureFormat::Bgra8UnormSrgb],
            format_capabilities,
            present_modes: vec![wgpu::PresentMode::Fifo],
            alpha_modes: vec![wgpu::CompositeAlphaMode::Opaque],
            usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
        }
    }

    fn mock_info() -> wgpu::DisplayHdrInfo {
        wgpu::DisplayHdrInfo {
            luminance: Some(wgpu::DisplayLuminance {
                max_nits: Some(1000.0),
                max_full_frame_nits: None,
                min_nits: None,
                sdr_white_nits: Some(200.0),
            }),
            headroom: None,
            chromaticity: None,
            coarse: None,
            bits_per_color: None,
        }
    }

    #[test]
    fn surface_choice_hdr_sdr_only_and_off() {
        let c = choose_surface(HdrMode::Auto, &mock_caps(true), &mock_info(), None, true);
        assert!(c.hdr);
        assert_eq!(c.format, wgpu::TextureFormat::Rgba16Float);
        assert_eq!(c.color_space, wgpu::SurfaceColorSpace::ExtendedSrgbLinear);
        assert_eq!(c.scene_format, HDR_FORMAT);
        assert!((c.headroom - 5.0).abs() < 1e-6);
        assert!((c.white_scale - 2.5).abs() < 1e-6);
        let c = choose_surface(HdrMode::Auto, &mock_caps(true), &mock_info(), None, false);
        assert_eq!(c.white_scale, 1.0);
        let c = choose_surface(HdrMode::Auto, &mock_caps(true), &mock_info(), Some(160.0), false);
        assert!((c.white_scale - 2.0).abs() < 1e-6);
        let c = choose_surface(HdrMode::Auto, &mock_caps(false), &mock_info(), None, true);
        assert!(!c.hdr);
        assert_eq!(c.format, wgpu::TextureFormat::Bgra8UnormSrgb);
        assert_eq!(c.color_space, wgpu::SurfaceColorSpace::Auto);
        assert_eq!(c.scene_format, SDR_FORMAT);
        let c = choose_surface(HdrMode::Off, &mock_caps(true), &mock_info(), None, true);
        assert!(!c.hdr);
        assert_eq!(c.format, wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut info = mock_info();
        info.coarse = Some(wgpu::DisplayCoarseRange {
            high_dynamic_range: Some(false),
            gamut: None,
        });
        let c = choose_surface(HdrMode::Auto, &mock_caps(true), &info, None, true);
        assert!(!c.hdr);
        let info = wgpu::DisplayHdrInfo {
            luminance: None,
            headroom: None,
            chromaticity: None,
            coarse: None,
            bits_per_color: None,
        };
        let c = choose_surface(HdrMode::Auto, &mock_caps(true), &info, None, true);
        assert!(c.hdr);
        assert_eq!(c.headroom, 1.0);
        assert_eq!(c.white_scale, 1.0);
    }

    #[test]
    fn roll_off_identity_monotonic_capped() {
        for h in [1.0f32, 2.0, 5.0, 10.0] {
            for v in [0.0f32, 0.18, 0.5, 1.0] {
                assert_eq!(roll_off([v, v * 0.5, 0.0], h), [v, v * 0.5, 0.0]);
            }
            let mut prev = 0.0f32;
            for i in 0..=200 {
                let v = i as f32 * 0.1;
                let out = roll_off([v, v * 0.5, v * 0.25], h);
                assert!(out[0] >= prev - 1e-6, "h={h} v={v} out={} prev={prev}", out[0]);
                assert!(out[0] <= h + 1e-6, "h={h} v={v} out={}", out[0]);
                // Hue preserved where headroom exists; at
                // h=1 the plan's clamp is per-channel.
                if v > 0.0 && h > 1.001 {
                    assert!((out[1] / out[0] - 0.5).abs() < 1e-5);
                }
                prev = out[0];
            }
            assert!(roll_off([100.0, 0.0, 0.0], h)[0] <= h);
        }
        assert_eq!(roll_off([4.0, 2.0, 0.5], 1.0), [1.0, 1.0, 0.5]);
    }
}
