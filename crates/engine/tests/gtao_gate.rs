//! GTAO gate (AO-modes lane, 2026-12-15): the depth-only
//! ground-truth AO post pass (`engine::gtao`) must darken
//! floor pixels toward a wall base with a gradient, leave
//! open floor unchanged, and leave sky (depth = far)
//! byte-identical. Written failing-first: against an
//! identity/no-op pass the wall-base assertions fail
//! (near == open), which is the pre-lane behaviour.
//!
//! The synthetic scene is analytic view-space geometry
//! (camera at the origin looking down -z, fov 60 — the
//! engine projection): a floor plane y = -3 and a back
//! wall z = -14 rising from it, uniform grey colour, sky
//! a distinct colour at depth 1.0. Projected depth uses
//! the engine mapping (near 0.1 / far 600, fxwire's
//! RtDepthConvert formula), so the pass reads exactly
//! the depth contract both renderer families produce.
//!
//! The frame-level half drives `frame::render_frame` on
//! the stub house in both renderers: GTAO must change
//! the frame vs Base, Ray-traced raster must equal Base
//! raster byte-for-byte (raster falls back to Base), and
//! the GTAO pass must record itself between World and
//! Fields/Billboards (before billboards/fx, so sprite
//! quads do not halo).

use std::sync::Mutex;

use engine::capture::{CaptureArgs, RendererKind};
use engine::frame::{self, FramePass};
use engine::gtao::GtaoPass;
use engine::render::{create_depth_texture, CAPTURE_FORMAT, DEPTH_FORMAT};
use engine::video::AoMode;

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    pollster::block_on(async {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .ok()?;
        let name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("gtao-gate-device"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()?;
        Some((device, queue, name))
    })
}

/// Analytic scene classification per pixel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Surf {
    Sky,
    /// Floor hit, view-space z (negative).
    Floor,
    Wall,
}

struct Synthetic {
    size: (u32, u32),
    color: Vec<u8>,
    depth: Vec<f32>,
    surf: Vec<Surf>,
    /// View-space hit z per pixel (0 for sky).
    hit_z: Vec<f32>,
}

fn synthetic(size: (u32, u32)) -> Synthetic {
    let (w, h) = size;
    let aspect = w as f32 / h as f32;
    let tan = 30f32.to_radians().tan();
    let (near, far) = (0.1f32, 600.0f32);
    let mut color = Vec::with_capacity((w * h * 4) as usize);
    let mut depth = Vec::with_capacity((w * h) as usize);
    let mut surf = Vec::with_capacity((w * h) as usize);
    let mut hit_z = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let ndc_x = ((x as f32 + 0.5) / w as f32) * 2.0 - 1.0;
            let ndc_y = 1.0 - ((y as f32 + 0.5) / h as f32) * 2.0;
            // Ray direction (unnormalised): (ndc.x*tan*aspect,
            // ndc.y*tan, -1). View depth zv = -z at the hit.
            let dx = ndc_x * tan * aspect;
            let dy = ndc_y * tan;
            // Floor y=-3: t = -3/dy (dy<0), hit z = -t.
            // Wall z=-14: t=14, hit y = 14*dy (wall spans
            // y in [-3, 6], x in [-20, 20]).
            let mut best: Option<(f32, Surf)> = None; // (t, surf)
            if dy < -1e-6 {
                let t = -3.0 / dy;
                let hx = dx * t;
                if (-20.0..=20.0).contains(&hx) && t <= 30.0 {
                    best = Some((t, Surf::Floor));
                }
            }
            {
                let t = 14.0f32;
                let hy = dy * t;
                let hx = dx * t;
                if (-3.0..=6.0).contains(&hy) && (-20.0..=20.0).contains(&hx) {
                    if best.is_none_or(|(bt, _)| t < bt) {
                        best = Some((t, Surf::Wall));
                    }
                }
            }
            match best {
                Some((t, s)) => {
                    let zv = t; // -z_view (ray z component is -1)
                    depth.push(far * (zv - near) / ((far - near) * zv));
                    surf.push(s);
                    hit_z.push(-zv);
                    color.extend_from_slice(&[200, 200, 200, 255]);
                }
                None => {
                    depth.push(1.0);
                    surf.push(Surf::Sky);
                    hit_z.push(0.0);
                    color.extend_from_slice(&[30, 60, 120, 255]);
                }
            }
        }
    }
    Synthetic {
        size,
        color,
        depth,
        surf,
        hit_z,
    }
}

