//! Gates for the hardware RT pipeline crate.
//!
//! These run on machines that cannot execute RT pipelines (this
//! VM's llvmpipe included): the WGSL is validated through naga
//! 31's frontend, the default-on / opt-out contract is checked, and the
//! enabled path must either produce a sane frame (real RT
//! hardware) or fail gracefully with `Unsupported` — never panic
//! and never silently succeed with garbage.

use hwrt::shader::hw_rt_wgsl;
use hwrt::{
    probe_caps, probe_support, render_voxel_world, FsrMode, FsrSupport, HwRtCamera, HwRtConfig,
    HwRtError,
};
use treebuild::world::{VoxelCell, VoxelWorld};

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
    let module = naga::front::wgsl::parse_str(&hw_rt_wgsl())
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
        Err(HwRtError::Unsupported(_)) => {
            // No Vulkan adapter at all is a legitimate answer.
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
            assert_eq!(frame.rgba.len(), 64 * 64 * 4);
            assert_eq!(frame.depth.len(), 64 * 64);
            assert!(frame.stats.triangles > 0);
            assert!(frame.stats.faces * 2 == frame.stats.triangles);
            let hits = frame
                .depth
                .iter()
                .filter(|d| **d < config.max_distance)
                .count();
            assert!(hits > 64 * 64 / 4, "only {hits} primary hits");
            assert!(frame.depth.iter().all(|d| d.is_finite() && *d > 0.0));
            let again = render_voxel_world(&config, &scene(), &camera(), (64, 64))
                .expect("second render on supported hardware");
            assert_eq!(frame.rgba, again.rgba, "trace not deterministic");
            assert_eq!(frame.depth, again.depth, "depth not deterministic");
        }
        Err(HwRtError::Unsupported(msg)) => {
            // Expected on llvmpipe / non-RT adapters. The message
            // must name what is missing for the fallback log.
            assert!(!msg.is_empty());
            eprintln!("hwrt unsupported here (expected off RT hardware): {msg}");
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
                frame.rgba[i..i + 4].try_into().unwrap()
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
            let red_floor = frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 100 && p[1] < 80 && p[2] < 80)
                .count();
            assert!(red_floor > 100, "only {red_floor} red floor pixels");
        }
        Err(HwRtError::Unsupported(msg)) => {
            eprintln!("hwrt unsupported here (expected off RT hardware): {msg}");
        }
        Err(other) => panic!("textured scene render failed unexpectedly: {other}"),
    }
}

#[test]
fn persistent_renderer_reuses_scene_across_frames_and_resize() {
    let config = HwRtConfig::default();
    match hwrt::renderer_for_scene(&scene(), None, None, 3.0) {
        Ok(mut renderer) => {
            let first = renderer
                .render(&config, &camera(), (64, 64))
                .expect("first frame");
            let again = renderer
                .render(&config, &camera(), (64, 64))
                .expect("second frame");
            assert_eq!(first.rgba, again.rgba, "reuse frame not deterministic");
            assert_eq!(first.depth, again.depth);
            // Resize recreates only the output buffers.
            let resized = renderer
                .render(&config, &camera(), (32, 48))
                .expect("resized frame");
            assert_eq!(resized.rgba.len(), 32 * 48 * 4);
            assert_eq!(resized.depth.len(), 32 * 48);
            // Back to the original size still traces the scene.
            let back = renderer
                .render(&config, &camera(), (64, 64))
                .expect("frame after resize");
            assert_eq!(first.rgba, back.rgba);
        }
        Err(HwRtError::Unsupported(msg)) => {
            eprintln!("hwrt unsupported here (expected off RT hardware): {msg}");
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
            let center = &frame.rgba[i..i + 4];
            assert!(
                center[0] > 70 && center[0] < 200,
                "center pixel should be mip-averaged gray, got {center:?}"
            );
        }
        Err(HwRtError::Unsupported(msg)) => {
            eprintln!("hwrt unsupported here (expected off RT hardware): {msg}");
        }
        Err(other) => panic!("mip scene render failed unexpectedly: {other}"),
    }
}

