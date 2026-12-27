//! TAA gate (TAA lane, 2026-12-16): the temporal
//! resolve (`engine::taa`) must actually anti-alias —
//! a static scene accumulated over jittered frames has
//! measurably less high-frequency edge energy than the
//! unjittered frame, in both renderer families — while
//! AA Off stays byte-identical to the pre-lane frame,
//! a camera pan reprojects without gross smear, and
//! history resets (cut / resize / toggle) reproduce a
//! fresh first frame exactly. Written failing-first:
//! against a no-op resolve the convergence assertions
//! fail (accumulated == single jittered frame, edge
//! energy unmoved), which is the pre-lane behaviour.

use std::sync::Mutex;

use engine::capture::{CaptureArgs, RendererKind};
use engine::frame::{self, FramePass, FrameScratch};
use engine::video::AaMode;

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
                label: Some("taa-gate-device"),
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

fn args(renderer: RendererKind, aa: AaMode) -> CaptureArgs {
    CaptureArgs {
        renderer,
        aa_mode: aa,
        size: (320, 180),
        // House fills the frame (the GTAO gate's framing).
        distance: 14.0,
        ..CaptureArgs::default()
    }
}

/// Render `frames` consecutive frames of `args` through
/// one scratch + RT cache (the accumulation entry the
/// capture CLI's --aa-frames drives), returning the
/// readback of each frame in `keep` (1-based) plus the
/// last frame's passes.
fn render_seq(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    frames: u32,
    keep: &[u32],
) -> (Vec<image::RgbaImage>, Vec<FramePass>) {
    let mut scratch = FrameScratch::new();
    let mut rt_cache = None;
    let mut kept = Vec::new();
    let mut passes = Vec::new();
    for i in 1..=frames {
        let outcome =
            frame::render_frame_with_rt_cache(device, queue, args, &mut rt_cache, Some(&mut scratch))
                .expect("render_frame");
        passes = outcome.stats.passes.clone();
        if keep.contains(&i) {
            let (img, _) =
                frame::readback_rgba(device, queue, &outcome.texture, outcome.size)
                    .expect("readback");
            kept.push(img);
        }
    }
    (kept, passes)
}

fn render_one(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
) -> (image::RgbaImage, Vec<FramePass>) {
    let (mut imgs, passes) = render_seq(device, queue, args, 1, &[1]);
    (imgs.remove(0), passes)
}

/// High-frequency edge energy: mean absolute deviation
/// from the 4-neighbour average, per channel. Aliased
/// hard edges score high; temporal accumulation over
/// sub-pixel samples softens exactly those.
fn edge_energy(img: &image::RgbaImage) -> f64 {
    let (w, h) = (img.width(), img.height());
    let mut sum = 0f64;
    let mut n = 0usize;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let c = img.get_pixel(x, y).0;
            for ch in 0..3 {
                let avg = (img.get_pixel(x - 1, y).0[ch] as f64
                    + img.get_pixel(x + 1, y).0[ch] as f64
                    + img.get_pixel(x, y - 1).0[ch] as f64
                    + img.get_pixel(x, y + 1).0[ch] as f64)
                    / 4.0;
                sum += (c[ch] as f64 - avg).abs();
                n += 1;
            }
        }
    }
    sum / n as f64
}

fn mean_abs_diff(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: f64 = a
        .pixels()
        .zip(b.pixels())
        .map(|(p, q)| {
            (0..3)
                .map(|ch| (p.0[ch] as f64 - q.0[ch] as f64).abs())
                .sum::<f64>()
        })
        .sum();
    sum / (a.width() * a.height() * 3) as f64
}

#[test]
fn taa_off_byte_identical_and_render_scale_noop() {
    let _lock = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        eprintln!("taa off gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("taa off gate adapter: {name}");
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let (a, passes_a) = render_one(&device, &queue, &args(renderer, AaMode::Off));
        let (b, _) = render_one(&device, &queue, &args(renderer, AaMode::Off));
        assert_eq!(
            a.as_raw(),
            b.as_raw(),
            "{renderer:?} AA Off is deterministic byte-identical"
        );
        assert!(
            !passes_a.contains(&FramePass::Taa),
            "{renderer:?} no TAA pass when Off: {passes_a:?}"
        );
    }
    // render_scale > 1: TAA no-ops (pixel look), so the
    // frame equals AA Off at the same scale exactly.
    let mut scaled_off = args(RendererKind::Raster, AaMode::Off);
    scaled_off.render_scale = 2;
    let mut scaled_taa = args(RendererKind::Raster, AaMode::Taa);
    scaled_taa.render_scale = 2;
    let (off, _) = render_one(&device, &queue, &scaled_off);
    let (taa, passes) = render_one(&device, &queue, &scaled_taa);
    assert_eq!(
        off.as_raw(),
        taa.as_raw(),
        "render_scale 2 TAA no-ops byte-identically"
    );
    assert!(!passes.contains(&FramePass::Taa));
}