/// Upload the synthetic depth into a Depth32Float texture
/// via a frag_depth fullscreen pass (the RtDepthConvert
/// shape — write_texture into a depth texture is not a
/// portable route).
fn upload_depth(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Synthetic,
) -> (wgpu::Texture, wgpu::TextureView) {
    use wgpu::util::DeviceExt;
    let (texture, view) = create_depth_texture(device, scene.size);
    let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("gtao-gate-depth-src"),
        contents: bytemuck::cast_slice(&scene.depth),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("gtao-gate-depth-uniforms"),
        contents: bytemuck::bytes_of(&[scene.size.0 as f32, scene.size.1 as f32]),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("gtao-gate-depth-shader"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
struct U { viewport: vec2<f32> };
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
    out.z = dist[px.y * i32(u.viewport.x) + px.x];
    return out;
}
"#
            .into(),
        ),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("gtao-gate-depth-layout"),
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
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("gtao-gate-depth-pipeline"),
        layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gtao-gate-depth-pl"),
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
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("gtao-gate-depth-bg"),
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: buf.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("gtao-gate-depth-encoder"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gtao-gate-depth-pass"),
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
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
    (texture, view)
}

fn median(values: &mut [f32]) -> f32 {
    assert!(!values.is_empty(), "region must have pixels");
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    values[values.len() / 2]
}

#[test]
fn gtao_wall_base_gradient_open_floor_and_sky_unchanged() {
    let _lock = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        eprintln!("gtao gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("gtao gate adapter: {name}");
    let size = (640u32, 480u32);
    let scene = synthetic(size);

    let color = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("gtao-gate-color"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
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
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &scene.color,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.0 * 4),
            rows_per_image: Some(size.1),
        },
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );
    let (_depth_tex, depth_view) = upload_depth(&device, &queue, &scene);

    let pass = GtaoPass::new(&device, CAPTURE_FORMAT);
    let out = pass.apply(&device, &queue, &color, &depth_view, size);
    let (img, _) = frame::readback_rgba(&device, &queue, &out, size).expect("readback");
    let lum = |i: usize| -> f32 {
        let p = img.get_pixel((i as u32) % size.0, (i as u32) / size.0);
        (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0
    };

    // Floor bands by distance from the wall (wall at
    // z=-14): near base z in [-13.8,-13.2], mid
    // [-12.5,-11.5], open [-8,-6]. Centre columns only,
    // away from the side edges.
    let band = |z0: f32, z1: f32| -> f32 {
        let mut vals: Vec<f32> = Vec::new();
        for y in 0..size.1 {
            for x in (size.0 / 3)..(2 * size.0 / 3) {
                let i = (y * size.0 + x) as usize;
                if scene.surf[i] == Surf::Floor && scene.hit_z[i] >= z0 && scene.hit_z[i] <= z1 {
                    vals.push(lum(i));
                }
            }
        }
        assert!(vals.len() > 100, "band [{z0},{z1}] px {}", vals.len());
        median(&mut vals)
    };
    let near = band(-13.8, -13.2);
    let mid = band(-12.5, -11.5);
    let open = band(-8.0, -6.0);
    println!("gtao floor luminance: near-wall {near:.3} mid {mid:.3} open {open:.3}");
    // Threshold vs the assistant-default strength cap
    // 0.5: even a perfect corner (visibility 0.5) maps
    // to a 0.75 linear factor, ~0.88 in sRGB luminance;
    // the near band (0.2-0.8 cells from the wall, radius
    // 2) sits well short of that, so 0.95 is the honest
    // bound — still far from the identity pass's 1.00.
    assert!(
        near < open * 0.95,
        "GTAO must darken the wall base (near {near:.3} vs open {open:.3})"
    );
    assert!(
        near < mid && mid <= open * 1.01,
        "GTAO must gradient away from the wall (near {near:.3} mid {mid:.3} open {open:.3})"
    );
    // Open floor: unchanged (input grey 200/255 = 0.784).
    assert!(
        (open - 200.0 / 255.0).abs() <= 3.0 / 255.0,
        "open floor must be unchanged (open {open:.3} vs input {:.3})",
        200.0 / 255.0
    );

    // Sky: every sky pixel byte-identical to the input.
    let mut sky_bad = 0usize;
    let mut sky_n = 0usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let i = (y * size.0 + x) as usize;
            if scene.surf[i] == Surf::Sky {
                sky_n += 1;
                let p = img.get_pixel(x, y);
                if p.0 != [30, 60, 120, 255] {
                    sky_bad += 1;
                }
            }
        }
    }
    assert!(sky_n > 1000, "sky present ({sky_n} px)");
    assert_eq!(sky_bad, 0, "sky pixels must be unchanged ({sky_bad}/{sky_n} differ)");
}

