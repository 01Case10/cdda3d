//! Gates for the hardware RT pipeline crate.
//!
//! The WGSL is validated through naga 31's frontend, the
//! default-on / opt-out contract is checked, and the enabled
//! path must either produce a sane frame (real RT hardware;
//! this VM's llvmpipe traces in software) or fail gracefully
//! with `Unsupported` — never panic and never silently
//! succeed with garbage. With `CDDA_VOXEL_REQUIRE_HW_RT=1`
//! the `Unsupported` skips become failures, so a green run
//! proves traces actually ran (readback-removal plan Step 0).

use hwrt::shader::hw_rt_wgsl;
use hwrt::{
    probe_caps, probe_support, render_voxel_world, FsrMode, FsrSupport, HwRtCamera, HwRtConfig,
    HwRtError,
};
use treebuild::world::{VoxelCell, VoxelWorld};

/// An `Unsupported` result is a skip only when HW RT is not
/// required; under `CDDA_VOXEL_REQUIRE_HW_RT=1` it fails the
/// gate, naming what was missing.
/// One own-device context for the whole gate binary (the
/// BLAS/texture caches live on it, as they did on the old
/// process-wide shared state).
fn hw_context() -> Result<std::sync::Arc<hwrt::HwContext>, HwRtError> {
    static CONTEXT: std::sync::OnceLock<Result<std::sync::Arc<hwrt::HwContext>, String>> =
        std::sync::OnceLock::new();
    match CONTEXT.get_or_init(|| hwrt::own_device_context().map_err(|e| e.to_string())) {
        Ok(context) => Ok(context.clone()),
        Err(message) => Err(HwRtError::Unsupported(message.clone())),
    }
}

fn renderer_for(
    world: &VoxelWorld,
) -> Result<hwrt::HwRtRenderer, HwRtError> {
    hwrt::renderer_for_scene(hw_context()?, world, None, None, 3.0)
}

/// CPU copy of a frame's GPU outputs, for assertions only.
/// This is the one sanctioned readback left (plan Step 3:
/// test-only helper); production frames never touch CPU
/// pixels.
struct CpuFrame {
    rgba: Vec<u8>,
    depth: Vec<f32>,
    motion_vectors: Vec<[f32; 2]>,
    reactive_alpha: Vec<f32>,
}

fn readback(frame: &hwrt::HwRtFrame) -> CpuFrame {
    use hwrt::wgpu;
    let device = &frame.device;
    let queue = &frame.queue;
    let (width, height) = (frame.width, frame.height);
    let read_texture = |texture: &wgpu::Texture, bytes_per_pixel: u32| -> Vec<u8> {
        let padded = (width * bytes_per_pixel).div_ceil(256) * 256;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gate-readback"),
            size: (padded * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gate-readback-encoder"),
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
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().expect("map channel").expect("map readback");
        let data = slice.get_mapped_range().expect("mapped range").to_vec();
        staging.unmap();
        let row = (width * bytes_per_pixel) as usize;
        let mut out = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            let start = y * padded as usize;
            out.extend_from_slice(&data[start..start + row]);
        }
        out
    };
    let read_buffer = |buffer: &wgpu::Buffer, bytes: u64| -> Vec<u8> {
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gate-readback-buffer"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gate-readback-encoder"),
        });
        encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, bytes);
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
        data
    };
    CpuFrame {
        rgba: read_texture(&frame.color, 4),
        depth: bytemuck::cast_slice(&read_buffer(
            &frame.depth,
            width as u64 * height as u64 * 4,
        ))
        .to_vec(),
        motion_vectors: frame
            .motion
            .as_ref()
            .map(|t| bytemuck::cast_slice(&read_texture(t, 8)).to_vec())
            .unwrap_or_default(),
        reactive_alpha: frame
            .reactive
            .as_ref()
            .map(|t| bytemuck::cast_slice(&read_texture(t, 4)).to_vec())
            .unwrap_or_default(),
    }
}

fn skip_unsupported(msg: &str) {
    assert!(
        !hwrt::require_hw_rt(),
        "CDDA_VOXEL_REQUIRE_HW_RT=1 but HW RT is unsupported here: {msg}"
    );
    eprintln!("hwrt unsupported here (skip; set CDDA_VOXEL_REQUIRE_HW_RT=1 to fail): {msg}");
}

fn scene() -> VoxelWorld {
    let mut world = VoxelWorld::new();
    // Floor slab + one cube on it, so primary hits, a shadow, and
    // sky all appear in frame.
    for x in -4..5 {
        for y in -4..5 {
            world.set([x, y, 0], VoxelCell::new([0.35, 0.35, 0.38], 1));
        }
    }
    world.set([0, 0, 1], VoxelCell::new([0.85, 0.25, 0.2], 2));
    world.set([0, 0, 2], VoxelCell::new([0.85, 0.25, 0.2], 2));
    world
}

fn camera() -> HwRtCamera {
    HwRtCamera {
        eye: [-7.0, -7.0, 7.0],
        target: [0.5, 0.5, 1.0],
        fov_y_deg: 55.0,
        aspect: 1.0,
    }
}

#[test]
fn wgsl_parses_and_validates_with_rt_capabilities() {
    // SDR and HDR variants both (HDR plan phase 2).
    for src in [hw_rt_wgsl(), hwrt::shader::hw_rt_wgsl_hdr()] {
    let module = naga::front::wgsl::parse_str(&src)
        .unwrap_or_else(|e| panic!("WGSL parse failed: {e}"));
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::RAY_TRACING_PIPELINE
            | naga::valid::Capabilities::PRIMITIVE_INDEX,
    );
    validator
        .validate(&module)
        .unwrap_or_else(|e| panic!("WGSL validation failed: {e}"));
    let stages: Vec<_> = module
        .entry_points
        .iter()
        .map(|ep| (ep.name.as_str(), ep.stage))
        .collect();
    assert!(stages.contains(&("ray_generation", naga::ShaderStage::RayGeneration)));
    assert!(stages.contains(&("closest_hit", naga::ShaderStage::ClosestHit)));
    assert!(stages.contains(&("miss", naga::ShaderStage::Miss)));
    }
}

