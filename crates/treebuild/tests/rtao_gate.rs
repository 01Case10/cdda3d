//! RTAO spike gate (2026-12-15, Joey approved the spike).
//!
//! The legacy occupancy AO counts the 4 tangent neighbour cells
//! outside a face and applies ONE factor to the whole face
//! (`ao = 1 - 0.10*occ`). Two provable failures:
//! 1. a floor tile beside a wall gets a flat factor — no
//!    gradient toward the wall, where true hemisphere
//!    visibility falls continuously to ~0.5 at the wall base;
//! 2. geometry more than one cell away contributes nothing,
//!    even inside a 2-cell AO radius.
//!
//! RTAO (8 fixed cosine-weighted hemisphere rays in `shade()`,
//! radius 2 cells, linear distance falloff — assistant-default
//! numbers, not ratified) must fix both while leaving open
//! flat floor at ao = 1 exactly (no self-hit acne).
//!
//! Scene: white floor, 3-high wall along x = 17. Pure indirect
//! light (sun/moon colours zeroed -> overcast collapse, the
//! hemisphere term is the only light), so measured luminance
//! is proportional to the AO factor. Assertions compare the
//! RTAO render against the occupancy render of the same scene
//! (`render_occupancy_ao`), so they fail on the pre-spike
//! shader where both renders are the occupancy frame.

use glam::Vec3;
use lighting::SkyUniforms;
use treebuild::build::{build_tree, BuildConfig};
use treebuild::render::{RtCamera, RtRenderer};
use treebuild::world::{VoxelCell, VoxelWorld, LIT_BRIGHT};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
}

fn gpu() -> Option<Gpu> {
    let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(instance_desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let info = adapter.get_info();
    let name = format!("{} ({:?}, {:?})", info.name, info.device_type, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        default_queue: wgpu::QueueDescriptor { label: None },
        label: Some("rtao-gate-device"),
        required_features: wgpu::Features::empty(),
        required_limits: treebuild::render::rt_device_limits(),
        memory_hints: Default::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        trace: wgpu::Trace::Off,
    }))
    .ok()?;
    Some(Gpu { device, queue, name })
}