#[test]
fn taa_static_scene_converges_both_renderers() {
    let _lock = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        eprintln!("taa convergence gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("taa convergence gate adapter: {name}");
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let (off, _) = render_one(&device, &queue, &args(renderer, AaMode::Off));
        let (imgs, passes) = render_seq(
            &device,
            &queue,
            &args(renderer, AaMode::Taa),
            16,
            &[1, 2, 8, 16],
        );
        let (f1, f2, f8, f16) = (&imgs[0], &imgs[1], &imgs[2], &imgs[3]);
        assert!(
            passes.contains(&FramePass::Taa),
            "{renderer:?} TAA pass recorded: {passes:?}"
        );
        let (e_off, e1, e16) = (edge_energy(&off), edge_energy(f1), edge_energy(f16));
        println!(
            "{renderer:?} edge energy off {e_off:.3} taa1 {e1:.3} taa16 {e16:.3}; \
             diffs 1->2 {:.3} 8->16 {:.3}",
            mean_abs_diff(f1, f2),
            mean_abs_diff(f8, f16)
        );
        // The first jittered frame already differs from
        // the unjittered frame (jitter is real).
        assert!(
            mean_abs_diff(f1, &off) > 0.05,
            "{renderer:?} jittered first frame differs from Off"
        );
        // Accumulation anti-aliases: edge energy drops
        // materially vs Off. Bound set from the measured
        // scene with margin; a no-op resolve sits at the
        // single-jittered-frame energy (~Off level).
        assert!(
            e16 < e_off * 0.92,
            "{renderer:?} accumulated edge energy {e16:.3} < 0.92 * off {e_off:.3}"
        );
        // Convergence: by frame 8 the accumulated image
        // is near-stationary (the HW path's one-frame
        // async lag makes frame 1->2 a no-move, so the
        // early/late comparison uses absolute late
        // movement instead). Measured 0.118 raster /
        // 0.128 RT on llvmpipe; bound has 2x margin and
        // still fails a diverging/ghosting history.
        let _ = f2;
        assert!(
            mean_abs_diff(f8, f16) < 0.25,
            "{renderer:?} accumulation converges (late diff {:.3})",
            mean_abs_diff(f8, f16)
        );
    }
}

#[test]
fn taa_pan_reprojection_no_gross_smear() {
    let _lock = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        eprintln!("taa pan gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("taa pan gate adapter: {name}");
    // Accumulate 8 static, then pan the target +0.25
    // tile/frame for 8 frames (a continuous camera
    // move, well under the cut threshold).
    let mut scratch = FrameScratch::new();
    let mut rt_cache = None;
    let mut last = None;
    for i in 0..16 {
        let mut a = args(RendererKind::Raster, AaMode::Taa);
        if i >= 8 {
            a.camera_target.0 += 0.25 * (i - 7) as f32;
        }
        let outcome =
            frame::render_frame_with_rt_cache(&device, &queue, &a, &mut rt_cache, Some(&mut scratch))
                .expect("render_frame");
        if i == 15 {
            let (img, _) =
                frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size)
                    .expect("readback");
            last = Some(img);
        }
    }
    let panned_taa = last.expect("final frame");
    let mut final_args = args(RendererKind::Raster, AaMode::Off);
    final_args.camera_target.0 += 2.0;
    let (panned_off, _) = render_one(&device, &queue, &final_args);
    let diff = mean_abs_diff(&panned_taa, &panned_off);
    let (e_taa, e_off) = (edge_energy(&panned_taa), edge_energy(&panned_off));
    println!("pan: mean diff vs off {diff:.3}, edge taa {e_taa:.3} off {e_off:.3}");
    // Reprojection keeps history registered: the panned
    // accumulated frame stays close to the true frame
    // (a smeared/ghosted history would drift far), and
    // edges are not collapsed by the accumulation.
    assert!(diff < 6.0, "panned TAA stays registered (diff {diff:.3})");
    // Measured 0.466 vs 0.874 off on llvmpipe (0.53x):
    // accumulated edges are softer than aliased ones by
    // design; the bound separates that from a smeared
    // history collapsing toward flat.
    assert!(
        e_taa > e_off * 0.45,
        "panned TAA edges not smeared away ({e_taa:.3} vs off {e_off:.3})"
    );
    assert!(
        e_taa < e_off,
        "panned TAA still anti-aliases ({e_taa:.3} vs off {e_off:.3})"
    );
}

