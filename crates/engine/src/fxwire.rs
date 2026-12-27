//! Engine wiring for the fx crate (Phase 2g.1): fake-house field
//! placement in the engine's world scale, effect-def loading,
//! and the RT depth conversion the field/post passes need.
//!
//! Frame order (asserted by structure in `capture.rs`): opaque
//! world → field volumes (soft-particle pass, depth-tested, no
//! depth write) → post stack → readback/UI. The post stack is
//! always the final world pass; UI compositing (Phase 4) lands
//! after it, never inside it (gate 2b.7).
//!
//! The raster path's depth is a real `Depth32Float` texture. The
//! RT path's tracer instead produces a buffer of linear ray
//! distances; [`RtDepthConvert`] turns that buffer into the same
//! projected-depth texture the passes consume (view depth =
//! ray distance × cos(angle to the view axis), then the engine
//! projection's depth mapping, near 0.1 / far 600).

use std::path::Path;

use glam::Vec3;

use fx::effect::{EffectDef, RenderClass};
use fx::render::FieldInstGpu;
use fx::scene::PlacedField;
use treebuild::render::RtCamera;

/// Volume size for a field on one engine tile. The engine's
/// z-level is 3 blocks tall with the floor slab in the bottom
/// block, so a ground field sits in the 2-block air column above
/// the floor; 1.6 keeps the volume inside its tile's column
/// while reading at the fx harness's visual scale.
pub const FIELD_SIZE: f32 = 1.6;

/// World-space center of a field volume on game tile
/// `(x east, y south, z-level)`, engine scale: floor top at
/// y = 1 + 3z, volume center 0.8 above it.
pub fn engine_center(f: &PlacedField) -> Vec3 {
    Vec3::new(
        f.tile[0] as f32 + 0.5,
        1.8 + 3.0 * f.tile[2] as f32,
        -(f.tile[1] as f32 + 0.5),
    )
}

/// Load effect definitions from a voxelizer `effects.json`.
pub fn load_defs(path: &Path) -> Result<Vec<EffectDef>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("reading {}: {e}", path.display()))?;
    fx::effect::load_effects_json(&text)
}

/// The fake-house field scene, in the Phase 3 exporter's shape
/// (per-tile field lists, one displayed field per tile): a fire
/// inside the house with its coupled smoke column (same tile +
/// the z-level above), a gas tile, a standalone thin smoke, and
/// a small fire. Defs are selected by render class, so any
/// `effects.json` whose extraction covers the three headline
/// classes works (the voxelizer's real-UltiCa run covers all).
pub fn fake_house_fields(defs: &[EffectDef]) -> Result<Vec<PlacedField>, String> {
    // Preferred ids first (the real extraction splits fire into
    // per-intensity defs — fd_fire_intN is the game's fd_fire at
    // intensity N, so the scene pairs def and intensity), then
    // any def of the class.
    let pick = |class: RenderClass, prefs: &[&str]| -> Result<EffectDef, String> {
        for id in prefs {
            if let Some(d) = defs.iter().find(|d| &d.field_id == id) {
                return Ok(d.clone());
            }
        }
        defs.iter()
            .find(|d| d.render_class == class)
            .cloned()
            .ok_or_else(|| format!("effects contain no {class:?} def"))
    };
    let fire_big = pick(RenderClass::Flame, &["fd_fire_int3", "fd_fire"])?;
    let fire_small = pick(RenderClass::Flame, &["fd_fire_int1", "fd_fire"])?;
    let smoke = pick(RenderClass::Smoke, &["fd_smoke", "fd_smoke_overlay"])?;
    let gas = pick(RenderClass::Gas, &["fd_gas", "fd_fungal_haze_int2"])?;
    let at = |tile: [i32; 3], def: EffectDef, intensity: u8| PlacedField {
        tile,
        def,
        intensity,
    };
    Ok(vec![
        at([6, 6, 0], fire_big, 3),
        at([6, 6, 0], smoke.clone(), 3),
        at([6, 6, 1], smoke.clone(), 2),
        at([3, 3, 0], gas, 2),
        at([8, 8, 0], smoke, 1),
        at([4, 8, 0], fire_small, 1),
    ])
}

