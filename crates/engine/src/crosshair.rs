//! First-person centre crosshair (plan Phase 4 item 1).
//!
//! Display is engine-side only: a small cross drawn at the
//! frame centre whenever the FP camera is seated and no menu
//! owns the screen, plus the centre tile pick computed with
//! the existing traversal (`ui_share::picking::traverse_to_tile`,
//! the LookAround pick's DDA) at block granularity.
//!
//! Interaction limit, stated plainly: the pick is NOT sent
//! anywhere. `PickResult` only drives sim targeting /
//! look-around, and the real fork drops it (it sends no
//! `UiFrame` either), so in a fork session the crosshair
//! shows where the centre ray lands but clicking / acting on
//! that tile still goes through the game's own curses
//! targeting. Wiring the crosshair to game actions needs a
//! protocol + fork change (the same class of change as
//! flashlight aiming, Phase 4 item 3 — not built here).
//!
//! Assistant defaults (Joey's to flip): white arms with a
//! black outline (readable on bright sky and dark interiors
//! alike), arm length/gap scaled from a 720p reference, pick
//! range 60 tiles (the game's visibility radius the billboard
//! filter already uses).

use glam::Vec3;

use crate::camera::FirstPersonCamera;

/// Centre-pick range in world units (assistant default:
/// 60, the game-visibility radius).
pub const CROSSHAIR_PICK_RANGE: f32 = 60.0;

/// The centre ray's first occupied BLOCK cell `(x, y,
/// block_row)` and hit distance, or `None` when the ray
/// leaves the world / exceeds [`CROSSHAIR_PICK_RANGE`].
/// `occupied(x, y, block_row)` is block-granular
/// (`WireScene::block_occupied`): the tile-granular
/// LookAround predicate would stop an eye-level ray on the
/// first floor slab it crosses, three tiles short of the
/// wall the player is actually looking at.
///
/// The traversal is the existing tile DDA run in a space
/// where one cell is one world block: feeding it a ray whose
/// origin/dir Y are pre-multiplied by 3 cancels its internal
/// `y / 3` tile conversion, so its cell z is the block row.
/// The eye's own cell is excluded — the player's tile column
/// (floor slab below, possibly a fine model the FP scene
/// policy omits) must never be the pick.
pub fn centre_pick(
    fp: &FirstPersonCamera,
    occupied: impl Fn(i32, i32, i32) -> bool,
) -> Option<([i32; 3], f32)> {
    let eye = fp.eye();
    let fwd = fp.forward();
    let start = [
        eye.x.floor() as i32,
        (-eye.z).floor() as i32,
        eye.y.floor() as i32,
    ];
    let ray = ui_share::picking::Ray {
        origin: Vec3::new(eye.x, eye.y * 3.0, eye.z),
        dir: Vec3::new(fwd.x, fwd.y * 3.0, fwd.z).normalize_or_zero(),
    };
    if ray.dir == Vec3::ZERO {
        return None;
    }
    // The DDA's distance is in its scaled space; recover the
    // world distance from the hit cell geometry instead of
    // trusting the scaled t: re-derive along the true ray by
    // projecting the cell centre. Good to within a block,
    // which is all a range gate needs.
    let (cell, _scaled_t) = ui_share::picking::traverse_to_tile(
        &ray,
        CROSSHAIR_PICK_RANGE * 3.0,
        |x, y, row| [x, y, row] != start && occupied(x, y, row),
    )?;
    let centre = Vec3::new(cell.0 as f32 + 0.5, cell.2 as f32 + 0.5, -(cell.1 as f32 + 0.5));
    let dist = (centre - eye).dot(fwd);
    if !(0.0..=CROSSHAIR_PICK_RANGE).contains(&dist) {
        return None;
    }
    Some(([cell.0, cell.1, cell.2], dist))
}

/// Game tile of a picked block cell in a wire scene whose
/// block row 0 is game level `min_game_z` (3 rows per level).
pub fn picked_tile(cell: [i32; 3], min_game_z: i32) -> [i32; 3] {
    [cell[0], cell[1], min_game_z + cell[2].div_euclid(3)]
}

const CROSSHAIR_WGSL: &str = r#"
struct Uniforms { size: vec2<f32>, _pad: vec2<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(pos[i], 0.0, 1.0);
}

