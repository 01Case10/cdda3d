//! GTAO post pass (AO-modes lane, Joey 2026-12-15).
//!
//! Depth-only ground-truth ambient occlusion: no G-buffer
//! (no stored normals/materials) — view-space positions
//! are reconstructed from the projected depth both
//! renderer families already produce (raster depth
//! texture / converted RT depth, engine near 0.1 / far
//! 600, fov 60), normals come from depth derivatives
//! (the smaller-magnitude one-sided derivative per axis,
//! so silhouettes do not smear the normal), and
//! visibility is horizon integration over screen-space
//! slices (the GTAO formulation): each slice is the
//! plane through the view vector and a screen direction;
//! marching the depth buffer both ways along that
//! direction (so the march climbs a wall rising from a
//! floor, which a tangent-plane march would never sample
//! above floor level) gives the horizon angle on each
//! side — the smallest angle from the view vector at
//! which an occluder sample (within the world radius)
//! sits. The cosine-weighted visibility of the slice is
//! the integral of cos(θ − γ) over the unoccluded θ
//! interval, γ being the projected normal's angle in
//! the slice, normalised by the full-hemisphere
//! integral; slices are weighted by their projected
//! normal length. Sky pixels (depth = far) pass through
//! byte-identical, and an unoccluded surface's horizons
//! sit at its hemisphere edges, i.e. factor exactly 1 —
//! no acne on open floor. No distance fade: an occluder
//! crossing the radius boundary can pop, a declared
//! limitation.
//!
//! Runs in `frame::composite_overlays` immediately after
//! the world pass, before fields/billboards/fx, so sprite
//! quads do not halo. In GTAO mode the RT shade AO is
//! off entirely (no double AO); raster per-corner
//! fine-prop mesher AO stays — a declared gap, since the
//! mesher bakes it into vertices this pass cannot see.
//! No thickness heuristic: a surface within the radius
//! occludes even if it is thin, the standard
//! screen-space AO limitation.
//!
//! Assistant defaults (Joey's to flip): radius ~2 cells
//! to match RTAO's reach; strength capped ~0.5 because a
//! post pass darkens direct/emissive too and cannot
//! scope to the indirect term the way shade AO does.


/// Assistant default: GTAO radius in cells (~RTAO reach).
pub const GTAO_RADIUS_CELLS: f32 = 2.0;
/// Assistant default: strength cap (see module docs).
pub const GTAO_STRENGTH: f32 = 0.5;

const GTAO_SHADER: &str = r#"
struct U {
    viewport: vec2<f32>,
    // tan(half fov y), aspect
    tan_aspect: vec2<f32>,
    radius: f32,
    strength: f32,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: texture_depth_2d;

@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

// Projected depth -> view-space position (camera at the
// origin looking down -z). Inverse of the engine mapping
// d = far*(zv-near)/((far-near)*zv), near 0.1 / far 600.
fn reconstruct(px: vec2<i32>, d: f32) -> vec3<f32> {
    let near = 0.1;
    let far = 600.0;
    let zv = far * near / (far - d * (far - near));
    let ndc = vec2<f32>(
        ((f32(px.x) + 0.5) / u.viewport.x) * 2.0 - 1.0,
        1.0 - ((f32(px.y) + 0.5) / u.viewport.y) * 2.0
    );
    return vec3<f32>(
        ndc.x * u.tan_aspect.x * u.tan_aspect.y * zv,
        ndc.y * u.tan_aspect.x * zv,
        -zv
    );
}

fn depth_at(px: vec2<i32>) -> f32 {
    let c = clamp(px, vec2<i32>(0, 0), vec2<i32>(u.viewport) - vec2<i32>(1, 1));
    return textureLoad(depth_tex, c, 0);
}

fn pos_at(px: vec2<i32>) -> vec3<f32> {
    let c = clamp(px, vec2<i32>(0, 0), vec2<i32>(u.viewport) - vec2<i32>(1, 1));
    return reconstruct(c, textureLoad(depth_tex, c, 0));
}

@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let col = textureLoad(color_tex, px, 0);
    let d = textureLoad(depth_tex, px, 0);
    // Sky: unchanged, byte-identical.
    if (d >= 0.999999) {
        return col;
    }
    let p = reconstruct(px, d);

    // Normal from depth derivatives: per axis take the
    // smaller one-sided derivative so a silhouette edge
    // (wall beside floor, geometry beside sky) does not
    // tilt the normal across the discontinuity.
    let dxr = pos_at(px + vec2<i32>(1, 0)) - p;
    let dxl = p - pos_at(px - vec2<i32>(1, 0));
    let dpdx = select(dxl, dxr, length(dxr) < length(dxl));
    let dyd = pos_at(px + vec2<i32>(0, 1)) - p;
    let dyu = p - pos_at(px - vec2<i32>(0, 1));
    let dpdy = select(dyu, dyd, length(dyd) < length(dyu));
    var n = cross(dpdx, dpdy);
    let nl = length(n);
    if (nl < 1e-8) {
        return col;
    }
    n = n / nl;
    // Face the camera.
    if (dot(n, -p) < 0.0) {
        n = -n;
    }

