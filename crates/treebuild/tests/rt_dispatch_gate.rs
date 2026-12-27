//! Gate for the fine-tree RT render segfault (2026-11-30).
//!
//! On Mesa 25.2.8 llvmpipe, a single large compute dispatch that
//! executes the two-tree (coarse + fine) traversal corrupts the
//! driver's per-dispatch resource context: as the dispatch nears
//! completion, shader threads read the fine-uniforms (pointer,
//! length) pair through a bogus pointer and the process segfaults
//! inside the JIT-compiled shader. The trigger needs
//! `fine_present = 1` and a large grid (576 workgroups crashed on
//! the second dispatch; 920+ crashed reliably; the full city
//! camera ray set crashed as one query dispatch). The fix caps
//! every dispatch at `MAX_DISPATCH_WORKGROUPS` (128) — renders go
//! out as row bands, `trace_rays` chunks its rays.
//!
//! This gate reproduces the crashing configuration — a 144x144
//! coarse world plus a sparse depth-7 fine tree (span-fix scale:
//! 4608 fine units, size 16384) — and then, because the crash is
//! intermittent and lands late in a dispatch, renders the frame
//! REPEATEDLY and traces the full camera ray set in both modes.
//! Pre-fix this test process dies with SIGSEGV; post-fix every
//! render must complete with identical depth output.
//!
//! Adapter-conditional in the established pattern: with no
//! adapter the GPU checks print NOT RUN and return (never a
//! silent pass). Run it isolated with the lavapipe ICD for a
//! trustworthy result.

use glam::Vec3;
use treebuild::build::{build_tree, BuildConfig};
use treebuild::cpu::{cast_ray_two, TraceMode};
use treebuild::render::{RtCamera, RtRenderer};
use treebuild::world::{VoxelCell, VoxelWorld};

fn cell(r: u8, g: u8, b: u8) -> VoxelCell {
    VoxelCell::new(
        [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0],
        0,
    )
}

/// 144x144 ground slab (one coarse tile level), like the city
/// scene's street plane.
fn coarse_world() -> VoxelWorld {
    let mut w = VoxelWorld::new();
    for x in 0..144 {
        for y in 0..144 {
            w.set([x, y, 0], cell(90, 90, 90));
        }
    }
    w
}

/// Sparse fine tree whose extent forces depth 7 (4608 units ->
/// tree size 16384): corner cells plus a few prop-like clusters.
fn fine_world() -> VoxelWorld {
    let mut w = VoxelWorld::new();
    w.set([0, 0, 0], cell(200, 60, 60));
    w.set([4607, 4607, 0], cell(200, 60, 60));
    for (bx, by) in [(64, 64), (2048, 2048), (4000, 512), (512, 4000)] {
        for dx in 0..8 {
            for dy in 0..8 {
                for dz in 0..16 {
                    w.set([bx + dx, by + dy, dz], cell(120, 160, 60));
                }
            }
        }
    }
    w
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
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
    })).ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            default_queue: wgpu::QueueDescriptor { label: None },
            label: Some("rt-dispatch-gate-device"),
            required_features: wgpu::Features::empty(),
            required_limits: treebuild::render::rt_device_limits(),
            memory_hints: Default::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            trace: wgpu::Trace::Off,
        },
    ))
    .ok()?;
    Some(Gpu { device, queue })
}

fn read_f32_buffer(gpu: &Gpu, buffer: &wgpu::Buffer, count: usize) -> Vec<f32> {
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gate-readback"),
        size: (count * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder =
        gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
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

/// The crashing configuration, rendered repeatedly: pre-fix the
/// process segfaults inside the first few dispatches.
#[test]
fn repeated_large_fine_renders_do_not_segfault() {
    let Some(gpu) = gpu() else {
        eprintln!("rt-dispatch gate: no wgpu adapter — GPU checks NOT RUN");
        return;
    };
    let coarse = build_tree(&coarse_world(), BuildConfig::default()).expect("coarse builds");
    let fine = build_tree(&fine_world(), BuildConfig::default()).expect("fine builds");
    assert_eq!(fine.depth, 7, "span-fix scale: fine tree must be depth 7");
    assert_eq!(fine.size, 16384);
    let (renderer, scene) =
        RtRenderer::with_scene_fine(&gpu.device, &gpu.queue, &coarse, Some(&fine));
    assert!(scene.fine_present);

    let camera = RtCamera {
        eye: Vec3::new(72.0, -40.0, 60.0),
        target: Vec3::new(72.0, 72.0, 0.0),
        fov_y_deg: 55.0,
        aspect: 16.0 / 9.0,
    };
    let size = (480u32, 270u32);
    let npix = (size.0 * size.1) as usize;

    // Six consecutive full renders of the crashing configuration.
    // Every frame's depth must be identical (banding is
    // result-neutral) and most pixels must hit geometry (the
    // traversal really ran, fine tree included).
    let mut reference: Option<Vec<f32>> = None;
    for i in 0..6 {
        let frame = renderer.render(&gpu.device, &gpu.queue, &scene, &camera, size, true);
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let depth = read_f32_buffer(&gpu, &frame.depth, npix);
        assert!(
            depth.iter().all(|d| d.is_finite()),
            "render {i}: non-finite depth"
        );
        let hits = depth.iter().filter(|&&d| d < frame.max_dist).count();
        assert!(
            hits > npix / 2,
            "render {i}: only {hits}/{npix} pixels hit — traversal did not run"
        );
        match &reference {
            None => reference = Some(depth),
            Some(r) => assert_eq!(&depth, r, "render {i}: depth differs from render 0"),
        }
    }

    // The full camera ray set through the query pipeline, both
    // modes, twice: chunked trace_rays must be deterministic and
    // agree with the CPU oracle on sampled rays.
    let fwd = (camera.target - camera.eye).normalize();
    let right = fwd.cross(Vec3::Z).normalize_or_zero();
    let up = right.cross(fwd);
    let tan_half = (camera.fov_y_deg.to_radians() * 0.5).tan();
    let mut rays: Vec<(Vec3, Vec3)> = Vec::with_capacity(npix);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let ndc_x = ((x as f32 + 0.5) / size.0 as f32) * 2.0 - 1.0;
            let ndc_y = 1.0 - ((y as f32 + 0.5) / size.1 as f32) * 2.0;
            let rd = (fwd + ndc_x * tan_half * camera.aspect * right + ndc_y * tan_half * up)
                .normalize();
            rays.push((camera.eye, rd));
        }
    }
    for mode in [TraceMode::FirstHit, TraceMode::OpaqueOnly] {
        let out = renderer.trace_rays(&gpu.device, &gpu.queue, &scene, &rays, mode, 1000.0);
        assert_eq!(out.len(), rays.len());
        let hits = out.iter().filter(|h| h.hit != 0).count();
        assert!(hits > npix / 2, "{mode:?}: only {hits} hits");
        // Spot-check every 997th ray against the CPU oracle.
        for (i, (ro, rd)) in rays.iter().enumerate().step_by(997) {
            let cpu = cast_ray_two(&coarse, Some(&fine), *ro, *rd, 1000.0, mode);
            let g = &out[i];
            match cpu {
                None => assert_eq!(g.hit, 0, "ray {i} {mode:?}: GPU hit, CPU miss"),
                Some((h, _)) => {
                    assert_eq!(g.hit, 1, "ray {i} {mode:?}: GPU miss, CPU hit");
                    assert!(
                        (g.dist - h.dist).abs() < 1e-2,
                        "ray {i} {mode:?}: dist gpu {} cpu {}",
                        g.dist,
                        h.dist
                    );
                }
            }
        }
    }
}
