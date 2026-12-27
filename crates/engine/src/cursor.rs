//! Look-cursor marker (2026-11-30, plan decisions D1=A /
//! D2=A): CDDA draws its look cursor ON the terrain
//! (`game::draw_look_around_cursor`); the voxel equivalent is
//! a translucent highlight box with a solid edge outline
//! around the cursor's tile column — footprint 1x1 tile,
//! height = the tile's 3 world units (picking convention:
//! 1 tile = 1 x 3 x 1 world units, (x, up, -y)).
//!
//! The marker is a per-frame overlay draw, NOT a voxel in
//! either renderer's world: moving the cursor costs one
//! small draw and never a scene/tree rebuild. It is
//! depth-tested against the world depth (raster depth, or
//! the converted RT depth — the same depth the billboard
//! pass tests against), so a wall between the camera and
//! the cursor hides the marker exactly as it hides the tile
//! (D2=A). Static, no blink: CDDA's tiles-mode cursor sprite
//! does not blink either.
//!
//! Two pipelines share one shader: triangle faces (alpha
//! blended, depth write off) and line-list edges (opaque).
//! Colours are written verbatim to the frame target (the
//! same convention as the renderer's flat materials), so
//! the readback bytes match `FILL_RGB` / `EDGE_RGB` blended
//! over / replacing the scene.

use glam::Mat4;

/// Fill colour (RGB, 0-255 readback space), drawn at
/// `FILL_ALPHA` over the scene.
pub const FILL_RGB: [u8; 3] = [255, 214, 64];
pub const FILL_ALPHA: f32 = 0.28;
/// Edge outline colour (RGB, opaque).
pub const EDGE_RGB: [u8; 3] = [255, 230, 120];

const SHADER: &str = r#"
struct Uniforms { view_proj: mat4x4<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs(@location(0) pos: vec3<f32>, @location(1) color: vec4<f32>) -> VsOut {
    var out: VsOut;
    out.clip = u.view_proj * vec4<f32>(pos, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 3],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
}

fn srgb(rgb: [u8; 3]) -> [f32; 3] {
    [
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    ]
}

/// The tile column's world-space box corners: (min, max).
/// Tile (x, y, z) -> world x in [x, x+1], up in
/// [3z, 3z+3], world-z in [-(y+1), -y] (picking.rs).
pub fn tile_box(tile: [i32; 3]) -> (glam::Vec3, glam::Vec3) {
    let (x, y, z) = (tile[0] as f32, tile[1] as f32, tile[2] as f32);
    (
        glam::Vec3::new(x, z * 3.0, -(y + 1.0)),
        glam::Vec3::new(x + 1.0, z * 3.0 + 3.0, -y),
    )
}

/// A hair larger than the tile so the outline reads against
/// the tile's own voxels instead of z-fighting their faces.
const INFLATE: f32 = 0.02;

fn box_corners(tile: [i32; 3]) -> [glam::Vec3; 8] {
    let (min, max) = tile_box(tile);
    let min = min - glam::Vec3::splat(INFLATE);
    let max = max + glam::Vec3::splat(INFLATE);
    [
        glam::Vec3::new(min.x, min.y, min.z),
        glam::Vec3::new(max.x, min.y, min.z),
        glam::Vec3::new(max.x, min.y, max.z),
        glam::Vec3::new(min.x, min.y, max.z),
        glam::Vec3::new(min.x, max.y, min.z),
        glam::Vec3::new(max.x, max.y, min.z),
        glam::Vec3::new(max.x, max.y, max.z),
        glam::Vec3::new(min.x, max.y, max.z),
    ]
}

/// The 12 box edges as corner-index pairs.
const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (1, 2),
    (2, 3),
    (3, 0),
    (4, 5),
    (5, 6),
    (6, 7),
    (7, 4),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// The 6 box faces as quads (corner indices, CCW or CW —
/// culling is off, winding only matters for consistency).
const FACES: [(usize, usize, usize, usize); 6] = [
    (0, 1, 2, 3),
    (4, 5, 6, 7),
    (0, 1, 5, 4),
    (1, 2, 6, 5),
    (2, 3, 7, 6),
    (3, 0, 4, 7),
];

fn face_vertices(tile: [i32; 3]) -> Vec<Vertex> {
    let c = box_corners(tile);
    let f = srgb(FILL_RGB);
    let color = [f[0], f[1], f[2], FILL_ALPHA];
    let mut out = Vec::with_capacity(36);
    for (a, b, cc, d) in FACES {
        for i in [a, b, cc, a, cc, d] {
            out.push(Vertex { pos: c[i].to_array(), color });
        }
    }
    out
}

fn edge_vertices(tile: [i32; 3]) -> Vec<Vertex> {
    let c = box_corners(tile);
    let e = srgb(EDGE_RGB);
    let color = [e[0], e[1], e[2], 1.0];
    let mut out = Vec::with_capacity(24);
    for (a, b) in EDGES {
        out.push(Vertex { pos: c[a].to_array(), color });
        out.push(Vertex { pos: c[b].to_array(), color });
    }
    out
}

/// The marker pass: two pipelines (triangle faces, line
/// edges) sharing the shader and the depth format. Built
/// per draw call site — the frame composition builds one
/// per frame, like the field/post passes beside it.
pub struct CursorPass {
    faces: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
}

impl CursorPass {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        Self::new_with_reactive(device, color_format, depth_format, None)
    }

