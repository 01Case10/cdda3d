//! Gate for FSR dispatch plan slice 1 (engine plumbing at
//! render resolution, pass-through upscale): a Quality frame
//! composes at render size with every FSR input texture built
//! (Rg16Float MVs, R32Float inverted-infinite depth, R8Unorm
//! reactive mask), upscales to display size, and runs post/UI
//! there (D1=A); FSR on forces render_scale = 1 (D4=A); the
//! raster renderer and the software tracer force the native
//! path; FSR-off and render_scale frames are byte-identical
//! to their pre-FSR form (deterministic re-render + pass
//! order without Upscale).
//!
//! On this VM the hwrt device is llvmpipe (software RT
//! pipeline), which is enough to trace real MVs; FSR dispatch
//! itself is slice 3, PC-verified.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use engine::capture::{CaptureArgs, RendererKind};
use engine::frame::{self, FramePass, FrameScratch};
use hwrt::FsrMode;

static GPU_LOCK: Mutex<()> = Mutex::new(());

const DISPLAY: (u32, u32) = (320, 180);

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let gpu = pollster::block_on(async {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .ok()?;
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                default_queue: wgpu::QueueDescriptor { label: None },
                label: Some("fsr-gate"),
                required_features: wgpu::Features::empty(),
                required_limits: treebuild::render::rt_device_limits(),
                memory_hints: Default::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                trace: wgpu::Trace::Off,
            })
            .await
            .ok()
    });
    assert!(
        gpu.is_some() || !hwrt::require_hw_rt(),
        "CDDA_VOXEL_REQUIRE_HW_RT=1 but no wgpu adapter/device"
    );
    gpu
}

fn ultica_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1")
}

/// Textured RT stub-house frame with every overlay layer on
/// (fields + post via demo defs, billboard crowd, look
/// cursor), so the reactive mask has real writers.
fn composed_args() -> CaptureArgs {
    let mut args = CaptureArgs {
        snapshot: "stub-house".into(),
        renderer: RendererKind::Rt,
        size: DISPLAY,
        camera_target: (6.0, 6.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 28.0,
        cutaway_z: 0,
        ..CaptureArgs::default()
    };
    let ultica = ultica_dir();
    if ultica.is_dir() {
        args.textures = Some(ultica);
    }
    args.effects_defs = Some(fx::effect::demo_defs());
    args.billboards = Some(frame::BillboardScene::fixture_crowd());
    args.look_cursor = Some([6, 6, 0]);
    args
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    cache: &mut Option<engine::rt::RtSceneCache>,
    scratch: &mut FrameScratch,
) -> (image::RgbaImage, frame::FrameOutcome) {
    let outcome = frame::render_frame_with_rt_cache(device, queue, args, cache, Some(scratch))
        .expect("render_frame");
    let (img, _) =
        frame::readback_rgba(device, queue, &outcome.texture, outcome.size).expect("readback");
    (img, outcome)
}

/// Read a render-res input texture back as raw bytes (padded
/// rows stripped), `bytes_per_pixel` wide.
fn read_texture_bytes(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: (u32, u32),
    bytes_per_pixel: u32,
) -> Vec<u8> {
    let (width, height) = size;
    let unpadded = width * bytes_per_pixel;
    let padded = unpadded.div_ceil(256) * 256;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fsr-gate-readback"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("fsr-gate-copy"),
    });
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
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().expect("map channel").expect("map readback");
    let mut bytes = Vec::with_capacity((unpadded * height) as usize);
    {
        let data = slice.get_mapped_range().expect("mapped range");
        for row in 0..height as usize {
            let start = row * padded as usize;
            bytes.extend_from_slice(&data[start..start + unpadded as usize]);
        }
    }
    staging.unmap();
    bytes
}

