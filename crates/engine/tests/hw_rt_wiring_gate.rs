//! Gate for the hwrt engine wiring: the live entry
//! (`render_rt_frame_cached_live`, hardware-preferred by
//! default) must produce a sane `RtFrameOut` — via the hardware
//! pipeline where the adapter supports it, via the software
//! fallback where it does not — and the software oracle entry
//! must keep producing its frame unchanged.

use std::sync::Mutex;

use engine::capture::CaptureArgs;
use engine::rt::{render_rt_frame_cached, render_rt_frame_cached_live, RtFrameOut};

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(
    wgpu::Device,
    wgpu::Queue,
    Option<std::sync::Arc<hwrt::HwContext>>,
)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(desc);
    let gpu = engine::gpu::create_device(&instance, None, "hw-rt-wiring-gate");
    assert!(
        gpu.is_some() || !hwrt::require_hw_rt(),
        "CDDA_VOXEL_REQUIRE_HW_RT=1 but no wgpu adapter/device"
    );
    let gpu = gpu?;
    assert!(
        gpu.hw_context.is_some() || !hwrt::require_hw_rt(),
        "CDDA_VOXEL_REQUIRE_HW_RT=1 but no HW RT context on the shared device"
    );
    Some((gpu.device, gpu.queue, gpu.hw_context))
}

fn args() -> CaptureArgs {
    let mut args = CaptureArgs::default();
    args.size = (64, 64);
    args
}

