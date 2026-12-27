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
    let mut renderer = match renderer_for_scene(context, &world, None, None, 3.0) {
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
    println!(
        "deterministic: rgba={} depth={}",
        frame.rgba == again.rgba,
        frame.depth == again.depth
    );
    let hits = frame
        .depth
        .iter()
        .filter(|d| **d < config.max_distance)
        .count();
    println!("primary hits: {hits}/{}", frame.depth.len());

    let mut ppm = format!("P6\n{} {}\n255\n", frame.width, frame.height).into_bytes();
    for pixel in frame.rgba.as_chunks::<4>().0 {
        ppm.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(&out_path, ppm).expect("write PPM");
    println!("wrote {out_path}");
}
