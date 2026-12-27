//! PC verification entry point for the hardware RT pipeline.
//!
//! Run: `cargo run -p hwrt --example hwrt_probe --release`
//! (optional args: width height output.ppm)
//!
//! Prints the adapter probe, traces a small voxel scene twice
//! (determinism check), writes a PPM, and reports BLAS build /
//! trace wall times. On an adapter without RT pipelines it
//! prints the graceful `Unsupported` reason and exits 0 — that
//! is the fallback contract, not a failure.

use hwrt::{own_device_context, probe_caps, probe_support, renderer_for_scene, HwRtCamera, HwRtConfig};
use treebuild::world::{VoxelCell, VoxelWorld};

fn scene() -> VoxelWorld {
    let mut world = VoxelWorld::new();
    for x in -8..9 {
        for y in -8..9 {
            world.set([x, y, 0], VoxelCell::new([0.35, 0.35, 0.38], 1));
        }
    }
    // A small tower + wall so shadows have something to land on.
    for z in 1..5 {
        world.set([0, 0, z], VoxelCell::new([0.85, 0.25, 0.2], 2));
    }
    for x in 2..6 {
        for z in 1..3 {
            world.set([x, 2, z], VoxelCell::new([0.25, 0.55, 0.85], 3));
        }
    }
    world
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let width: u32 = args.first().and_then(|a| a.parse().ok()).unwrap_or(640);
    let height: u32 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(640);
    let out_path = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "hwrt_probe.ppm".into());

    match probe_caps() {
        Ok(caps) => {
            println!("caps: {}", caps.summary());
            for reason in &caps.reasons {
                println!("caps: {reason}");
            }
        }
        Err(e) => println!("caps probe: {e}"),
    }

    match probe_support() {
        Ok(support) => {
            println!(
                "adapter: {} ({}, {})",
                support.adapter_name, support.backend, support.device_type
            );
            println!(
                "ray_tracing_pipelines={} ray_query={} primitive_index={} max_ray_recursion_depth={}",
                support.ray_tracing_pipelines,
                support.ray_query,
                support.primitive_index,
                support.max_ray_recursion_depth
            );
            if !support.is_supported() {
                println!("unsupported: adapter lacks the RT pipeline features; software tracer stays in charge");
                return;
            }
        }
        Err(e) => {
            println!("probe: {e}");
            return;
        }
    }

    let config = HwRtConfig {
        enabled: true,
        ..Default::default()
    };
    let camera = HwRtCamera {
        eye: [-11.0, -11.0, 10.0],
        target: [0.5, 0.5, 1.0],
        fov_y_deg: 55.0,
        aspect: width as f32 / height as f32,
    };
    let world = scene();
    // Own-device context (the standalone form; the engine
    // seats a context on its shared device instead).
    let context = match own_device_context() {
        Ok(context) => context,
        Err(e) => {
            println!("context: {e}");
            return;
        }
    };
    println!(
        "context: {} ({}) id={}",
        context.adapter_name(),
        context.backend(),
        context.id()
    );
    let mut renderer = match renderer_for_scene(context.clone(), &world, None, None, 3.0) {
        Ok(renderer) => renderer,
        Err(e) => {
            println!("renderer: {e}");
            return;
        }
    };
    let frame = match renderer.render(&config, &camera, (width, height)) {
        Ok(frame) => frame,
        Err(e) => {
            println!("render: {e}");
            return;
        }
    };
    let again = renderer
        .render(&config, &camera, (width, height))
        .expect("second render on supported hardware");
    let stats = &frame.stats;
    println!(
        "scene: {} cells, {} faces, {} triangles",
        stats.cells, stats.faces, stats.triangles
    );
    println!(
        "blas_build_ms={:.3} chunks_built={} chunks_reused={} trace_ms={:.3} shadows_active={} max_recursion_depth={}",
        stats.blas_build_ms,
        stats.chunks_built,
        stats.chunks_reused,
        stats.trace_ms,
        stats.shadows_active,
        stats.max_recursion_depth
    );
    // Probe-only readback (production frames stay on GPU).
    let (rgba, depth) = readback(&frame);
    let (again_rgba, again_depth) = readback(&again);
    println!(
        "deterministic: rgba={} depth={}",
        rgba == again_rgba,
        depth == again_depth
    );
    let hits = depth.iter().filter(|d| **d < config.max_distance).count();
    println!("primary hits: {hits}/{}", depth.len());

    let mut ppm = format!("P6\n{} {}\n255\n", frame.width, frame.height).into_bytes();
    for pixel in rgba.as_chunks::<4>().0 {
        ppm.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(&out_path, ppm).expect("write PPM");
    println!("wrote {out_path}");
}

/// Copy the frame's color texture + depth buffer to CPU
/// (probe only; the engine consumes the GPU handles).
fn readback(frame: &hwrt::HwRtFrame) -> (Vec<u8>, Vec<f32>) {
    use hwrt::wgpu;
    let device = &frame.device;
    let queue = &frame.queue;
    let (width, height) = (frame.width, frame.height);
    let padded = (width * 4).div_ceil(256) * 256;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("probe-readback"),
        size: (padded * height) as u64 + width as u64 * height as u64 * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("probe-readback-encoder"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &frame.color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    encoder.copy_buffer_to_buffer(
        &frame.depth,
        0,
        &staging,
        (padded * height) as u64,
        width as u64 * height as u64 * 4,
    );
    queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().expect("map channel").expect("map readback");
    let data = slice.get_mapped_range().expect("mapped range").to_vec();
    staging.unmap();
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        let start = y * padded as usize;
        rgba.extend_from_slice(&data[start..start + (width * 4) as usize]);
    }
    let depth_start = (padded * height) as usize;
    let depth: Vec<f32> = data[depth_start..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    (rgba, depth)
}