/// Read the frame's color texture back (padded rows stripped).
fn read_color(device: &wgpu::Device, queue: &wgpu::Queue, frame: &RtFrameOut) -> Vec<u8> {
    let (width, height) = frame.size;
    let padded = (width * 4).div_ceil(256) * 256;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("hw-rt-wiring-readback"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("hw-rt-wiring-copy"),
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
    queue.submit([encoder.finish()]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().expect("map channel").expect("map readback");
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    {
        let data = slice.get_mapped_range().expect("mapped range");
        for row in 0..height as usize {
            let start = row * padded as usize;
            pixels.extend_from_slice(&data[start..start + (width * 4) as usize]);
        }
    }
    staging.unmap();
    pixels
}

fn distinct_colors(rgba: &[u8]) -> usize {
    let mut colors: Vec<&[u8]> = rgba.as_chunks::<4>().0.iter().map(|p| &p[..]).collect();
    colors.sort();
    colors.dedup();
    colors.len()
}

#[test]
fn live_entry_produces_sane_frame_and_oracle_entry_still_works() {
    let _guard = GPU_LOCK.lock().unwrap();
    let Some((device, queue, hw_context)) = gpu() else {
        eprintln!("no wgpu adapter; skipping hw rt wiring gate");
        return;
    };
    let mut args = args();
    args.hw_context = hw_context.clone();

    // Live entry: hardware-preferred by default, software
    // fallback on unsupported adapters. Either way the frame
    // contract holds.
    let mut cache = None;
    let live = render_rt_frame_cached_live(&device, &queue, &args, None, None, &mut cache)
        .expect("live RT frame");
    assert_eq!(live.size, (64, 64));
    assert_eq!(live.max_dist, 1000.0);
    let live_pixels = read_color(&device, &queue, &live);
    assert_eq!(live_pixels.len(), 64 * 64 * 4);
    assert!(
        distinct_colors(&live_pixels) > 1,
        "live frame is a single flat color"
    );

    // Second live frame reuses the cached scene.
    let live2 = render_rt_frame_cached_live(&device, &queue, &args, None, None, &mut cache)
        .expect("second live RT frame");
    assert_eq!(live2.size, (64, 64));
    assert_eq!(cache.as_ref().map(|c| c.build_count()), Some(1));

    // Software oracle entry: unchanged contract.
    let mut sw_cache = None;
    let sw = render_rt_frame_cached(&device, &queue, &args, None, None, &mut sw_cache)
        .expect("software RT frame");
    assert_eq!(sw.size, (64, 64));
    let sw_pixels = read_color(&device, &queue, &sw);
    assert!(distinct_colors(&sw_pixels) > 1, "software frame is flat");
}

/// Parity slice 4 (billboards): billboards composite in
/// frame::render_frame over the RT frame's depth, so the HW
/// frame already carries them — this gate pins that: fixture
/// crowd visible under HW (differs from no-billboard HW frame)
/// and depth-correct vs SW (frames near-identical).
#[test]
fn billboards_composite_over_hw_frame_like_sw() {
    let _guard = GPU_LOCK.lock().unwrap();
    let Some((device, queue, hw_context)) = gpu() else {
        eprintln!("no wgpu adapter; skipping billboard parity gate");
        return;
    };
    let mut args = CaptureArgs::default();
    args.size = (320, 180);
    args.snapshot = "stub-house".into();
    args.renderer = engine::capture::RendererKind::Rt;
    args.camera_target = (6.0, 6.0);
    args.yaw_deg = 45.0;
    args.pitch_deg = 45.0;
    args.distance = 28.0;
    args.cutaway_z = 0;
    args.hw_context = hw_context.clone();
    let render = |args: &CaptureArgs| -> Vec<u8> {
        let outcome = engine::frame::render_frame(&device, &queue, args).expect("render_frame");
        let (img, _) =
            engine::frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
                .expect("readback");
        img.into_raw()
    };
    // SAFETY: serialized by GPU_LOCK; env restored after.
    unsafe { std::env::set_var("CDDA_VOXEL_HW_RT", "1") };
    let hw_plain = render(&args);
    args.billboards = Some(engine::frame::BillboardScene::fixture_crowd());
    let hw = render(&args);
    unsafe { std::env::set_var("CDDA_VOXEL_HW_RT", "0") };
    let sw = render(&args);
    unsafe { std::env::remove_var("CDDA_VOXEL_HW_RT") };
    let mean_diff = |a: &[u8], b: &[u8]| -> f64 {
        a.iter()
            .zip(b.iter())
            .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as f64)
            .sum::<f64>()
            / a.len() as f64
    };
    let visible = mean_diff(&hw, &hw_plain);
    let parity = mean_diff(&hw, &sw);
    assert!(visible > 0.05, "billboards not visible over HW frame: {visible:.4}");
    assert!(parity < 2.0, "HW vs SW billboard frame diverged: {parity:.4}");
}

/// Step 2 gate (readback-removal plan): Blitz menu render
/// and an HW RT trace on the one shared device, no
/// validation errors. This is the composition the old
/// two-device split made impossible to validate together.
#[test]
fn blitz_menu_and_hw_trace_share_one_device() {
    // Blitz layout recursion overflows the default 2 MiB
    // test-thread stack (the capture CLI's main thread is
    // fine); run on a 16 MiB stack like the live loop.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(blitz_menu_and_hw_trace_share_one_device_inner)
        .expect("spawn gate thread")
        .join()
        .expect("gate thread panicked");
}

fn blitz_menu_and_hw_trace_share_one_device_inner() {
    let _guard = GPU_LOCK.lock().unwrap();
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(desc);
    let Some(gpu) = engine::gpu::create_device(&instance, None, "menu-hw-shared-gate") else {
        assert!(
            !hwrt::require_hw_rt(),
            "CDDA_VOXEL_REQUIRE_HW_RT=1 but no wgpu adapter"
        );
        eprintln!("no wgpu adapter; skipping menu+HW shared-device gate");
        return;
    };
    assert!(
        gpu.hw_context.is_some() || !hwrt::require_hw_rt(),
        "CDDA_VOXEL_REQUIRE_HW_RT=1 but no HW RT context on the shared device"
    );
    let error_scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    // Menu on the shared device.
    let (menu, _hud) = engine::blitz_menu::render_menu_frame(
        &instance,
        &gpu.adapter,
        &gpu.device,
        &gpu.queue,
        "options",
        (640, 360),
    )
    .expect("blitz menu render");
    assert!(menu.is_some(), "options menu frame seated");
    // HW trace on the same device (live entry, context
    // seated). Without an RT context this is the software
    // frame — still one device, still no validation error.
    let mut args = args();
    args.hw_context = gpu.hw_context.clone();
    let mut cache = None;
    let live = render_rt_frame_cached_live(&gpu.device, &gpu.queue, &args, None, None, &mut cache)
        .expect("live RT frame on shared device");
    assert_eq!(live.size, (64, 64));
    let error = pollster::block_on(error_scope.pop());
    assert!(
        error.is_none(),
        "validation error on shared device: {error:?}"
    );
}

/// Step 4 gate: three consecutive injected HW render
/// errors disable HW RT for the session; software frames
/// continue throughout. Two errors + a success resets the
/// count (the breaker is consecutive, not cumulative).
#[test]
fn three_consecutive_hw_errors_disable_hw_and_sw_continues() {
    let _guard = GPU_LOCK.lock().unwrap();
    let Some((device, queue, hw_context)) = gpu() else {
        eprintln!("no wgpu adapter; skipping circuit-breaker gate");
        return;
    };
    let Some(context) = hw_context else {
        assert!(
            !hwrt::require_hw_rt(),
            "CDDA_VOXEL_REQUIRE_HW_RT=1 but no HW RT context"
        );
        eprintln!("no HW RT context; skipping circuit-breaker gate");
        return;
    };
    let mut args = args();
    args.hw_context = Some(context.clone());
    let mut cache = None;
    let mut frame = |cache: &mut Option<engine::rt::RtSceneCache>| {
        render_rt_frame_cached_live(&device, &queue, &args, None, None, cache)
            .expect("frame renders (HW or SW)")
    };
    // Baseline HW frame.
    assert!(frame(&mut cache).hw_traced, "baseline frame is HW-traced");
    // Two errors: SW frames, breaker not yet tripped.
    context.inject_render_error();
    context.inject_render_error();
    assert!(!frame(&mut cache).hw_traced, "injected error 1 -> SW");
    assert!(!frame(&mut cache).hw_traced, "injected error 2 -> SW");
    assert!(!context.hw_disabled(), "2 errors must not disable HW");
    // Success resets the consecutive count.
    assert!(frame(&mut cache).hw_traced, "HW recovers after 2 errors");
    // Three consecutive errors trip the breaker.
    for i in 1..=3 {
        context.inject_render_error();
        assert!(!frame(&mut cache).hw_traced, "injected error {i} -> SW");
    }
    assert!(context.hw_disabled(), "3 consecutive errors disable HW");
    // HW stays off; software frames keep coming.
    let sw = frame(&mut cache);
    assert!(!sw.hw_traced, "HW stays off after the breaker trips");
    assert_eq!(sw.size, (64, 64));
    assert!(
        distinct_colors(&read_color(&device, &queue, &sw)) > 4,
        "software frame after breaker is a sane image"
    );
}