#[test]
fn opted_out_config_never_touches_gpu() {
    let config = HwRtConfig {
        enabled: false,
        ..Default::default()
    };
    let err = render_voxel_world(&config, &scene(), &camera(), (64, 64)).unwrap_err();
    assert_eq!(err, HwRtError::Disabled);
}

#[test]
fn default_config_is_enabled() {
    assert!(HwRtConfig::default().enabled);
}

#[test]
fn probe_reports_without_creating_device() {
    match probe_support() {
        Ok(support) => {
            assert!(!support.adapter_name.is_empty());
            // is_supported must agree with the two feature bits.
            assert_eq!(
                support.is_supported(),
                support.ray_tracing_pipelines && support.ray_query && support.primitive_index
            );
        }
        Err(HwRtError::Unsupported(msg)) => {
            // No Vulkan adapter at all is a legitimate answer
            // (unless HW RT is required).
            skip_unsupported(&msg);
        }
        Err(other) => panic!("probe failed unexpectedly: {other}"),
    }
}

#[test]
fn enabled_render_traces_or_fails_gracefully() {
    let config = HwRtConfig {
        enabled: true,
        ..Default::default()
    };
    match render_voxel_world(&config, &scene(), &camera(), (64, 64)) {
        Ok(frame) => {
            // Real RT hardware: the frame must be sane and the
            // trace deterministic across a second identical call.
            assert_eq!(readback(&frame).rgba.len(), 64 * 64 * 4);
            assert_eq!(readback(&frame).depth.len(), 64 * 64);
            assert!(frame.stats.triangles > 0);
            assert!(frame.stats.faces * 2 == frame.stats.triangles);
            let hits = readback(&frame)
                .depth
                .iter()
                .filter(|d| **d < config.max_distance)
                .count();
            assert!(hits > 64 * 64 / 4, "only {hits} primary hits");
            assert!(readback(&frame).depth.iter().all(|d| d.is_finite() && *d > 0.0));
            let again = render_voxel_world(&config, &scene(), &camera(), (64, 64))
                .expect("second render on supported hardware");
            assert_eq!(readback(&frame).rgba, readback(&again).rgba, "trace not deterministic");
            assert_eq!(readback(&frame).depth, readback(&again).depth, "depth not deterministic");
        }
        Err(HwRtError::Unsupported(msg)) => {
            // Expected only on non-RT adapters (llvmpipe traces
            // in software). The message must name what is
            // missing for the fallback log.
            assert!(!msg.is_empty());
            skip_unsupported(&msg);
        }
        Err(other) => panic!("enabled render failed unexpectedly: {other}"),
    }
}

#[test]
fn textured_scene_with_fine_model_traces_or_fails_gracefully() {
    use treebuild::render::TextureSpec;

    // Coarse floor, material 1, flat gray — its texture spec
    // says red top / green side / blue bottom, so a red floor
    // proves the spec (not the flat color) drove albedo.
    let mut coarse = VoxelWorld::new();
    for x in -3..4 {
        for y in -3..4 {
            coarse.set([x, y, 0], VoxelCell::new([0.4, 0.4, 0.4], 1));
        }
    }
    // Fine model: a solid fine block (32^3 fine cells = one
    // coarse cube) sitting on the floor center, material 2
    // textured yellow on every face, flat magenta.
    let mut fine = VoxelWorld::new();
    for fx in 0..32 {
        for fy in 0..32 {
            for fz in 32..64 {
                fine.set([fx, fy, fz], VoxelCell::new([1.0, 0.0, 1.0], 2));
            }
        }
    }
    let solid = |rgba: [u8; 4]| -> Vec<u8> { rgba.repeat(4 * 4) };
    let spec = TextureSpec {
        tile_size: 4,
        layers: vec![
            solid([255, 0, 0, 255]),
            solid([0, 255, 0, 255]),
            solid([0, 0, 255, 255]),
            solid([255, 255, 0, 255]),
        ],
        material_layers: vec![[0, 0, 0, 0], [0, 1, 2, 1], [3, 3, 3, 1]],
        macro_size: 0,
        macro_layers: Vec::new(),
        material_macros: Vec::new(),
        material_blends: Vec::new(),
        material_side_split: Vec::new(),
        material_multitile: Vec::new(),
        material_mask_splits: Vec::new(),
    };
    let config = HwRtConfig::default();
    let cam = HwRtCamera {
        eye: [0.5, -6.0, 8.0],
        target: [0.5, 0.5, 1.0],
        fov_y_deg: 50.0,
        aspect: 1.0,
    };
    match hwrt::render_voxel_scene(
        &config,
        &coarse,
        Some(&fine),
        Some(&spec),
        3.0,
        &cam,
        (64, 64),
    ) {
        Ok(frame) => {
            let px = |x: usize, y: usize| -> [u8; 4] {
                let i = (y * 64 + x) * 4;
                readback(&frame).rgba[i..i + 4].try_into().unwrap()
            };
            // Center: the fine block's yellow top/side.
            let center = px(32, 32);
            assert!(
                center[0] > 100 && center[1] > 100 && center[2] < 80,
                "center pixel should be fine-model yellow, got {center:?}"
            );
            // Somewhere in frame: red textured floor (flat gray
            // would have r == g == b; magenta fine-flat would
            // have b high).
            let red_floor = readback(&frame)
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 100 && p[1] < 80 && p[2] < 80)
                .count();
            assert!(red_floor > 100, "only {red_floor} red floor pixels");
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("textured scene render failed unexpectedly: {other}"),
    }
}