#[test]
fn gtao_frame_integration_both_renderers() {
    let _lock = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        eprintln!("gtao frame gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("gtao frame gate adapter: {name}");
    let render = |renderer: RendererKind, ao: AoMode| {
        let args = CaptureArgs {
            renderer,
            ao_mode: ao,
            size: (320, 180),
            // Closer than the default 28 so the house fills
            // the frame and contact regions are a real
            // fraction of it (at 28 the whole house is a
            // small island in sky).
            distance: 14.0,
            ..CaptureArgs::default()
        };
        let outcome = frame::render_frame(&device, &queue, &args).expect("render_frame");
        let (img, _) =
            frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
                .expect("readback");
        (img, outcome.stats.passes)
    };
    let diff_frac = |a: &image::RgbaImage, b: &image::RgbaImage| -> f64 {
        let n = (a.width() * a.height()) as usize;
        let differ = a
            .pixels()
            .zip(b.pixels())
            .filter(|(p, q)| p.0 != q.0)
            .count();
        differ as f64 / n as f64
    };

    // Raster: GTAO changes the frame; Ray-traced falls
    // back to Base byte-for-byte.
    let (raster_base, base_passes) = render(RendererKind::Raster, AoMode::Base);
    let (raster_gtao, gtao_passes) = render(RendererKind::Raster, AoMode::Gtao);
    let (raster_rt, _) = render(RendererKind::Raster, AoMode::RayTraced);
    println!(
        "raster gtao-vs-base diff frac {:.4}; passes base {base_passes:?} gtao {gtao_passes:?}",
        diff_frac(&raster_gtao, &raster_base)
    );
    // Bound vs the scene: contact regions (wall bases,
    // corners) are a thin strip of this exterior shot —
    // measured 0.0025 of pixels change. 0.001 still
    // separates a real pass from identity (0.0000, the
    // failing-first run); the synthetic gate above
    // carries the strength/gradient assertions.
    assert!(
        diff_frac(&raster_gtao, &raster_base) > 0.001,
        "GTAO must visibly change the raster frame"
    );
    assert_eq!(
        raster_rt.as_raw(),
        raster_base.as_raw(),
        "Ray-traced raster falls back to Base byte-for-byte"
    );
    assert!(
        !base_passes.contains(&FramePass::Gtao),
        "no GTAO pass in Base mode"
    );
    let gtao_at = gtao_passes
        .iter()
        .position(|p| *p == FramePass::Gtao)
        .expect("GTAO pass recorded");
    assert_eq!(
        gtao_passes[gtao_at - 1],
        FramePass::World,
        "GTAO runs immediately after World (before fields/billboards/fx)"
    );

    // RT: GTAO (no shade AO + post pass) differs from
    // Base (occupancy shade AO, no post pass).
    let (rt_base, _) = render(RendererKind::Rt, AoMode::Base);
    let (rt_gtao, rt_gtao_passes) = render(RendererKind::Rt, AoMode::Gtao);
    println!(
        "rt gtao-vs-base diff frac {:.4}; passes {rt_gtao_passes:?}",
        diff_frac(&rt_gtao, &rt_base)
    );
    assert!(
        diff_frac(&rt_gtao, &rt_base) > 0.001,
        "GTAO must visibly change the RT frame"
    );
    assert!(rt_gtao_passes.contains(&FramePass::Gtao));
}