    /// With `reactive_format`, the marker also writes the FSR
    /// reactive mask (second target, max-blended alpha clamped
    /// to 0.9; dispatch plan slice 1).
    pub fn new_with_reactive(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        reactive_format: Option<wgpu::TextureFormat>,
    ) -> Self {
        let shader_src = match reactive_format {
            Some(_) => reactive_shader_source(),
            None => SHADER.to_string(),
        };
        assert!(
            reactive_format.is_none() || shader_src.contains("ReactiveOut"),
            "cursor reactive shader anchor missing"
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("look-cursor-shader"),
            source: wgpu::ShaderSource::Wgsl(shader_src.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("look-cursor-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("look-cursor-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };
        let make =
            |topology: wgpu::PrimitiveTopology, blend: Option<wgpu::BlendState>, label: &str| {
                let mut targets = vec![Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })];
                if let Some(format) = reactive_format {
                    targets.push(Some(fx::passes::reactive_target(format)));
                }
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[Some(vertex_layout.clone())],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs"),
                        compilation_options: Default::default(),
                        targets: &targets,
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology,
                        strip_index_format: None,
                        front_face: wgpu::FrontFace::Ccw,
                        cull_mode: None,
                        unclipped_depth: false,
                        polygon_mode: wgpu::PolygonMode::Fill,
                        conservative: false,
                    },
                    // D2=A: depth-TESTED against the world depth,
                    // never depth-writing (the marker must not
                    // occlude the passes after it).
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: depth_format,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        Self {
            faces: make(
                wgpu::PrimitiveTopology::TriangleList,
                Some(wgpu::BlendState::ALPHA_BLENDING),
                "look-cursor-faces",
            ),
            edges: make(wgpu::PrimitiveTopology::LineList, None, "look-cursor-edges"),
            bind_group_layout,
        }
    }

    /// Draw the marker for `tile` into `color_view`, tested
    /// against `depth_view`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tile: [i32; 3],
        view_proj: Mat4,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        self.draw_with_reactive(device, queue, tile, view_proj, color_view, depth_view, None);
    }

    /// [`draw`](Self::draw) plus the FSR reactive mask as a
    /// second loaded attachment (requires
    /// [`new_with_reactive`](Self::new_with_reactive)).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_reactive(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tile: [i32; 3],
        view_proj: Mat4,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        reactive_view: Option<&wgpu::TextureView>,
    ) {
        use wgpu::util::DeviceExt;
        let uniforms = Uniforms { view_proj: view_proj.to_cols_array_2d() };
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("look-cursor-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("look-cursor-bg"),
            layout: &self.bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let face_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("look-cursor-face-verts"),
            contents: bytemuck::cast_slice(&face_vertices(tile)),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let edge_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("look-cursor-edge-verts"),
            contents: bytemuck::cast_slice(&edge_vertices(tile)),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("look-cursor-encoder"),
        });
        let mut attachments = vec![Some(wgpu::RenderPassColorAttachment {
            view: color_view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })];
        if let Some(view) = reactive_view {
            attachments.push(Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            }));
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("look-cursor-pass"),
                color_attachments: &attachments,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_pipeline(&self.faces);
            pass.set_vertex_buffer(0, face_buf.slice(..));
            pass.draw(0..36, 0..1);
            pass.set_pipeline(&self.edges);
            pass.set_vertex_buffer(0, edge_buf.slice(..));
            pass.draw(0..24, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_box_follows_picking_convention() {
        // (x, y, z) = (6, 6, 0): world x [6,7], up [0,3],
        // world-z [-(6+1), -6] = [-7,-6].
        let (min, max) = tile_box([6, 6, 0]);
        assert_eq!(min, glam::Vec3::new(6.0, 0.0, -7.0));
        assert_eq!(max, glam::Vec3::new(7.0, 3.0, -6.0));
        // z-level 1 sits 3 world units up.
        let (min, max) = tile_box([0, 0, 1]);
        assert_eq!((min.y, max.y), (3.0, 6.0));
    }

    #[test]
    fn marker_geometry_counts() {
        assert_eq!(face_vertices([0, 0, 0]).len(), 36);
        assert_eq!(edge_vertices([0, 0, 0]).len(), 24);
    }
}

fn reactive_shader_source() -> String {
    SHADER.replace(
        "@fragment\nfn fs(in: VsOut) -> @location(0) vec4<f32> {\n    return in.color;\n}",
        "struct ReactiveOut { @location(0) color: vec4<f32>, @location(1) reactive: f32 };\n@fragment\nfn fs(in: VsOut) -> ReactiveOut {\n    return ReactiveOut(in.color, min(in.color.a, 0.9));\n}",
    )
}

/// Every WGSL module this module hands to wgpu, for the
/// naga validation gate (readback-removal Step 1).
pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![
        ("cursor", SHADER.to_string()),
        ("cursor-reactive", reactive_shader_source()),
    ]
}