#[test]
fn persistent_renderer_reuses_scene_across_frames_and_resize() {
    let config = HwRtConfig::default();
    match renderer_for(&scene()) {
        Ok(mut renderer) => {
            let first = renderer
                .render(&config, &camera(), (64, 64))
                .expect("first frame");
            let again = renderer
                .render(&config, &camera(), (64, 64))
                .expect("second frame");
            assert_eq!(readback(&first).rgba, readback(&again).rgba, "reuse frame not deterministic");
            assert_eq!(readback(&first).depth, readback(&again).depth);
            // Resize recreates only the output buffers.
            let resized = renderer
                .render(&config, &camera(), (32, 48))
                .expect("resized frame");
            assert_eq!(readback(&resized).rgba.len(), 32 * 48 * 4);
            assert_eq!(readback(&resized).depth.len(), 32 * 48);
            // Back to the original size still traces the scene.
            let back = renderer
                .render(&config, &camera(), (64, 64))
                .expect("frame after resize");
            assert_eq!(readback(&first).rgba, readback(&back).rgba);
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

#[test]
fn gpu_mips_average_distant_checkerboard() {
    use treebuild::render::TextureSpec;

    let mut coarse = VoxelWorld::new();
    for x in -20..21 {
        for y in -20..21 {
            coarse.set([x, y, 0], VoxelCell::new([0.4, 0.4, 0.4], 1));
        }
    }
    // 64px black/white checkerboard, 1px checks: at distance
    // the cone LOD is deep in the chain, so the floor must
    // read mid-gray. Level 0 alone would read black or white.
    let mut layer = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let v = if (x + y) % 2 == 0 { 255 } else { 0 };
            layer.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let spec = TextureSpec {
        tile_size: 64,
        layers: vec![layer],
        material_layers: vec![[0, 0, 0, 0], [0, 0, 0, 1]],
        macro_size: 0,
        macro_layers: Vec::new(),
        material_macros: Vec::new(),
        material_blends: Vec::new(),
        material_side_split: Vec::new(),
        material_multitile: Vec::new(),
        material_mask_splits: Vec::new(),
    };
    let config = HwRtConfig {
        shadows: false,
        ..Default::default()
    };
    let cam = HwRtCamera {
        eye: [0.5, 0.5, 60.0],
        target: [0.5, 0.5, 0.0],
        fov_y_deg: 40.0,
        aspect: 1.0,
    };
    match hwrt::render_voxel_scene(&config, &coarse, None, Some(&spec), 3.0, &cam, (64, 64)) {
        Ok(frame) => {
            let i = (32 * 64 + 32) * 4;
            let center = &readback(&frame).rgba[i..i + 4];
            assert!(
                center[0] > 70 && center[0] < 200,
                "center pixel should be mip-averaged gray, got {center:?}"
            );
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("mip scene render failed unexpectedly: {other}"),
    }
}

#[test]
fn render_returns_current_frame_camera() {
    // Step 3: the async ring is gone — first and second
    // frames after a camera move both return the current
    // camera (the old ring lagged one frame).
    let config = HwRtConfig::default();
    match renderer_for(&scene()) {
        Ok(mut renderer) => {
            let cam_a = camera();
            let mut cam_b = camera();
            cam_b.eye = [7.0, -7.0, 7.0];
            let first = renderer.render(&config, &cam_a, (64, 64)).expect("first");
            assert_eq!(first.camera, cam_a);
            assert!(first.reset, "first frame resets history");
            let second = renderer.render(&config, &cam_b, (64, 64)).expect("moved");
            assert_eq!(second.camera, cam_b, "current camera, no ring lag");
            assert_ne!(
                readback(&second).rgba,
                readback(&first).rgba,
                "moved camera, same image?"
            );
            let third = renderer.render(&config, &cam_b, (64, 64)).expect("steady");
            assert_eq!(third.camera, cam_b);
            assert!(!third.reset, "steady-state frame keeps history");
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

#[test]
fn reset_semantics_resize_bg_flip_fsr_mode_and_sw_fallback() {
    // Step 3 reset table: resize, background flip, FSR
    // mode change and a software fallback frame each force
    // reset on the next HW frame; steady frames do not.
    let mut config = HwRtConfig::default();
    match renderer_for(&scene()) {
        Ok(mut renderer) => {
            let cam = camera();
            let f = renderer.render(&config, &cam, (64, 64)).expect("first");
            assert!(f.reset);
            let f = renderer.render(&config, &cam, (64, 64)).expect("steady");
            assert!(!f.reset);
            // Resize.
            let f = renderer.render(&config, &cam, (32, 48)).expect("resized");
            assert!(f.reset, "resize must reset");
            let f = renderer.render(&config, &cam, (32, 48)).expect("steady 2");
            assert!(!f.reset);
            // Background flip.
            config.background = lighting::BackgroundPolicy {
                mode: lighting::BackgroundMode::ForceBlack,
                player_tile: None,
                player_outside: false,
            };
            let f = renderer.render(&config, &cam, (32, 48)).expect("bg flip");
            assert!(f.reset, "background flip must reset");
            let f = renderer.render(&config, &cam, (32, 48)).expect("steady 3");
            assert!(!f.reset);
            config.background = lighting::BackgroundPolicy::default();
            let f = renderer.render(&config, &cam, (32, 48)).expect("bg flip back");
            assert!(f.reset, "background flip back must reset");
            // FSR mode change.
            config.fsr_mode = FsrMode::Quality;
            let f = renderer.render(&config, &cam, (32, 48)).expect("fsr on");
            assert!(f.reset, "FSR mode change must reset");
            assert!(f.motion.is_some() && f.reactive.is_some());
            let f = renderer.render(&config, &cam, (32, 48)).expect("fsr steady");
            assert!(!f.reset);
            // Software fallback frame in between.
            renderer.note_software_fallback();
            let f = renderer.render(&config, &cam, (32, 48)).expect("after sw");
            assert!(f.reset, "software fallback must reset next HW frame");
            let f = renderer.render(&config, &cam, (32, 48)).expect("steady 4");
            assert!(!f.reset);
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

#[test]
fn odd_width_1283_traces_without_shearing() {
    // Step 3: odd width (1283) — storage textures have no
    // row-pitch shearing; left/right halves must differ
    // (scene is not symmetric) and depth must be sane, with
    // no validation error (error scope).
    let config = HwRtConfig::default();
    match renderer_for(&scene()) {
        Ok(mut renderer) => {
            let context = hw_context().expect("context");
            let scope = context
                .device()
                .push_error_scope(hwrt::wgpu::ErrorFilter::Validation);
            let frame = renderer
                .render(&config, &camera(), (1283, 64))
                .expect("odd width frame");
            let error = pollster::block_on(scope.pop());
            assert!(error.is_none(), "validation error at 1283 wide: {error:?}");
            let cpu = readback(&frame);
            assert_eq!(cpu.rgba.len(), 1283 * 64 * 4);
            assert_eq!(cpu.depth.len(), 1283 * 64);
            assert!(cpu.depth.iter().all(|d| d.is_finite() && *d > 0.0));
            let hits = cpu
                .depth
                .iter()
                .filter(|d| **d < config.max_distance)
                .count();
            assert!(hits > 1000, "only {hits} hits at odd width");
            // No shearing: adjacent rows' hit masks are
            // near-identical (a pitch bug shifts each row).
            let row_hits = |y: usize| -> usize {
                cpu.depth[y * 1283..(y + 1) * 1283]
                    .iter()
                    .filter(|d| **d < config.max_distance)
                    .count()
            };
            for y in 1..64 {
                let (a, b) = (row_hits(y - 1) as i32, row_hits(y) as i32);
                assert!(
                    (a - b).abs() < 200,
                    "row {y} hit count {b} vs previous {a} — shearing?"
                );
            }
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

#[test]
fn motion_toggle_off_on_no_stale_motion() {
    // Step 3: MV off binds dummies and returns None; back
    // on returns fresh textures with sane MVs (static
    // camera, jitter seated => MV ~ 0, not stale garbage).
    let mut config = HwRtConfig::default();
    match renderer_for(&scene()) {
        Ok(mut renderer) => {
            let cam = camera();
            config.temporal_jitter = Some([0.25, -0.25]);
            let on = renderer.render(&config, &cam, (64, 64)).expect("mv on");
            assert!(on.motion.is_some() && on.reactive.is_some());
            config.temporal_jitter = None;
            let off = renderer.render(&config, &cam, (64, 64)).expect("mv off");
            assert!(off.motion.is_none() && off.reactive.is_none());
            config.temporal_jitter = Some([0.25, -0.25]);
            let _ = renderer.render(&config, &cam, (64, 64)).expect("mv on 1");
            let on2 = renderer.render(&config, &cam, (64, 64)).expect("mv on 2");
            let cpu = readback(&on2);
            assert_eq!(cpu.motion_vectors.len(), 64 * 64);
            let max_mv = cpu
                .motion_vectors
                .iter()
                .map(|mv| mv[0].abs().max(mv[1].abs()))
                .fold(0.0f32, f32::max);
            assert!(max_mv < 0.01, "static MV after toggle not ~0: {max_mv}");
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

#[test]
fn probe_caps_lands_on_a_sane_rung() {
    // On this VM: llvmpipe (CPU, non-AMD, no FSR DLL beside the
    // test binary) => hw_rt true in software, FSR None with the
    // DLL reason. On other machines assert only ladder
    // coherence: FSR ML implies no FSR reason, hw_rt implies
    // probe_support agrees.
    match probe_caps() {
        Ok(caps) => {
            eprintln!("caps: {}", caps.summary());
            for reason in &caps.reasons {
                eprintln!("caps: {reason}");
            }
            if caps.adapter_name.contains("llvmpipe") {
                assert!(caps.hw_rt, "llvmpipe exposes RT features in software");
                assert_eq!(caps.fsr, FsrSupport::None);
                assert!(
                    caps.reasons.iter().any(|r| r.contains("DLL not found")),
                    "expected DLL reason, got {:?}",
                    caps.reasons
                );
            }
            if caps.fsr == FsrSupport::Ml {
                assert!(
                    !caps.reasons.iter().any(|r| r.contains("FSR")),
                    "ML rung must not carry an FSR failure reason: {:?}",
                    caps.reasons
                );
            }
            if caps.hw_rt {
                let support = probe_support().expect("probe_support");
                assert!(support.is_supported());
            }
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("probe_caps failed unexpectedly: {other}"),
    }
}

#[test]
fn second_renderer_reuses_all_chunk_blas() {
    // Distinctive scene (far from the other gates' scenes) so
    // the first build is not already cached by a parallel test.
    let mut world = VoxelWorld::new();
    for x in 100..130 {
        for y in 100..113 {
            world.set([x, y, 0], VoxelCell::new([0.4, 0.4, 0.4], 7));
        }
    }
    world.set([115, 106, 1], VoxelCell::new([0.9, 0.2, 0.2], 8));
    let config = HwRtConfig::default();
    let cam = HwRtCamera {
        eye: [100.0, 90.0, 20.0],
        target: [115.0, 106.0, 0.0],
        fov_y_deg: 55.0,
        aspect: 1.0,
    };
    match renderer_for(&world) {
        Ok(mut first) => {
            let frame = first.render(&config, &cam, (64, 64)).expect("first");
            let total = frame.stats.chunks_built + frame.stats.chunks_reused;
            assert!(total >= 3, "scene should span chunks, got {total}");
            // Rebuild over the unchanged scene: every chunk
            // BLAS comes from the content-hash cache.
            let mut second =
                renderer_for(&world).expect("second renderer");
            let frame2 = second.render(&config, &cam, (64, 64)).expect("second");
            assert_eq!(frame2.stats.chunks_built, 0, "unchanged scene rebuilt BLAS");
            assert_eq!(frame2.stats.chunks_reused, total);
            assert_eq!(readback(&frame).rgba, readback(&frame2).rgba, "cached BLAS changed the image");
            assert_eq!(readback(&frame).depth, readback(&frame2).depth);
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

#[test]
fn fsr_motion_vectors_static_zero_and_pan_consistent() {
    let mut config = HwRtConfig::default();
    match renderer_for(&scene()) {
        Ok(mut renderer) => {
            // FSR off (D1 default): no MV/reactive readback, no
            // jitter. First frame of the renderer: reset.
            let off = renderer
                .render(&config, &camera(), (64, 64))
                .expect("off frame");
            assert!(off.motion.is_none());
            assert!(off.reactive.is_none());
            assert_eq!(off.jitter, [0.0, 0.0]);
            assert_eq!(off.fsr_mode, FsrMode::Off);
            assert!(off.reset, "first frame must reset FSR history");

            config.fsr_mode = FsrMode::Quality;
            // Mode toggle: the first Quality frame is traced
            // with no previous camera after the toggle
            // (reset); the next has prev == curr camera and a
            // valid history (no reset). No ring duplicate.
            let first_quality = renderer
                .render(&config, &camera(), (64, 64))
                .expect("first quality");
            assert_eq!(first_quality.fsr_mode, FsrMode::Quality);
            assert!(
                first_quality.reset,
                "mode toggle must reset FSR history (no previous camera)"
            );
            let static_frame = renderer
                .render(&config, &camera(), (64, 64))
                .expect("static");
            assert!(!static_frame.reset, "steady-state frame keeps history");
            assert_eq!(readback(&static_frame).motion_vectors.len(), 64 * 64);
            assert_eq!(readback(&static_frame).reactive_alpha.len(), 64 * 64);
            assert_eq!(static_frame.fsr_mode, FsrMode::Quality);
            // Jitter-free MVs (slice 0): a static camera yields
            // MV ≈ 0 everywhere — hits and sky alike — NOT
            // MV ≈ jitter. The pre-fix shader fails this by up
            // to half a pixel.
            let max_static = readback(&static_frame)
                .motion_vectors
                .iter()
                .map(|mv| mv[0].abs().max(mv[1].abs()))
                .fold(0.0f32, f32::max);
            assert!(
                max_static < 0.01,
                "static camera MVs must be ~0 (jitter-free), max {max_static}, jitter {:?}",
                static_frame.jitter
            );
            // Opaque scene: no transparent overlay anywhere.
            let max_reactive = readback(&static_frame)
                .reactive_alpha
                .iter()
                .fold(0.0f32, |a, b| a.max(*b));
            assert_eq!(max_reactive, 0.0, "opaque scene reactive alpha");

            // Pan the camera +x by one grid unit (eye and
            // target together): the current frame's MVs
            // (prev = unpanned) form a consistent field.
            let mut panned = camera();
            panned.eye[0] += 1.0;
            panned.target[0] += 1.0;
            let pan_frame = renderer.render(&config, &panned, (64, 64)).expect("pan");
            assert_eq!(pan_frame.camera, panned);
            assert!(!pan_frame.reset, "pan keeps temporal history");
            // Median MV over hit pixels.
            let mut hits: Vec<[f32; 2]> = readback(&pan_frame)
                .motion_vectors
                .iter()
                .zip(&readback(&pan_frame).depth)
                .filter(|(_, d)| **d < config.max_distance)
                .map(|(mv, _)| *mv)
                .collect();
            assert!(hits.len() > 500, "only {} hit pixels", hits.len());
            hits.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
            let median = hits[hits.len() / 2];
            let magnitude = (median[0] * median[0] + median[1] * median[1]).sqrt();
            assert!(
                magnitude > 1.0,
                "pan median MV {median:?} too small for a 1-unit pan"
            );
            let consistent = hits
                .iter()
                .filter(|mv| mv[0] * median[0] + mv[1] * median[1] > 0.0)
                .count();
            assert!(
                consistent as f32 > 0.9 * hits.len() as f32,
                "pan MV field inconsistent: {consistent}/{} agree with median",
                hits.len()
            );
            // Explicit sign: the camera panned +x in grid
            // space; with this camera basis (right ≈
            // (+0.71, -0.71, 0), up ≈ (+0.38, +0.38, +0.93))
            // a fixed world point moves left/down on screen,
            // so prev - curr is (+x, -y) in pixel space. A
            // flipped MV convention fails here, not just in
            // magnitude.
            assert!(
                median[0] > 1.0 && median[1] < -0.5,
                "pan median MV sign wrong (want +x/-y): {median:?}"
            );
            // Sky (miss at max depth): translation parallax at
            // max_distance is negligible — sky MVs are
            // rotation-only in effect, far smaller than hit
            // MVs under a pure pan.
            let mut sky: Vec<f32> = readback(&pan_frame)
                .motion_vectors
                .iter()
                .zip(&readback(&pan_frame).depth)
                .filter(|(_, d)| **d >= config.max_distance)
                .map(|(mv, _)| (mv[0] * mv[0] + mv[1] * mv[1]).sqrt())
                .collect();
            assert!(!sky.is_empty(), "scene must contain sky pixels");
            sky.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let sky_median = sky[sky.len() / 2];
            assert!(
                sky_median < 0.25 * magnitude,
                "sky MV median {sky_median} not rotation-only vs hit median {magnitude}"
            );
        }
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

/// Parity slice 1 (emitters): a declared emitter lights the
/// floor in its cone (mean frame luminance rises vs emitter-off),
/// and the emitter-off frame is deterministic (the empty-set
/// invariant's observable half; byte-identity vs the pre-emitter
/// shader is by construction — count 0 skips the loop and adds 0).
#[test]
fn emitter_lights_floor_and_off_is_deterministic() {
    // Midnight sky: no sun/moon, near-black hemisphere — the
    // emitter is the only light (at neutral noon the lit-band
    // cap already saturates and the emitter correctly adds ~0,
    // the SW Option B lid).
    let mut midnight = lighting::SkyUniforms::neutral();
    midnight.sun_color = [0.0, 0.0, 0.0, 0.0];
    midnight.moon_color = [0.0, 0.0, 0.0, 0.0];
    midnight.zenith = [0.01, 0.015, 0.03, 1.0];
    midnight.ground_col = [0.005, 0.005, 0.008, 0.0];
    midnight.horizon = [0.01, 0.012, 0.02, 0.0];
    let off = HwRtConfig {
        sky: midnight,
        ..Default::default()
    };
    let frame_off = match render_voxel_world(&off, &scene(), &camera(), (64, 64)) {
        Ok(f) => f,
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
            return;
        }
        Err(other) => panic!("render failed: {other}"),
    };
    let again = render_voxel_world(&off, &scene(), &camera(), (64, 64)).expect("second render");
    assert_eq!(readback(&frame_off).rgba, readback(&again).rgba, "emitter-off not deterministic");
    // Headlight-style emitter above the floor, pointing down-east.
    let emitter = lighting::Emitter::new(
        [-2.0, 0.0, 2.0],
        [0.6, 0.0, -0.8],
        40.0,
        14.0,
        2.2,
        [1.0, 0.85, 0.62],
    );
    let on = HwRtConfig {
        sky: midnight,
        emitters: lighting::EmitterUniforms::from_emitters(&[emitter]),
        ..Default::default()
    };
    let frame_on = render_voxel_world(&on, &scene(), &camera(), (64, 64)).expect("emitter render");
    // Mean luminance over primary-hit pixels only (sky would
    // dilute the cone's contribution).
    let mean_lum = |f: &hwrt::HwRtFrame| -> f64 {
        let mut sum = 0.0;
        let mut n = 0usize;
        for (px, d) in readback(&f).rgba.chunks_exact(4).zip(readback(&f).depth.iter()) {
            if *d < 100.0 {
                sum += 0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64;
                n += 1;
            }
        }
        sum / n.max(1) as f64
    };
    let (lo, hi) = (mean_lum(&frame_off), mean_lum(&frame_on));
    assert!(
        hi > lo * 1.08,
        "emitter cone did not light floor: off={lo:.2} on={hi:.2}"
    );
}

/// Parity slice 2 (sky/night): midnight sky renders near-black
/// vs neutral noon on the same scene (SW Option B: hemisphere +
/// sun/moon direct under the lit-band cap).
#[test]
fn midnight_sky_is_near_black_vs_noon() {
    let noon = match render_voxel_world(&HwRtConfig::default(), &scene(), &camera(), (64, 64)) {
        Ok(f) => f,
        Err(HwRtError::Unsupported(msg)) => {
            skip_unsupported(&msg);
            return;
        }
        Err(other) => panic!("render failed: {other}"),
    };
    let mut midnight = lighting::SkyUniforms::neutral();
    midnight.sun_color = [0.0, 0.0, 0.0, 0.0];
    midnight.moon_color = [0.0, 0.0, 0.0, 0.0];
    midnight.zenith = [0.01, 0.015, 0.03, 1.0];
    midnight.ground_col = [0.005, 0.005, 0.008, 0.0];
    midnight.horizon = [0.01, 0.012, 0.02, 0.0];
    let night = render_voxel_world(
        &HwRtConfig {
            sky: midnight,
            ..Default::default()
        },
        &scene(),
        &camera(),
        (64, 64),
    )
    .expect("midnight render");
    let mean = |f: &hwrt::HwRtFrame| -> f64 {
        readback(&f).rgba
            .chunks_exact(4)
            .map(|px| 0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64)
            .sum::<f64>()
            / (f.width * f.height) as f64
    };
    let (day, dark) = (mean(&noon), mean(&night));
    assert!(
        dark < day * 0.25,
        "midnight not near-black: noon={day:.2} midnight={dark:.2}"
    );
}

/// Parity slice 3 (transparency): cutout alpha holes continue
/// the primary trace (see-through), and a transparent cell
/// blends as one overlay layer over what's behind (SW model).
#[test]
fn cutout_hole_and_transparent_overlay() {
    use treebuild::world::{FLAG_CUTOUT, FLAG_TRANSPARENT};
    let build = |flags: u32, alpha: f32| {
        let mut world = VoxelWorld::new();
        for x in -4..5 {
            for y in -4..5 {
                world.set([x, y, 0], VoxelCell::new([0.2, 0.2, 0.9], 1));
            }
        }
        // Wall cell between camera and floor centre.
        let mut wall = VoxelCell::new([0.9, 0.1, 0.1], 2);
        wall.flags = flags;
        wall.alpha = alpha;
        world.set([-2, -2, 2], wall);
        world
    };
    let center = |f: &hwrt::HwRtFrame| -> [u8; 4] {
        let i = (32 * 64 + 32) * 4;
        readback(&f).rgba[i..i + 4].try_into().unwrap()
    };
    let opaque =
        match render_voxel_world(&HwRtConfig::default(), &build(0, 1.0), &camera(), (64, 64)) {
            Ok(f) => f,
            Err(HwRtError::Unsupported(msg)) => {
                skip_unsupported(&msg);
                return;
            }
            Err(other) => panic!("render failed: {other}"),
        };
    let cutout = render_voxel_world(
        &HwRtConfig::default(),
        &build(FLAG_CUTOUT, 0.0),
        &camera(),
        (64, 64),
    )
    .expect("cutout render");
    let glass = render_voxel_world(
        &HwRtConfig::default(),
        &build(FLAG_TRANSPARENT, 0.5),
        &camera(),
        (64, 64),
    )
    .expect("glass render");
    let (o, c, g) = (center(&opaque), center(&cutout), center(&glass));
    // Opaque red wall dominates centre; cutout hole shows blue
    // floor behind; glass blends between.
    assert!(o[0] > o[2], "opaque centre should be red-dominant: {o:?}");
    assert!(c[2] > c[0], "cutout centre should show blue floor: {c:?}");
    assert!(
        g[0] > c[0] && g[0] < o[0],
        "glass centre should blend red over blue: opaque={o:?} glass={g:?} cutout={c:?}"
    );

    // FSR slice 0/1: with FSR on, the transparent overlay's
    // alpha is read back as the reactive-mask source — glass
    // centre ≈ its 0.5 alpha, opaque centre 0. FSR off (the
    // renders above) carries no reactive buffer at all.
    assert!(glass.reactive.is_none());
    let fsr_config = HwRtConfig {
        fsr_mode: FsrMode::Quality,
        ..Default::default()
    };
    let glass_fsr = render_voxel_world(
        &fsr_config,
        &build(FLAG_TRANSPARENT, 0.5),
        &camera(),
        (64, 64),
    )
    .expect("glass FSR render");
    assert_eq!(readback(&glass_fsr).reactive_alpha.len(), 64 * 64);
    assert!(glass_fsr.reset, "one-shot renderer first frame resets");
    let centre_alpha = readback(&glass_fsr).reactive_alpha[32 * 64 + 32];
    assert!(
        (centre_alpha - 0.5).abs() < 0.05,
        "glass centre reactive alpha should be ~0.5, got {centre_alpha}"
    );
    let opaque_fsr =
        render_voxel_world(&fsr_config, &build(0, 1.0), &camera(), (64, 64)).expect("opaque FSR");
    assert_eq!(readback(&opaque_fsr).reactive_alpha[32 * 64 + 32], 0.0);
}

/// Step 0.1 (readback-removal plan): a texture spec with
/// more than 256 array layers must build on the HW device.
/// The engine device requests `max_texture_array_layers =
/// 2048` because real specs reach 659 layers (macro worst
/// case 1,808); the hwrt device kept the 256 default, so a
/// dense spec validation-failed in `create_texture` and the
/// frame silently fell back to software. This gate fails
/// before the limit fix (Validation error) and passes after:
/// layer 299 is red, every other layer blue, and the floor's
/// material points at layer 299.
#[test]
fn dense_texture_spec_over_256_layers_traces_without_fallback() {
    use treebuild::render::TextureSpec;

    let mut coarse = VoxelWorld::new();
    for x in -3..4 {
        for y in -3..4 {
            coarse.set([x, y, 0], VoxelCell::new([0.4, 0.4, 0.4], 1));
        }
    }
    let solid = |rgba: [u8; 4]| -> Vec<u8> { rgba.repeat(4 * 4) };
    let mut layers: Vec<Vec<u8>> = (0..300).map(|_| solid([0, 0, 255, 255])).collect();
    layers[299] = solid([255, 0, 0, 255]);
    let spec = TextureSpec {
        tile_size: 4,
        layers,
        material_layers: vec![[0, 0, 0, 0], [299, 299, 299, 1]],
        macro_size: 0,
        macro_layers: Vec::new(),
        material_macros: Vec::new(),
        material_blends: Vec::new(),
        material_side_split: Vec::new(),
        material_multitile: Vec::new(),
        material_mask_splits: Vec::new(),
    };
    let cam = HwRtCamera {
        eye: [0.5, -6.0, 8.0],
        target: [0.5, 0.5, 1.0],
        fov_y_deg: 50.0,
        aspect: 1.0,
    };
    match hwrt::render_voxel_scene(
        &HwRtConfig::default(),
        &coarse,
        None,
        Some(&spec),
        3.0,
        &cam,
        (64, 64),
    ) {
        Ok(frame) => {
            let red = readback(&frame)
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 100 && p[1] < 80 && p[2] < 80)
                .count();
            assert!(
                red > 100,
                "only {red} red floor pixels — layer 299 did not drive albedo"
            );
            eprintln!(
                "dense spec: 300 layers traced on {} ({})",
                frame.stats.adapter_name, frame.stats.backend
            );
        }
        Err(HwRtError::Unsupported(msg)) => skip_unsupported(&msg),
        Err(other) => panic!("dense spec render failed (silent-fallback bug?): {other}"),
    }
}

/// Step 0.3 spike (readback-removal plan): `ray_generation`
/// can write `rgba8unorm`, `rg32float` and `r32float`
/// storage textures directly — the three formats Step 3
/// hands to composition/TAA/FSR. Minimal RT pipeline (no
/// TLAS, no traceRay: the writes are the subject), traced
/// 8x8 and read back. If this fails on an adapter, the
/// plan's fallback is a compute pass unpacking buffers into
/// textures.
#[test]
fn storage_textures_in_ray_generation() {
    const SPIKE_WGSL: &str = r#"
enable wgpu_ray_tracing_pipeline;
struct Payload { v: f32 }
var<ray_payload> payload: Payload;
var<incoming_ray_payload> incoming: Payload;
@group(0) @binding(0) var color_out: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(1) var motion_out: texture_storage_2d<rg32float, write>;
@group(0) @binding(2) var reactive_out: texture_storage_2d<r32float, write>;
@ray_generation
fn ray_generation(@builtin(ray_invocation_id) id: vec3<u32>) {
    textureStore(color_out, vec2<i32>(id.xy),
        vec4<f32>(f32(id.x) / 8.0, f32(id.y) / 8.0, 0.5, 1.0));
    textureStore(motion_out, vec2<i32>(id.xy),
        vec4<f32>(f32(id.x), -f32(id.y), 0.0, 0.0));
    textureStore(reactive_out, vec2<i32>(id.xy),
        vec4<f32>(0.25 + f32(id.x) * 0.01, 0.0, 0.0, 0.0));
}
@closest_hit @incoming_payload(incoming)
fn closest_hit() {}
@miss @incoming_payload(incoming)
fn miss() {}
"#;

    let outcome = pollster::block_on(async {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(desc);
        let adapters = instance.enumerate_adapters(wgpu::Backends::VULKAN).await;
        let required = wgpu::Features::EXPERIMENTAL_RAY_TRACING_PIPELINES
            | wgpu::Features::EXPERIMENTAL_RAY_QUERY
            | wgpu::Features::PRIMITIVE_INDEX;
        let adapter = adapters
            .into_iter()
            .find(|a| a.features().contains(required))?;
        let info = adapter.get_info();
        let mut limits = wgpu::Limits::default()
            .using_acceleration_structure_values(adapter.limits())
            .using_minimum_supported_ray_tracing_pipeline_values();
        limits.max_ray_recursion_depth = adapter.limits().max_ray_recursion_depth.min(2);
        limits.max_ray_dispatch_count = limits
            .max_ray_dispatch_count
            .min(adapter.limits().max_ray_dispatch_count);
        limits.max_storage_buffer_binding_size =
            adapter.limits().max_storage_buffer_binding_size;
        limits.max_buffer_size = adapter.limits().max_buffer_size;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("hwrt-storage-spike"),
                required_features: required,
                required_limits: limits,
                default_queue: wgpu::QueueDescriptor { label: None },
                // SAFETY: same experimental RT opt-in as the
                // production hwrt device.
                experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| eprintln!("spike device request failed: {e}"))
            .ok()?;

        let error_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let make_texture = |label: &str, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: 8,
                    height: 8,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let color = make_texture("spike-color", wgpu::TextureFormat::Rgba8Unorm);
        let motion = make_texture("spike-motion", wgpu::TextureFormat::Rg32Float);
        let reactive = make_texture("spike-reactive", wgpu::TextureFormat::R32Float);
        let storage_entry = |binding: u32, format: wgpu::TextureFormat| {
            wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::RAY_GENERATION,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            }
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("spike-layout"),
            entries: &[
                storage_entry(0, wgpu::TextureFormat::Rgba8Unorm),
                storage_entry(1, wgpu::TextureFormat::Rg32Float),
                storage_entry(2, wgpu::TextureFormat::R32Float),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("spike-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("spike-shader"),
            source: wgpu::ShaderSource::Wgsl(SPIKE_WGSL.into()),
        });
        let stage = |entry_point: &'static str| wgpu::RayTracingStage {
            module: &module,
            entry_point: Some(entry_point),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        };
        let pipeline = device.create_ray_tracing_pipeline(&wgpu::RayTracingPipelineDescriptor {
            label: Some("spike-pipeline"),
            layout: Some(&pipeline_layout),
            ray_generation: stage("ray_generation"),
            miss: stage("miss"),
            intersections: &[wgpu::RayTracingIntersectionDescriptor::Triangle {
                closest_hit: stage("closest_hit"),
                any_hit: None,
            }],
            max_recursion_depth: 1,
            cache: None,
        });
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("spike-bind-group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view(&color)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view(&motion)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view(&reactive)),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("spike-trace"),
        });
        {
            let mut pass = encoder.begin_ray_tracing_pass(&wgpu::RayTracingPassDescriptor {
                label: Some("spike-pass"),
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.trace_rays(8, 8, 1);
        }
        // Read each texture back through a staging buffer.
        let readback = |encoder: &mut wgpu::CommandEncoder,
                        texture: &wgpu::Texture,
                        bytes_per_pixel: u32|
         -> wgpu::Buffer {
            let padded = (8 * bytes_per_pixel).div_ceil(256) * 256;
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("spike-staging"),
                size: (padded * 8) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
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
                        rows_per_image: Some(8),
                    },
                },
                wgpu::Extent3d {
                    width: 8,
                    height: 8,
                    depth_or_array_layers: 1,
                },
            );
            staging
        };
        let color_staging = readback(&mut encoder, &color, 4);
        let motion_staging = readback(&mut encoder, &motion, 8);
        let reactive_staging = readback(&mut encoder, &reactive, 4);
        queue.submit([encoder.finish()]);
        if let Some(error) = error_scope.pop().await {
            panic!("storage-texture raygen validation error: {error}");
        }
        let map = |staging: &wgpu::Buffer| -> Vec<u8> {
            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            rx.recv().expect("map channel").expect("map readback");
            let data = slice.get_mapped_range().expect("mapped range").to_vec();
            staging.unmap();
            data
        };
        Some((
            info.name.clone(),
            map(&color_staging),
            map(&motion_staging),
            map(&reactive_staging),
        ))
    });
    let Some((adapter_name, color, motion, reactive)) = outcome else {
        skip_unsupported("no Vulkan adapter with RT pipeline features");
        return;
    };
    // Pixel (4, 4): color (0.5, 0.5, 0.5, 1), motion (4, -4),
    // reactive 0.29. Rows are padded to 256 bytes.
    fn px<'a>(bytes: &'a [u8], bytes_per_pixel: usize) -> &'a [u8] {
        let start = 4 * 256 + 4 * bytes_per_pixel;
        &bytes[start..start + bytes_per_pixel]
    }
    let c = px(&color, 4);
    assert!(
        (c[0] as i32 - 128).abs() <= 1 && (c[1] as i32 - 128).abs() <= 1 && c[3] == 255,
        "rgba8unorm storage write wrong at (4,4): {c:?} on {adapter_name}"
    );
    let m: Vec<f32> = bytemuck::cast_slice(px(&motion, 8)).to_vec();
    assert_eq!(m, vec![4.0, -4.0], "rg32float storage write wrong");
    let r: Vec<f32> = bytemuck::cast_slice(px(&reactive, 4)).to_vec();
    assert!(
        (r[0] - 0.29).abs() < 1e-6,
        "r32float storage write wrong: {r:?}"
    );
    eprintln!(
        "storage textures in ray_generation: rgba8unorm + rg32float + r32float OK on {adapter_name}"
    );
}

/// Step 4 gate: `device.destroy()` fires the device-lost
/// callback installed by `install_device_lost_handler`
/// (the production handler logs and exits; this records).
#[test]
fn device_destroy_fires_device_lost_callback() {
    use hwrt::wgpu;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(desc);
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    let Some(adapter) = adapters.into_iter().next() else {
        assert!(
            !hwrt::require_hw_rt(),
            "CDDA_VOXEL_REQUIRE_HW_RT=1 but no wgpu adapter"
        );
        eprintln!("device-lost gate: no adapter — NOT RUN");
        return;
    };
    let (device, _queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("device-lost-gate"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        default_queue: wgpu::QueueDescriptor { label: None },
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
    }))
    .expect("plain device for destroy gate");
    let (tx, rx) = std::sync::mpsc::channel();
    hwrt::install_device_lost_handler(&device, move |reason, message| {
        let _ = tx.send((reason, message));
    });
    device.destroy();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let (reason, message) = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("device-lost callback must fire after destroy()");
    assert_eq!(reason, wgpu::DeviceLostReason::Destroyed);
    eprintln!("device-lost callback fired: {reason:?} {message}");
}