/// Resolve one live field id + intensity to an effect def.
/// The voxelizer extraction splits some fields per intensity
/// (`fd_fire` -> `fd_fire_int1/2/3`), so try the exact id,
/// then the per-intensity form, then the base of an
/// already-suffixed id. `None` = the pack carries no def for
/// this field (reported by the caller, never invented).
pub fn resolve_effect_def<'a>(
    defs: &'a [EffectDef],
    field_id: &str,
    intensity: u8,
) -> Option<&'a EffectDef> {
    if let Some(d) = defs.iter().find(|d| d.field_id == field_id) {
        return Some(d);
    }
    let per_intensity = format!("{field_id}_int{intensity}");
    if let Some(d) = defs.iter().find(|d| d.field_id == per_intensity) {
        return Some(d);
    }
    if let Some((base, _)) = field_id.rsplit_once("_int") {
        if let Some(d) = defs.iter().find(|d| d.field_id == base) {
            return Some(d);
        }
    }
    None
}

/// Live wire fields as placed field volumes (2026-12-26):
/// every derived field whose id resolves to an effect def,
/// in derivation order; unresolved ids are returned as the
/// missing list (deduped, first-seen order) for the caller's
/// log/gate. This is the general path — fire, smoke, gas,
/// liquid all seat through it; fire is the acceptance case.
pub fn placed_wire_fields(
    fields: &[crate::wire::WireField],
    defs: &[EffectDef],
) -> (Vec<PlacedField>, Vec<String>) {
    let mut placed = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for f in fields {
        match resolve_effect_def(defs, &f.field_id, f.intensity) {
            Some(def) => placed.push(PlacedField {
                tile: f.tile,
                def: def.clone(),
                intensity: f.intensity,
            }),
            None => {
                if !missing.contains(&f.field_id) {
                    missing.push(f.field_id.clone());
                }
            }
        }
    }
    (placed, missing)
}