#[test]
fn fsr_quality_frame_builds_inputs_and_upscales() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter; skipping FSR gate");
        return;
    };
    let mut args = composed_args();
    args.fsr_mode = FsrMode::Quality;
    // D4=A: render_scale must not stack with FSR.
    args.render_scale = 2;

    let mut cache = None;
    let mut scratch = FrameScratch::new();
    // Ring: prime (reset), duplicate (reset), then steady
    // state. Three frames at a static camera.
    let mut outcome = None;
    let mut img = None;
    for i in 0..3 {
        let (im, out) = render(&device, &queue, &args, &mut cache, &mut scratch);
        let info = out.stats.fsr.expect("FSR branch ran");
        assert_eq!(info.mode, FsrMode::Quality);
        assert_eq!(info.display_size, DISPLAY);
        assert_eq!(
            info.render_size,
            FsrMode::Quality.render_size(DISPLAY),
            "render size is the Quality size, not render_scale-stacked"
        );
        assert_eq!(out.size, DISPLAY, "output is display size");
        assert_eq!(im.dimensions(), DISPLAY);
        if i < 2 {
            assert!(info.reset, "frame {i} (prime/duplicate) must reset");
        } else {
            assert!(!info.reset, "steady-state frame keeps history");
        }
        img = Some(im);
        outcome = Some(out);
    }
    let outcome = outcome.expect("outcome");
    let img = img.expect("img");
    // Pass order: world overlays at render res, Upscale, then
    // Post at display res (no UI seated in this scene).
    assert_eq!(
        outcome.stats.passes,
        [
            FramePass::World,
            FramePass::Fields,
            FramePass::Billboards,
            FramePass::Upscale,
            FramePass::Post,
        ],
        "FSR pass order (D1=A)"
    );
    assert!(outcome.stats.look_cursor);
    // The upscaled frame is a real composed scene, not flat.
    let distinct: std::collections::HashSet<[u8; 4]> = img.pixels().map(|p| p.0).collect();
    assert!(
        distinct.len() > 16,
        "only {} distinct colors",
        distinct.len()
    );

    // Input textures: pooled in the scratch, render-res sized.
    let inputs = scratch.fsr.inputs.as_ref().expect("FSR inputs pooled");
    let render_size = inputs.render_size;
    assert_eq!(
        inputs.motion.size(),
        wgpu::Extent3d {
            width: render_size.0,
            height: render_size.1,
            depth_or_array_layers: 1
        }
    );
    assert_eq!(inputs.motion.format(), wgpu::TextureFormat::Rg16Float);
    assert_eq!(inputs.depth.format(), wgpu::TextureFormat::R32Float);
    assert_eq!(inputs.reactive.format(), wgpu::TextureFormat::R8Unorm);

    // MV upload round-trip: static camera => jitter-free MVs
    // ~0 in the Rg16Float texture (f16 precision).
    let mv_bytes = read_texture_bytes(&device, &queue, &inputs.motion, render_size, 4);
    let mut max_mv = 0.0f32;
    for pair in mv_bytes.chunks_exact(4) {
        for half in pair.chunks_exact(2) {
            let v = engine::fsr::f16_to_f32(u16::from_le_bytes([half[0], half[1]]));
            max_mv = max_mv.max(v.abs());
        }
    }
    assert!(max_mv < 0.01, "static-camera MV texture max {max_mv}");

    // Depth conversion: inverted-infinite values in (0, 1],
    // sky exactly 0, and the centre-ish hit depth matches the
    // CPU reference form (near/view_z, small at scene range).
    let depth_bytes = read_texture_bytes(&device, &queue, &inputs.depth, render_size, 4);
    let depths: Vec<f32> = depth_bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    assert_eq!(depths.len(), (render_size.0 * render_size.1) as usize);
    assert!(
        depths.iter().all(|d| (0.0..=1.0).contains(d)),
        "inverted depth out of [0,1]"
    );
    let sky = depths.iter().filter(|d| **d == 0.0).count();
    let hits: Vec<f32> = depths.iter().copied().filter(|d| *d > 0.0).collect();
    assert!(sky > 0, "sky pixels must convert to 0");
    // The stub-house RT scene is mostly sky at this framing
    // (no ground plane beyond the house tiles; measured
    // ~8% hits) — the conversion proof is the median below,
    // not coverage.
    assert!(
        hits.len() > 1000,
        "scene hits present: {} hits, {} sky, {} total",
        hits.len(),
        sky,
        depths.len()
    );
    let median_hit = {
        let mut h = hits.clone();
        h.sort_by(|a, b| a.partial_cmp(b).unwrap());
        h[h.len() / 2]
    };
    // Scene range ~28 units: near/view_z ~ 0.1/28 ~ 0.0036,
    // within an order of magnitude either way.
    assert!(
        (0.0005..0.05).contains(&median_hit),
        "median inverted depth {median_hit} not near/view_z scale"
    );

    // Reactive mask: overlay writers (fields/billboards/
    // cursor) marked pixels, clamped to 0.9, and most of the
    // frame stays 0.
    let reactive = read_texture_bytes(&device, &queue, &inputs.reactive, render_size, 1);
    let max_reactive = reactive.iter().copied().max().unwrap_or(0);
    let marked = reactive.iter().filter(|b| **b > 0).count();
    assert!(marked > 0, "reactive mask has no overlay coverage");
    assert!(
        max_reactive <= (0.9f32 * 255.0).ceil() as u8,
        "reactive max {max_reactive} exceeds the 0.9 clamp"
    );
    assert!(
        marked < reactive.len() / 2,
        "reactive mask marks {marked}/{} pixels — overlays only",
        reactive.len()
    );
}