    // Slice horizon integration (GTAO): 4 screen-space
    // slices (8 march directions), 12 steps each way out
    // to the projected radius. Assistant defaults: slice
    // and step counts (perf/quality knob, Joey's to flip).
    let view_dir = normalize(-p);
    let radius_px = u.radius * (u.viewport.y * 0.5) / (u.tan_aspect.x * -p.z);
    var vis_sum = 0.0;
    var weight_sum = 0.0;
    for (var k = 0; k < 4; k = k + 1) {
        let phi = f32(k) * 0.7853982;
        // Screen direction (pixels, y down) and the same
        // direction in view space (y up).
        let dir_px = vec2<f32>(cos(phi), sin(phi));
        let omega = vec3<f32>(dir_px.x, -dir_px.y, 0.0);
        // Slice plane basis: view_dir and e (omega made
        // perpendicular to view_dir, still in the plane).
        let e = normalize(omega - view_dir * dot(omega, view_dir));
        // Projected normal: its length weights the slice,
        // its angle gamma centres the cosine integral.
        let plane_n = cross(view_dir, e);
        let n_proj = n - plane_n * dot(n, plane_n);
        let weight = length(n_proj);
        if (weight < 1e-4) {
            continue;
        }
        let gamma = atan2(dot(n_proj, e), dot(n_proj, view_dir));
        // Horizon angles: smallest occluder angle from
        // the view vector on each side; pi = unoccluded.
        var h_pos = 3.1415927;
        var h_neg = 3.1415927;
        for (var sgn = -1; sgn <= 1; sgn = sgn + 2) {
            let step_px = dir_px * f32(sgn) * (radius_px / 12.0);
            for (var i = 1; i <= 12; i = i + 1) {
                let sp = vec2<f32>(px) + vec2<f32>(0.5, 0.5) + step_px * f32(i);
                if (sp.x < 0.0 || sp.y < 0.0
                    || sp.x >= u.viewport.x || sp.y >= u.viewport.y) {
                    continue;
                }
                let spx = vec2<i32>(sp);
                let sd = depth_at(spx);
                if (sd >= 0.999999) {
                    continue;
                }
                let v = reconstruct(spx, sd) - p;
                let vl = length(v);
                if (vl > u.radius || vl < 1e-6) {
                    continue;
                }
                let theta = atan2(dot(v, e), dot(v, view_dir));
                if (sgn > 0) {
                    h_pos = min(h_pos, theta);
                } else {
                    h_neg = min(h_neg, -theta);
                }
            }
        }
        // Cosine-weighted visibility of the unoccluded
        // interval, clipped to the hemisphere around
        // gamma; full hemisphere integrates to 2.
        let lo = max(-h_neg, gamma - 1.5707963);
        let hi = min(h_pos, gamma + 1.5707963);
        let slice_vis = clamp((sin(hi - gamma) - sin(lo - gamma)) * 0.5, 0.0, 1.0);
        vis_sum = vis_sum + weight * slice_vis;
        weight_sum = weight_sum + weight;
    }
    var vis = 1.0;
    if (weight_sum > 1e-4) {
        vis = vis_sum / weight_sum;
    }
    let factor = 1.0 - u.strength * (1.0 - vis);
    return vec4<f32>(col.rgb * factor, col.a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GtaoUniforms {
    viewport: [f32; 2],
    tan_aspect: [f32; 2],
    radius: f32,
    strength: f32,
}

pub struct GtaoPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// Scene format the pipeline targets and `apply`
    /// allocates (HDR plan phase 1: threaded, SDR
    /// `Rgba8UnormSrgb` by default).
    format: wgpu::TextureFormat,
}

impl GtaoPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gtao-layout"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gtao-shader"),
            source: wgpu::ShaderSource::Wgsl(GTAO_SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gtao-pipeline"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("gtao-pl"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            })),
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

    /// Apply GTAO to world `color` using world `depth`
    /// (projected Depth32Float, engine near/far/fov),
    /// returning a new texture the overlay passes can
    /// draw into. `color` must carry TEXTURE_BINDING;
    /// both world-pass outputs do.
    pub fn apply(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::Texture,
        depth_view: &wgpu::TextureView,
        size: (u32, u32),
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        let (width, height) = (size.0.max(1), size.1.max(1));
        let out = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("gtao-out"),
            size: wgpu::Extent3d {
                width,
                height,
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
        let uniforms = GtaoUniforms {
            viewport: [width as f32, height as f32],
            // Fov 60 in both renderers (camera.rs
            // projection_matrix, rt capture_camera).
            tan_aspect: [30f32.to_radians().tan(), width as f32 / height as f32],
            radius: GTAO_RADIUS_CELLS,
            strength: GTAO_STRENGTH,
        };
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("gtao-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let color_view = color.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gtao-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
            ],
        });
        let out_view = out.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gtao-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gtao-pass"),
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

/// Every WGSL module this module hands to wgpu, for the
/// naga validation gate (readback-removal Step 1).
pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![("gtao", GTAO_SHADER.to_string())]
}