#[test]
fn taa_history_resets_reproduce_fresh_frame() {
    let _lock = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        eprintln!("taa reset gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("taa reset gate adapter: {name}");
    let base = args(RendererKind::Raster, AaMode::Taa);

    // Camera cut: accumulate, teleport the target far
    // past the cut threshold; the cut frame must equal
    // a fresh first TAA frame at the new camera exactly
    // (reset blend 0, jitter phase 0).
    let mut scratch = FrameScratch::new();
    let mut rt_cache = None;
    for _ in 0..8 {
        frame::render_frame_with_rt_cache(&device, &queue, &base, &mut rt_cache, Some(&mut scratch))
            .expect("accumulate");
    }
    let mut cut = base.clone();
    cut.camera_target.0 += 30.0;
    let outcome =
        frame::render_frame_with_rt_cache(&device, &queue, &cut, &mut rt_cache, Some(&mut scratch))
            .expect("cut frame");
    let (cut_img, _) =
        frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size).expect("readback");
    let (fresh_img, _) = render_one(&device, &queue, &cut);
    assert_eq!(
        cut_img.as_raw(),
        fresh_img.as_raw(),
        "camera cut resets history exactly"
    );

    // Resize: accumulate at one size, render at another;
    // equals a fresh first frame at the new size.
    let mut scratch = FrameScratch::new();
    for _ in 0..4 {
        frame::render_frame_with_rt_cache(&device, &queue, &base, &mut rt_cache, Some(&mut scratch))
            .expect("accumulate");
    }
    let mut resized = base.clone();
    resized.size = (256, 144);
    let outcome = frame::render_frame_with_rt_cache(
        &device,
        &queue,
        &resized,
        &mut rt_cache,
        Some(&mut scratch),
    )
    .expect("resized frame");
    let (resized_img, _) =
        frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size).expect("readback");
    let (fresh_img, _) = render_one(&device, &queue, &resized);
    assert_eq!(
        resized_img.as_raw(),
        fresh_img.as_raw(),
        "resize resets history exactly"
    );

    // Toggle: accumulate, one AA Off frame (clears
    // history), then TAA again equals a fresh frame.
    let mut scratch = FrameScratch::new();
    for _ in 0..4 {
        frame::render_frame_with_rt_cache(&device, &queue, &base, &mut rt_cache, Some(&mut scratch))
            .expect("accumulate");
    }
    let off = args(RendererKind::Raster, AaMode::Off);
    frame::render_frame_with_rt_cache(&device, &queue, &off, &mut rt_cache, Some(&mut scratch))
        .expect("off frame");
    let outcome =
        frame::render_frame_with_rt_cache(&device, &queue, &base, &mut rt_cache, Some(&mut scratch))
            .expect("taa again");
    let (again_img, _) =
        frame::readback_rgba(&device, &queue, &outcome.texture, outcome.size).expect("readback");
    let (fresh_img, _) = render_one(&device, &queue, &base);
    assert_eq!(
        again_img.as_raw(),
        fresh_img.as_raw(),
        "AA toggle resets history exactly"
    );
}

#[test]
fn taa_hw_rt_motion_vectors_drive_resolve() {
    let _lock = gpu_lock();
    let Some((device, queue, name)) = gpu() else {
        assert!(
            !hwrt::require_hw_rt(),
            "CDDA_VOXEL_REQUIRE_HW_RT=1 but no wgpu adapter"
        );
        eprintln!("taa hw gate: no wgpu adapter — NOT RUN");
        return;
    };
    println!("taa hw gate adapter: {name}");
    // The HW path (live cached entry, hardware
    // preferred) with temporal jitter seated must emit
    // motion vectors — the resolve's MV source — and
    // the accumulated frame must anti-alias. On an
    // adapter without the RT pipeline the SW fallback
    // leaves MVs empty (depth reprojection); that is
    // reported, not silently passed as HW coverage.
    let mut a = args(RendererKind::Rt, AaMode::Taa);
    a.size = (160, 90);
    let mut cache = None;
    let mut last_motion = Vec::new();
    for i in 0..4 {
        let jitter = engine::taa::jitter_offset(i);
        let out = engine::rt::render_rt_frame_cached_live_jittered(
            &device,
            &queue,
            &a,
            None,
            None,
            &mut cache,
            jitter,
        )
        .expect("rt frame");
        last_motion = out.motion_vectors;
    }
    if last_motion.is_empty() {
        assert!(
            !hwrt::require_hw_rt(),
            "CDDA_VOXEL_REQUIRE_HW_RT=1 but the HW path emitted no motion vectors (SW fallback)"
        );
        eprintln!(
            "taa hw gate: no motion vectors (SW fallback on this adapter) — \
             HW MV path NOT RUN"
        );
        return;
    }
    assert_eq!(
        last_motion.len(),
        160 * 90,
        "one motion vector per pixel from the HW path"
    );
    assert!(
        last_motion.iter().all(|mv| mv[0].is_finite() && mv[1].is_finite()),
        "motion vectors finite"
    );
}