/// GPU instances for `fields`, sorted back-to-front from `eye`
/// (alpha compositing order), with heat/link coupling computed
/// by fx from the full field list.
pub fn sorted_instances(fields: &[PlacedField], eye: Vec3) -> Vec<FieldInstGpu> {
    let mut sorted: Vec<PlacedField> = fields.to_vec();
    sorted.sort_by(|a, b| {
        engine_center(b)
            .distance_squared(eye)
            .partial_cmp(&engine_center(a).distance_squared(eye))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    fx::passes::build_instances(&sorted, FIELD_SIZE, engine_center)
}

/// Phase 8 wiring: GPU field instances for the transient
/// emitters alive in a frame (animations / projectiles, gate
/// 8.5's presentation half). Each emitter becomes one soft
/// volume in the fx shader class its parameters name — the same
/// pass that draws field volumes, with the emitter's own color /
/// emissive / size. Position is the emitter's *current* position
/// (projectiles interpolated by the transient system along the
/// exported endpoints — linear, because the protocol carries no
/// curve), mapped through the same engine scale as field tiles:
/// tile (x, y, z-level) -> center (x + 0.5, 1.8 + 3z, -(y + 0.5)).
/// Sound markers (`params: None`) produce no instance. The seed
/// is the emitter's ingest-time FNV-1a over its wire effect id,
/// so captures are deterministic; noise parameters are per-class
/// presentation constants (transient params carry color/emissive/size only).
///
/// Slice 4: oriented emitters WITH an axis are drawn by the
/// effect-quad pass instead (see [`effect_quad_instances`]) —
/// a slash rendered as both a quad and a blob would double-draw.
/// An oriented emitter WITHOUT an axis (a zero-length projectile)
/// has no direction to draw, so it falls back to a blob here.
pub fn transient_instances(
    emitters: &[transient::Emitter],
    now_ms: u64,
) -> Vec<FieldInstGpu> {
    emitters
        .iter()
        .filter(|e| !(e.family.is_oriented() && e.axis.is_some()))
        .filter_map(|e| {
            let p = e.params?;
            let pos = e.position(now_ms);
            Some(FieldInstGpu {
                center: [pos[0] + 0.5, 1.8 + 3.0 * pos[2], -(pos[1] + 0.5)],
                size: p.size * FIELD_SIZE,
                base_color: p.color,
                density: 0.85,
                emissive: p.emissive,
                emissive_strength: p.emissive_strength,
                noise_scale: 3.0,
                noise_speed: 1.5,
                class_id: p.render_class,
                seed: (e.seed % 1000) as f32 * 0.137,
                drift: if p.render_class == transient::CLASS_SMOKE {
                    [0.0, 0.3, 0.0]
                } else {
                    [0.0, 0.0, 0.0]
                },
                heat: 0.0,
                link: 0.0,
                _pad: [0.0; 3],
            })
        })
        .collect()
}

/// Streak length for a projectile quad, in tiles (slice 4,
/// assistant default): a tracer is a short bright segment at
/// the projectile's current position, not a beam spanning the
/// whole flight. A slash spans its full attacker->victim length
/// instead (see below).
pub const STREAK_LEN_TILES: f32 = 1.0;

/// Game tile (x east, y south, z-level) to world space, the same
/// engine scale the field pass uses: tile (x, y, z) -> centre
/// (x + 0.5, 1.8 + 3z, -(y + 0.5)).
fn world_pos(pos: [f32; 3]) -> [f32; 3] {
    [pos[0] + 0.5, 1.8 + 3.0 * pos[2], -(pos[1] + 0.5)]
}

/// Game direction (dx east, dy south, dz up) to world direction:
/// the z scale (3 blocks per level) stretches verticals, so the
/// result is re-normalized by the caller.
fn world_dir(dir: [f32; 3]) -> [f32; 3] {
    [dir[0], 3.0 * dir[2], -dir[1]]
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-6 {
        [1.0, 0.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

/// GPU effect quads for the oriented transient emitters alive in
/// a frame (slice 4): one camera-facing quad per emitter, built
/// around its long axis. A melee scratch spans attacker->victim
/// (centre = midpoint, length = that distance, width = the
/// slice-2 slash width); a projectile streak sits at the
/// projectile's current position (centre = interpolated head,
/// length = [`STREAK_LEN_TILES`], width = the slice-2 streak
/// thickness), oriented along its flight. A muzzle flash
/// (slice 6) is a star quad (`QUAD_SHAPE_STAR`) centred
/// forward of the shooter at the muzzle — half a tile along
/// the shot axis from the shooter tile centre, so it reads
/// in front of the player billboard, not behind it — with
/// the long spike pointing forward along the axis and a
/// square quad of the slice-2 star diameter. Emitters
/// without an axis, non-oriented families, and sound markers
/// produce no quad (the axis-less oriented ones fall back to
/// a field blob in [`transient_instances`]).
pub fn effect_quad_instances(
    emitters: &[transient::Emitter],
    now_ms: u64,
) -> Vec<fx::render::EffectQuadGpu> {
    emitters
        .iter()
        .filter_map(|e| {
            if !e.family.is_oriented() {
                return None;
            }
            let p = e.params?;
            let axis = e.axis?;
            let axis_w = normalize3(world_dir(axis));
            let (center, length, width, shape) = if e.family == transient::EffectFamily::MeleeScratch {
                let from_w = world_pos(e.from);
                let to_w = world_pos(e.to);
                let center = [
                    (from_w[0] + to_w[0]) / 2.0,
                    (from_w[1] + to_w[1]) / 2.0,
                    (from_w[2] + to_w[2]) / 2.0,
                ];
                let d = [
                    to_w[0] - from_w[0],
                    to_w[1] - from_w[1],
                    to_w[2] - from_w[2],
                ];
                let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                (center, length, p.size, fx::render::QUAD_SHAPE_STREAK)
            } else if e.family == transient::EffectFamily::MuzzleFlash {
                let from_w = world_pos(e.from);
                let center = [
                    from_w[0] + axis_w[0] * 0.5,
                    from_w[1] + axis_w[1] * 0.5,
                    from_w[2] + axis_w[2] * 0.5,
                ];
                (center, p.size, p.size, fx::render::QUAD_SHAPE_STAR)
            } else {
                (world_pos(e.position(now_ms)), STREAK_LEN_TILES, p.size, fx::render::QUAD_SHAPE_STREAK)
            };
            Some(fx::render::EffectQuadGpu {
                center,
                length,
                axis: axis_w,
                width,
                color: p.color,
                strength: p.emissive_strength,
                edge_color: p.edge_color,
                shape,
            })
        })
        .collect()
}

/// Sort field instances back-to-front from `eye` (the field
/// pass's alpha compositing order), stable so equal-distance
/// instances keep their input order.
pub fn sort_instances(instances: &mut [FieldInstGpu], eye: Vec3) {
    instances.sort_by(|a, b| {
        Vec3::from_array(b.center)
            .distance_squared(eye)
            .partial_cmp(&Vec3::from_array(a.center).distance_squared(eye))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

/// Slice 4 (plan D3=A): the frustum predicate for one field
/// instance — the sphere test. `size` is the volume's full side
/// length (the inscribed sphere's radius is `size / 2`), so
/// testing at radius `size` is a 2x-conservative sphere: an
/// instance is culled only when its centre is further than its
/// whole side outside a plane. Large / screen-filling volumes
/// (sky, weather) are exempt by construction: they are not field
/// instances. This is a separate predicate from the billboard
/// filter and from any game-visibility (`seen`) filter — a field
/// can be on-screen and game-hidden, or game-visible and
/// off-screen, and each filter removes a different set.
pub fn field_instance_visible(
    inst: &FieldInstGpu,
    frustum: &crate::frustum::Frustum,
) -> bool {
    frustum.intersects_sphere(Vec3::from_array(inst.center), inst.size)
}

/// Converts the RT tracer's linear depth buffer (ray distance
/// per pixel, `max_dist` on a miss) into a projected-depth
/// texture via a depth-only fullscreen pass writing
/// `@builtin(frag_depth)`.
pub struct RtDepthConvert {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

const RT_DEPTH_SHADER: &str = r#"
struct U {
    tan_aspect: vec2<f32>,   // tan(half fov y), aspect
    viewport: vec2<f32>,
    max_dist: f32, _p: f32,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> dist: array<f32>;

@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

struct FsOut { @builtin(frag_depth) z: f32 };

@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> FsOut {
    var out: FsOut;
    let px = vec2<i32>(pos.xy);
    let idx = px.y * i32(u.viewport.x) + px.x;
    let t = dist[idx];
    if (t >= u.max_dist) { out.z = 1.0; return out; }
    // Same ray construction as the tracer: view depth is the
    // ray distance projected onto the view axis.
    let ndc = vec2<f32>(
        (pos.x / u.viewport.x) * 2.0 - 1.0,
        1.0 - (pos.y / u.viewport.y) * 2.0
    );
    let ax = ndc.x * u.tan_aspect.x * u.tan_aspect.y;
    let ay = ndc.y * u.tan_aspect.x;
    let zv = t / sqrt(1.0 + ax * ax + ay * ay);
    let near = 0.1;
    let far = 600.0;
    out.z = clamp(far * (zv - near) / ((far - near) * zv), 0.0, 1.0);
    return out;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RtDepthUniforms {
    tan_aspect: [f32; 2],
    viewport: [f32; 2],
    max_dist: f32,
    _p: f32,
}

impl RtDepthConvert {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rt-depth-convert-layout"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rt-depth-convert-shader"),
            source: wgpu::ShaderSource::Wgsl(RT_DEPTH_SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rt-depth-convert-pipeline"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("rt-depth-convert-pl"),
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
                targets: &[],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout }
    }

    /// Write the projected-depth texture for one RT frame into
    /// `depth_view` (cleared first).
    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        depth_buffer: &wgpu::Buffer,
        max_dist: f32,
        camera: &RtCamera,
        size: (u32, u32),
        depth_view: &wgpu::TextureView,
    ) {
        use wgpu::util::DeviceExt;
        let uniforms = RtDepthUniforms {
            tan_aspect: [
                (camera.fov_y_deg.to_radians() * 0.5).tan(),
                camera.aspect,
            ],
            viewport: [size.0 as f32, size.1 as f32],
            max_dist,
            _p: 0.0,
        };
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rt-depth-convert-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rt-depth-convert-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: depth_buffer.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rt-depth-convert-encoder"),
        });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rt-depth-convert-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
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
            rpass.set_pipeline(&self.pipeline);
            rpass.set_bind_group(0, &bind_group, &[]);
            rpass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::WireField;

    fn def(id: &str, class: RenderClass) -> EffectDef {
        EffectDef {
            field_id: id.into(),
            render_class: class,
            base_color: [0.9, 0.4, 0.1],
            emissive_color: [1.0, 0.6, 0.2],
            emissive_strength: 2.7,
            density_scale: 0.5,
            noise_scale: 3.0,
            noise_speed: 1.5,
            buoyancy: [0.0, 0.0, 0.9],
            alpha_coverage: 0.7,
            fallback: false,
        }
    }

    /// Live fields resolve to effect defs the way the pack
    /// names them: `fd_fire` at intensity N is the per-intensity
    /// def `fd_fire_intN` (the voxelizer extraction split), a
    /// plain id resolves exactly, and an id with no def is
    /// skipped and reported, never invented.
    #[test]
    fn placed_wire_fields_resolve_intensity_defs() {
        let defs = vec![
            def("fd_fire_int1", RenderClass::Flame),
            def("fd_fire_int3", RenderClass::Flame),
            def("fd_smoke_overlay", RenderClass::Smoke),
        ];
        let fields = vec![
            WireField { tile: [17, 5, 0], field_id: "fd_fire".into(), intensity: 1 },
            WireField { tile: [20, 5, 0], field_id: "fd_fire".into(), intensity: 3 },
            WireField { tile: [20, 5, 1], field_id: "fd_smoke_overlay".into(), intensity: 2 },
            WireField { tile: [1, 1, 0], field_id: "fd_nope".into(), intensity: 1 },
        ];
        let (placed, missing) = placed_wire_fields(&fields, &defs);
        assert_eq!(placed.len(), 3);
        assert_eq!(placed[0].def.field_id, "fd_fire_int1");
        assert_eq!(placed[0].tile, [17, 5, 0]);
        assert_eq!(placed[1].def.field_id, "fd_fire_int3");
        assert_eq!(placed[2].def.field_id, "fd_smoke_overlay");
        assert_eq!(missing, vec!["fd_nope".to_string()]);
        // Intensity levels are distinct defs, so size/brightness
        // differ by construction; instances carry the seating.
        let inst = sorted_instances(&placed, Vec3::new(18.0, 6.0, -12.0));
        assert_eq!(inst.len(), 3);
        assert!(inst.iter().all(|i| i.class_id == 1 || i.class_id == 0));
    }
}

/// Every WGSL module this module hands to wgpu, for the
/// naga validation gate (readback-removal Step 1).
pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![("fxwire-rt-depth", RT_DEPTH_SHADER.to_string())]
}