fn read_rgba(gpu: &Gpu, texture: &wgpu::Texture, size: (u32, u32)) -> Vec<u8> {
    let (w, h) = size;
    let unpadded = w * 4;
    let padded = unpadded.div_ceil(256) * 256;
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rtao-gate-readback"),
        size: (padded * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().unwrap().unwrap();
    let mut out = Vec::with_capacity((unpadded * h) as usize);
    {
        let data = slice.get_mapped_range().expect("staging buffer mapped");
        for row in 0..h as usize {
            let s = row * padded as usize;
            out.extend_from_slice(&data[s..s + unpadded as usize]);
        }
    }
    staging.unmap();
    out
}

fn read_depth(gpu: &Gpu, buffer: &wgpu::Buffer, count: usize) -> Vec<f32> {
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rtao-gate-depth"),
        size: (count * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, (count * 4) as u64);
    gpu.queue.submit([encoder.finish()]);
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().unwrap().unwrap();
    let data = slice.get_mapped_range().expect("staging buffer mapped");
    let out: Vec<f32> = bytemuck::cast_slice(&data).to_vec();
    drop(data);
    staging.unmap();
    out
}

fn pixel_rd(camera: &RtCamera, size: (u32, u32), x: u32, y: u32) -> Vec3 {
    let fwd = (camera.target - camera.eye).normalize_or_zero();
    let right = fwd.cross(Vec3::Z).normalize_or_zero();
    let up = right.cross(fwd);
    let tan = (camera.fov_y_deg.to_radians() * 0.5).tan();
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;
    let ndc = glam::Vec2::new(
        (px / size.0 as f32) * 2.0 - 1.0,
        1.0 - (py / size.1 as f32) * 2.0,
    );
    (fwd + ndc.x * tan * camera.aspect * right + ndc.y * tan * up).normalize()
}

/// White floor z=0 (top z=1), wall x=17, z=1..=3.
fn wall_world() -> VoxelWorld {
    let mut w = VoxelWorld::new();
    for y in 8..25 {
        for x in 8..25 {
            let mut c = VoxelCell::new([1.0, 1.0, 1.0], 1);
            c.lit = LIT_BRIGHT;
            w.set([x, y, 0], c);
        }
    }
    for y in 8..25 {
        for z in 1..=3 {
            let mut c = VoxelCell::new([0.6, 0.6, 0.6], 2);
            c.lit = LIT_BRIGHT;
            w.set([17, y, z], c);
        }
    }
    w
}

struct Frame {
    px: Vec<u8>,
    depth: Vec<f32>,
    max_dist: f32,
}

fn render(gpu: &Gpu, world: &VoxelWorld, camera: &RtCamera, size: (u32, u32), rtao: bool) -> Frame {
    let built = build_tree(world, BuildConfig::default()).unwrap();
    let (renderer, scene) = RtRenderer::with_scene(&gpu.device, &gpu.queue, &built);
    let mut sky = SkyUniforms::neutral();
    sky.sun_color = [0.0, 0.0, 0.0, 0.0];
    sky.moon_color = [0.0, 0.0, 0.0, 0.0];
    scene.set_sky(&gpu.queue, &sky);
    let frame = if rtao {
        renderer.render(&gpu.device, &gpu.queue, &scene, camera, size, true)
    } else {
        renderer.render_occupancy_ao(&gpu.device, &gpu.queue, &scene, camera, size, true)
    };
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    Frame {
        px: read_rgba(gpu, &frame.color, size),
        depth: read_depth(gpu, &frame.depth, (size.0 * size.1) as usize),
        max_dist: frame.max_dist,
    }
}

/// Median luminance of floor-top pixels (hit z = 1) whose hit
/// point satisfies `pred`.
fn median_lum(frame: &Frame, camera: &RtCamera, size: (u32, u32), pred: impl Fn(Vec3) -> bool) -> f32 {
    let mut lums: Vec<f32> = Vec::new();
    for y in 0..size.1 {
        for x in 0..size.0 {
            let p = (y * size.0 + x) as usize;
            if frame.depth[p] >= frame.max_dist {
                continue;
            }
            let hitp = camera.eye + pixel_rd(camera, size, x, y) * frame.depth[p];
            if (hitp.z - 1.0).abs() >= 0.05 || !pred(hitp) {
                continue;
            }
            let i = p * 4;
            lums.push(
                (0.299 * frame.px[i] as f32
                    + 0.587 * frame.px[i + 1] as f32
                    + 0.114 * frame.px[i + 2] as f32)
                    / 255.0,
            );
        }
    }
    assert!(lums.len() > 50, "region must show >50 px, got {}", lums.len());
    lums.sort_by(|a, b| a.partial_cmp(b).unwrap());
    lums[lums.len() / 2]
}

#[test]
fn rtao_gradient_radius_and_open_floor() {
    let Some(gpu) = gpu() else {
        eprintln!("rtao gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("rtao gate adapter: {}", gpu.name);
    let camera = RtCamera {
        eye: Vec3::new(5.0, 16.5, 12.0),
        target: Vec3::new(16.5, 16.5, 1.0),
        fov_y_deg: 50.0,
        aspect: 4.0 / 3.0,
    };
    let size = (640u32, 480u32);
    let world = wall_world();
    let rt = render(&gpu, &world, &camera, size, true);
    let occ = render(&gpu, &world, &camera, size, false);

    // Tile x=16, directly beside the wall: near third vs far
    // third. Occupancy: flat (one factor for the whole tile).
    let near = |h: Vec3| h.x > 16.67 && h.x < 17.0 && h.y > 14.0 && h.y < 19.0;
    let far = |h: Vec3| h.x > 16.0 && h.x < 16.33 && h.y > 14.0 && h.y < 19.0;
    let (rt_near, rt_far) = (median_lum(&rt, &camera, size, near), median_lum(&rt, &camera, size, far));
    let (occ_near, occ_far) = (
        median_lum(&occ, &camera, size, near),
        median_lum(&occ, &camera, size, far),
    );
    println!("beside-wall tile: rtao near {rt_near:.3} far {rt_far:.3}; occupancy near {occ_near:.3} far {occ_far:.3}");
    assert!(
        rt_near < rt_far * 0.88,
        "RTAO must gradient across the beside-wall tile (near {rt_near:.3} vs far {rt_far:.3}); occupancy is flat ({occ_near:.3} vs {occ_far:.3})"
    );

    // Tile x=15: wall is 1-2 cells away. Occupancy reads ao=1
    // (its +x neighbour cell is empty); RTAO radius 2 must
    // still darken the wall-side third.
    let two_away = |h: Vec3| h.x > 15.67 && h.x < 16.0 && h.y > 14.0 && h.y < 19.0;
    let (rt2, occ2) = (
        median_lum(&rt, &camera, size, two_away),
        median_lum(&occ, &camera, size, two_away),
    );
    println!("two-away tile near third: rtao {rt2:.3} occupancy {occ2:.3}");
    assert!(
        rt2 < occ2 * 0.985,
        "RTAO must occlude from 1-2 cells away (rtao {rt2:.3} vs occupancy {occ2:.3})"
    );

    // Open floor far from the wall: ao = 1 in both, no acne.
    let open = |h: Vec3| h.x > 10.0 && h.x < 12.0 && h.y > 14.0 && h.y < 19.0;
    let (rt_open, occ_open) = (
        median_lum(&rt, &camera, size, open),
        median_lum(&occ, &camera, size, open),
    );
    println!("open floor: rtao {rt_open:.3} occupancy {occ_open:.3}");
    assert!(
        (rt_open - occ_open).abs() <= occ_open * 0.02,
        "open flat floor must be unchanged (rtao {rt_open:.3} vs occupancy {occ_open:.3})"
    );
}