#[test]
fn async_ring_returns_previous_frame_camera() {
    let config = HwRtConfig::default();
    match hwrt::renderer_for_scene(&scene(), None, None, 3.0) {
        Ok(mut renderer) => {
            let cam_a = camera();
            let mut cam_b = camera();
            cam_b.eye = [7.0, -7.0, 7.0];
            let first = renderer.render(&config, &cam_a, (64, 64)).expect("prime");
            assert_eq!(first.camera, cam_a);
            // Submitting B returns the primed duplicate of A.
            let second = renderer.render(&config, &cam_b, (64, 64)).expect("ring");
            assert_eq!(second.camera, cam_a, "ring should lag one frame");
            assert_eq!(second.rgba, first.rgba);
            // Next call collects B.
            let third = renderer
                .render(&config, &cam_b, (64, 64))
                .expect("catch up");
            assert_eq!(third.camera, cam_b);
            assert_ne!(third.rgba, first.rgba, "moved camera, same image?");
        }
        Err(HwRtError::Unsupported(msg)) => {
            eprintln!("hwrt unsupported here (expected off RT hardware): {msg}");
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
            eprintln!("no Vulkan adapter here (expected off GPU): {msg}");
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
    match hwrt::renderer_for_scene(&world, None, None, 3.0) {
        Ok(mut first) => {
            let frame = first.render(&config, &cam, (64, 64)).expect("first");
            let total = frame.stats.chunks_built + frame.stats.chunks_reused;
            assert!(total >= 3, "scene should span chunks, got {total}");
            // Rebuild over the unchanged scene: every chunk
            // BLAS comes from the content-hash cache.
            let mut second =
                hwrt::renderer_for_scene(&world, None, None, 3.0).expect("second renderer");
            let frame2 = second.render(&config, &cam, (64, 64)).expect("second");
            assert_eq!(frame2.stats.chunks_built, 0, "unchanged scene rebuilt BLAS");
            assert_eq!(frame2.stats.chunks_reused, total);
            assert_eq!(frame.rgba, frame2.rgba, "cached BLAS changed the image");
            assert_eq!(frame.depth, frame2.depth);
        }
        Err(HwRtError::Unsupported(msg)) => {
            eprintln!("hwrt unsupported here (expected off RT hardware): {msg}");
        }
        Err(other) => panic!("renderer build failed unexpectedly: {other}"),
    }
}

#[test]
fn fsr_motion_vectors_static_zero_and_pan_consistent() {
    let mut config = HwRtConfig::default();
    match hwrt::renderer_for_scene(&scene(), None, None, 3.0) {
        Ok(mut renderer) => {
            // FSR off (D1 default): no MV/reactive readback, no
            // jitter. First frame of the renderer: reset.
            let off = renderer
                .render(&config, &camera(), (64, 64))
                .expect("off frame");
            assert!(off.motion_vectors.is_empty());
            assert!(off.reactive_alpha.is_empty());
            assert_eq!(off.jitter, [0.0, 0.0]);
            assert_eq!(off.fsr_mode, FsrMode::Off);
            assert!(off.reset, "first frame must reset FSR history");

            config.fsr_mode = FsrMode::Quality;
            // Mode toggle: the returned frame is the ring's
            // prime duplicate (reset — same temporal sample as
            // the off frame, never a second history entry);
            // the next collect is the first Quality frame,
            // traced with no previous camera after the toggle
            // (reset); the third has prev == curr camera and a
            // valid history (no reset).
            let dup = renderer
                .render(&config, &camera(), (64, 64))
                .expect("prime duplicate");
            assert!(dup.reset, "ring prime duplicate must be marked reset");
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
            assert_eq!(static_frame.motion_vectors.len(), 64 * 64);
            assert_eq!(static_frame.reactive_alpha.len(), 64 * 64);
            assert_eq!(static_frame.fsr_mode, FsrMode::Quality);
            // Jitter-free MVs (slice 0): a static camera yields
            // MV ≈ 0 everywhere — hits and sky alike — NOT
            // MV ≈ jitter. The pre-fix shader fails this by up
            // to half a pixel.
            let max_static = static_frame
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
            let max_reactive = static_frame
                .reactive_alpha
                .iter()
                .fold(0.0f32, |a, b| a.max(*b));
            assert_eq!(max_reactive, 0.0, "opaque scene reactive alpha");

            // Pan the camera +x by one grid unit (eye and
            // target together): the collected pan frame's MVs
            // (prev = unpanned) form a consistent field.
            let mut panned = camera();
            panned.eye[0] += 1.0;
            panned.target[0] += 1.0;
            let _ = renderer.render(&config, &panned, (64, 64)).expect("pan 1");
            let pan_frame = renderer.render(&config, &panned, (64, 64)).expect("pan 2");
            assert_eq!(pan_frame.camera, panned);
            assert!(!pan_frame.reset, "pan keeps temporal history");
            // Median MV over hit pixels.
            let mut hits: Vec<[f32; 2]> = pan_frame
                .motion_vectors
                .iter()
                .zip(&pan_frame.depth)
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
            let mut sky: Vec<f32> = pan_frame
                .motion_vectors
                .iter()
                .zip(&pan_frame.depth)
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
            eprintln!("hwrt unsupported here (expected off RT hardware): {msg}");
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
            eprintln!("hwrt unsupported here: {msg}");
            return;
        }
        Err(other) => panic!("render failed: {other}"),
    };
    let again = render_voxel_world(&off, &scene(), &camera(), (64, 64)).expect("second render");
    assert_eq!(frame_off.rgba, again.rgba, "emitter-off not deterministic");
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
        for (px, d) in f.rgba.chunks_exact(4).zip(f.depth.iter()) {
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
            eprintln!("hwrt unsupported here: {msg}");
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
        f.rgba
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
        f.rgba[i..i + 4].try_into().unwrap()
    };
    let opaque =
        match render_voxel_world(&HwRtConfig::default(), &build(0, 1.0), &camera(), (64, 64)) {
            Ok(f) => f,
            Err(HwRtError::Unsupported(msg)) => {
                eprintln!("hwrt unsupported here: {msg}");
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
    assert!(glass.reactive_alpha.is_empty());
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
    assert_eq!(glass_fsr.reactive_alpha.len(), 64 * 64);
    assert!(glass_fsr.reset, "one-shot renderer first frame resets");
    let centre_alpha = glass_fsr.reactive_alpha[32 * 64 + 32];
    assert!(
        (centre_alpha - 0.5).abs() < 0.05,
        "glass centre reactive alpha should be ~0.5, got {centre_alpha}"
    );
    let opaque_fsr =
        render_voxel_world(&fsr_config, &build(0, 1.0), &camera(), (64, 64)).expect("opaque FSR");
    assert_eq!(opaque_fsr.reactive_alpha[32 * 64 + 32], 0.0);
}