#[test]
fn fsr_raster_and_software_fall_back_to_native() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter; skipping FSR fallback gate");
        return;
    };
    // Raster + FSR: native composition, no Upscale pass, no
    // FSR info, display size out.
    let mut args = composed_args();
    args.renderer = RendererKind::Raster;
    args.fsr_mode = FsrMode::Quality;
    let mut cache = None;
    let mut scratch = FrameScratch::new();
    let (_, outcome) = render(&device, &queue, &args, &mut cache, &mut scratch);
    assert_eq!(outcome.size, DISPLAY);
    assert!(outcome.stats.fsr.is_none(), "raster must not run FSR");
    assert!(
        !outcome.stats.passes.contains(&FramePass::Upscale),
        "raster fallback ran Upscale: {:?}",
        outcome.stats.passes
    );

    // Software tracer forced + FSR: native re-render, latch
    // set so later frames skip the render-res attempt.
    let mut args = composed_args();
    args.fsr_mode = FsrMode::Quality;
    let mut cache = None;
    let mut scratch = FrameScratch::new();
    // SAFETY: serialized by GPU_LOCK; env restored after.
    unsafe { std::env::set_var("CDDA_VOXEL_HW_RT", "0") };
    let (_, outcome) = render(&device, &queue, &args, &mut cache, &mut scratch);
    let (_, outcome2) = render(&device, &queue, &args, &mut cache, &mut scratch);
    unsafe { std::env::remove_var("CDDA_VOXEL_HW_RT") };
    for outcome in [&outcome, &outcome2] {
        assert_eq!(outcome.size, DISPLAY);
        assert!(outcome.stats.fsr.is_none(), "SW fallback must not run FSR");
        assert!(!outcome.stats.passes.contains(&FramePass::Upscale));
    }
    assert!(scratch.fsr.native_fallback, "fallback latched in scratch");
}

#[test]
fn fsr_off_and_render_scale_frames_unchanged() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter; skipping FSR-off gate");
        return;
    };
    // FSR off (default): no Upscale, no FSR info, deterministic
    // byte-identical re-render through the same cache/scratch.
    let args = composed_args();
    assert_eq!(args.fsr_mode, FsrMode::Off);
    let mut cache = None;
    let mut scratch = FrameScratch::new();
    let (img1, out1) = render(&device, &queue, &args, &mut cache, &mut scratch);
    let (img2, out2) = render(&device, &queue, &args, &mut cache, &mut scratch);
    assert!(out1.stats.fsr.is_none() && out2.stats.fsr.is_none());
    assert!(!out1.stats.passes.contains(&FramePass::Upscale));
    assert_eq!(
        img1.as_raw(),
        img2.as_raw(),
        "FSR-off frame not deterministic"
    );

    // render_scale path (FSR off): integer upscale, still no
    // FSR/Upscale pass, display size out, deterministic.
    let mut args = composed_args();
    args.render_scale = 2;
    let mut cache = None;
    let mut scratch = FrameScratch::new();
    let (img1, out1) = render(&device, &queue, &args, &mut cache, &mut scratch);
    let (img2, _) = render(&device, &queue, &args, &mut cache, &mut scratch);
    assert_eq!(out1.size, DISPLAY);
    assert!(out1.stats.fsr.is_none());
    assert!(!out1.stats.passes.contains(&FramePass::Upscale));
    assert_eq!(
        img1.as_raw(),
        img2.as_raw(),
        "render_scale frame not deterministic"
    );
    // Integer upscale: every 2x2 block uniform.
    let mut nonuniform = 0usize;
    for y in (0..DISPLAY.1).step_by(2) {
        for x in (0..DISPLAY.0).step_by(2) {
            let p = img1.get_pixel(x, y);
            if img1.get_pixel(x + 1, y) != p
                || img1.get_pixel(x, y + 1) != p
                || img1.get_pixel(x + 1, y + 1) != p
            {
                nonuniform += 1;
            }
        }
    }
    assert_eq!(nonuniform, 0, "render_scale=2 must integer-upscale");
}