// Arms in framebuffer pixels, scaled from a 720p reference:
// thickness ~2px, gap 5px, arm length 9px at 720p, clamped
// so small captures stay readable and 4K does not balloon.
// White fill with a 1px black outline (the expanded shape
// drawn black under the white shape, in one fragment pass).
fn cross_shape(d: vec2<f32>, half_t: f32, gap: f32, len: f32) -> bool {
    let a = abs(d);
    let horiz = a.y <= half_t && a.x >= gap && a.x <= gap + len;
    let vert = a.x <= half_t && a.y >= gap && a.y <= gap + len;
    return horiz || vert;
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let scale = clamp(u.size.y / 720.0, 0.75, 2.5);
    let half_t = max(1.0, round(scale));
    let gap = max(3.0, round(5.0 * scale));
    let len = max(6.0, round(9.0 * scale));
    let d = frag.xy - u.size * 0.5;
    if (cross_shape(d, half_t, gap, len)) {
        return vec4<f32>(1.0, 1.0, 1.0, 0.95);
    }
    if (cross_shape(d, half_t + 1.0, gap - 1.0, len + 2.0)) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.85);
    }
    discard;
}
"#;

/// The crosshair draw: one fullscreen-triangle pass with
/// alpha blending over the composed frame, no depth. Built
/// per frame like the look-cursor pass (pipeline creation is
/// the accepted cost there; the crosshair is FP-only).
pub struct CrosshairPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl CrosshairPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("crosshair-layout"),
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
            label: Some("crosshair-shader"),
            source: wgpu::ShaderSource::Wgsl(CROSSHAIR_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("crosshair-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("crosshair-pipeline"),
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
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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

    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        size: (u32, u32),
    ) {
        use wgpu::util::DeviceExt;
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("crosshair-uniforms"),
            contents: bytemuck::cast_slice(&[size.0 as f32, size.1 as f32, 0.0, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("crosshair-bg"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("crosshair-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("crosshair-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eye at tile (6, 8) centre, anchor lift 1.0 (slab top),
    /// eye height +1.35: eye y = 2.35, block row 2.
    fn fp(heading: f32, pitch: f32) -> FirstPersonCamera {
        FirstPersonCamera::new(Vec3::new(6.5, 1.0, -8.5), heading, pitch)
    }

    #[test]
    fn centre_pick_hits_the_wall_ahead_not_the_floor() {
        // Floor slabs everywhere at row 0, a wall column at
        // y=5 (three tiles north) rows 0..3. Looking level
        // north, the pick is the wall block at eye row, not
        // the floor tile in front (the tile-granular flaw).
        let occupied = |_x: i32, y: i32, row: i32| row == 0 || (y == 5 && (0..3).contains(&row));
        let (cell, dist) = centre_pick(&fp(0.0, 0.0), occupied).expect("wall picked");
        assert_eq!(cell, [6, 5, 2]);
        assert!((2.0..3.5).contains(&dist), "dist {dist}");
        assert_eq!(picked_tile(cell, 0), [6, 5, 0]);
        assert_eq!(picked_tile(cell, -1), [6, 5, -1]);
    }

    #[test]
    fn centre_pick_turns_with_heading_and_pitch() {
        let occupied = |x: i32, _y: i32, row: i32| row == 0 || (x == 10 && (0..3).contains(&row));
        // East (heading 90): the x=10 wall.
        let (cell, _) = centre_pick(&fp(90.0, 0.0), occupied).expect("east wall");
        assert_eq!(cell, [10, 8, 2]);
        // North with no wall that way and pitch down: the
        // floor ahead, below eye row.
        let (cell, _) = centre_pick(&fp(0.0, -45.0), occupied).expect("floor");
        assert_eq!(cell[2], 0, "pitched down picks the floor slab: {cell:?}");
        assert!(cell[1] < 8, "floor tile is north of the player: {cell:?}");
    }

    #[test]
    fn centre_pick_misses_open_sky_and_own_cell() {
        // Nothing but the player's own column occupied: the
        // own cell is excluded, the sky pick misses.
        let occupied = |x: i32, y: i32, _row: i32| x == 6 && y == 8;
        assert_eq!(centre_pick(&fp(0.0, 30.0), occupied), None);
        assert_eq!(centre_pick(&fp(0.0, 0.0), |_, _, _| false), None);
    }
}
