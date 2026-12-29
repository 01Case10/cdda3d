//! HDR output gates (plan 2026-12-28, phases 2-4):
//!
//! - Parity: the HDR frame, encoded to 8-bit sRGB, matches
//!   the SDR frame within +/-1 per channel wherever the HDR
//!   value is at or below reference white (non-emissive
//!   content), in raster, software RT and hardware RT.
//! - Highlights: an effects scene (fire fields/post) holds
//!   float values above 1.0 in all three renderers.
//! - TAA/FSR requested in HDR are forced off and flagged.
//!
//! GPU tests serialize on a lock and skip LOUDLY when no
//! adapter exists; a skip is not a pass. HW RT: the frame
//! stats must prove the hardware pipeline ran
//! (`hw_rt_ran`), or the test reports UNVERIFIED (and fails
//! under CDDA_VOXEL_REQUIRE_HW_RT=1).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use engine::capture::{CaptureArgs, RendererKind};
use engine::frame;

static GPU_LOCK: Mutex<()> = Mutex::new(());
const SIZE: (u32, u32) = (320, 180);

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    hw_context: Option<std::sync::Arc<hwrt::HwContext>>,
    adapter_name: String,
}

fn gpu() -> Option<Gpu> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(desc);
    let gpu = engine::gpu::create_device(&instance, None, "hdr-gate-device")?;
    let adapter_name = gpu.adapter.get_info().name;
    Some(Gpu {
        device: gpu.device,
        queue: gpu.queue,
        hw_context: gpu.hw_context,
        adapter_name,
    })
}

fn ultica_dir() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ultica_run1");
    dir.join("materials.json").exists().then_some(dir)
}

fn base_args(gpu: &Gpu, renderer: RendererKind, hdr: bool) -> CaptureArgs {
    CaptureArgs {
        renderer,
        size: SIZE,
        textures: ultica_dir(),
        scene_format: if hdr {
            engine::hdr::HDR_FORMAT
        } else {
            engine::hdr::SDR_FORMAT
        },
        hw_context: gpu.hw_context.clone(),
        ..CaptureArgs::default()
    }
}

/// Render SDR bytes + HDR floats for one scene; returns
/// (sdr pixels, hdr pixels, hdr stats).
fn render_pair(
    gpu: &Gpu,
    renderer: RendererKind,
    tweak: impl Fn(&mut CaptureArgs),
) -> (Vec<[u8; 4]>, Vec<[f32; 4]>, frame::FrameStats) {
    let mut sdr_args = base_args(gpu, renderer, false);
    tweak(&mut sdr_args);
    let sdr = frame::render_frame(&gpu.device, &gpu.queue, &sdr_args).expect("sdr frame");
    assert_eq!(sdr.format, engine::hdr::SDR_FORMAT);
    let (img, _) =
        frame::readback_rgba(&gpu.device, &gpu.queue, &sdr.texture, sdr.size).expect("sdr readback");
    let sdr_px: Vec<[u8; 4]> = img.pixels().map(|p| p.0).collect();

    let mut hdr_args = base_args(gpu, renderer, true);
    tweak(&mut hdr_args);
    let hdr = frame::render_frame(&gpu.device, &gpu.queue, &hdr_args).expect("hdr frame");
    assert_eq!(hdr.format, engine::hdr::HDR_FORMAT);
    let hdr_px =
        frame::readback_rgba_f32(&gpu.device, &gpu.queue, &hdr.texture, hdr.size)
            .expect("hdr readback");
    (sdr_px, hdr_px, hdr.stats)
}

fn parity_report(sdr: &[[u8; 4]], hdr: &[[f32; 4]]) -> (usize, usize, u32, f32) {
    // (pixels at/below white, of those within +/-1, worst
    // channel diff at/below white, hdr max rgb)
    let mut below = 0usize;
    let mut within = 0usize;
    let mut worst = 0u32;
    let mut max_rgb = 0.0f32;
    for (s, h) in sdr.iter().zip(hdr.iter()) {
        max_rgb = max_rgb.max(h[0]).max(h[1]).max(h[2]);
        if h[0] <= 1.0 && h[1] <= 1.0 && h[2] <= 1.0 {
            below += 1;
            let mut ok = true;
            for c in 0..3 {
                let enc = engine::hdr::encode_u8(h[c]) as i32;
                let diff = (enc - s[c] as i32).unsigned_abs();
                worst = worst.max(diff);
                if diff > 1 {
                    ok = false;
                }
            }
            if ok {
                within += 1;
            }
        }
    }
    (below, within, worst, max_rgb)
}

fn assert_parity(name: &str, sdr: &[[u8; 4]], hdr: &[[f32; 4]]) -> f32 {
    let (below, within, worst, max_rgb) = parity_report(sdr, hdr);
    println!(
        "hdr parity {name}: {below}/{} px at/below white, {within} within +/-1, \
         worst diff {worst}, hdr max_rgb {max_rgb:.3}",
        sdr.len()
    );
    assert!(below > 0, "{name}: no below-white pixels");
    let frac = within as f64 / below as f64;
    assert!(
        frac >= 0.999,
        "{name}: only {frac:.4} of below-white pixels within +/-1 (worst {worst})"
    );
    max_rgb
}

#[test]
fn hdr_parity_raster_and_sw_rt() {
    let _lock = gpu_lock();
    let Some(gpu) = gpu() else {
        eprintln!("hdr_gate: NOT RUN — no wgpu adapter (not a pass)");
        return;
    };
    println!("hdr_gate adapter: {}", gpu.adapter_name);
    // Software RT for the RT half (HW has its own test).
    std::env::set_var("CDDA_VOXEL_HW_RT", "0");
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let (sdr, hdr, _stats) = render_pair(&gpu, renderer, |_| {});
        assert_parity(renderer.name(), &sdr, &hdr);
    }
    std::env::remove_var("CDDA_VOXEL_HW_RT");
}

#[test]
fn hdr_parity_hw_rt() {
    let _lock = gpu_lock();
    let Some(gpu) = gpu() else {
        eprintln!("hdr_gate: NOT RUN — no wgpu adapter (not a pass)");
        return;
    };
    println!("hdr_gate adapter: {}", gpu.adapter_name);
    std::env::set_var("CDDA_VOXEL_HW_RT", "1");
    let (sdr, hdr, stats) = render_pair(&gpu, RendererKind::Rt, |_| {});
    std::env::remove_var("CDDA_VOXEL_HW_RT");
    if !stats.hw_rt_ran {
        let msg = "hdr HW RT: UNVERIFIED — hardware pipeline did not run \
                   (software fallback) on this adapter";
        eprintln!("{msg}");
        println!("{msg}");
        assert!(
            std::env::var("CDDA_VOXEL_REQUIRE_HW_RT").ok().as_deref() != Some("1"),
            "{msg} (REQUIRE_HW_RT=1)"
        );
        return;
    }
    assert_parity("hw-rt", &sdr, &hdr);
}

#[test]
fn hdr_highlights_exceed_white_all_renderers() {
    let _lock = gpu_lock();
    let Some(gpu) = gpu() else {
        eprintln!("hdr_gate: NOT RUN — no wgpu adapter (not a pass)");
        return;
    };
    println!("hdr_gate adapter: {}", gpu.adapter_name);
    let effects = |args: &mut CaptureArgs| {
        args.effects_defs = Some(fx::effect::demo_defs());
        args.cutaway_z = 0;
    };
    std::env::set_var("CDDA_VOXEL_HW_RT", "0");
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let (_sdr, hdr, _stats) = render_pair(&gpu, renderer, effects);
        let max_rgb = hdr
            .iter()
            .map(|p| p[0].max(p[1]).max(p[2]))
            .fold(0.0f32, f32::max);
        let over = hdr.iter().filter(|p| p[0] > 1.0 || p[1] > 1.0 || p[2] > 1.0).count();
        println!(
            "hdr highlights {}: max_rgb {max_rgb:.3}, {over} px over white",
            renderer.name()
        );
        assert!(
            max_rgb > 1.0,
            "{}: no highlight above reference white (max {max_rgb})",
            renderer.name()
        );
    }
    std::env::set_var("CDDA_VOXEL_HW_RT", "1");
    let (_sdr, hdr, stats) = render_pair(&gpu, RendererKind::Rt, effects);
    std::env::remove_var("CDDA_VOXEL_HW_RT");
    if !stats.hw_rt_ran {
        let msg = "hdr highlights HW RT: UNVERIFIED — hardware pipeline did not run";
        eprintln!("{msg}");
        println!("{msg}");
        assert!(
            std::env::var("CDDA_VOXEL_REQUIRE_HW_RT").ok().as_deref() != Some("1"),
            "{msg} (REQUIRE_HW_RT=1)"
        );
        return;
    }
    let max_rgb = hdr
        .iter()
        .map(|p| p[0].max(p[1]).max(p[2]))
        .fold(0.0f32, f32::max);
    println!("hdr highlights hw-rt: max_rgb {max_rgb:.3}");
    assert!(max_rgb > 1.0, "hw-rt: no highlight above white (max {max_rgb})");
}

#[test]
fn hdr_forces_taa_and_fsr_off() {
    let _lock = gpu_lock();
    let Some(gpu) = gpu() else {
        eprintln!("hdr_gate: NOT RUN — no wgpu adapter (not a pass)");
        return;
    };
    let mut args = base_args(&gpu, RendererKind::Raster, true);
    args.aa_mode = engine::video::AaMode::Taa;
    args.fsr_mode = hwrt::FsrMode::Quality;
    let outcome = frame::render_frame(&gpu.device, &gpu.queue, &args).expect("hdr frame");
    assert!(outcome.stats.hdr_taa_forced_off, "TAA not flagged forced off");
    assert!(outcome.stats.hdr_fsr_forced_off, "FSR not flagged forced off");
    assert_eq!(outcome.format, engine::hdr::HDR_FORMAT);
}

#[test]
fn hdr_test_pattern_values_and_roll_off() {
    let _lock = gpu_lock();
    let Some(gpu) = gpu() else {
        eprintln!("hdr_gate: NOT RUN — no wgpu adapter (not a pass)");
        return;
    };
    // Raw pattern: patch centres read back exact values.
    let mut args = base_args(&gpu, RendererKind::Raster, true);
    args.hdr_test_pattern = true;
    let outcome = frame::render_frame(&gpu.device, &gpu.queue, &args).expect("pattern frame");
    let px = frame::readback_rgba_f32(&gpu.device, &gpu.queue, &outcome.texture, outcome.size)
        .expect("pattern readback");
    let (w, h) = outcome.size;
    for (i, want) in engine::hdr::TEST_PATTERN_VALUES.iter().enumerate() {
        let x = ((i as f32 + 0.5) / 5.0 * w as f32) as u32;
        let got = px[(h / 2 * w + x) as usize][0];
        println!("pattern patch {i}: want {want}, got {got:.4}");
        assert!((got - want).abs() < 0.01, "patch {i}: want {want}, got {got}");
    }
    // Through the output pass at headroom 4: identity to
    // white, 8 rolls off below 4, monotonic.
    args.hdr_headroom = 4.0;
    let outcome = frame::render_frame(&gpu.device, &gpu.queue, &args).expect("pattern+output");
    let px = frame::readback_rgba_f32(&gpu.device, &gpu.queue, &outcome.texture, outcome.size)
        .expect("readback");
    let mut prev = 0.0f32;
    for (i, want) in engine::hdr::TEST_PATTERN_VALUES.iter().enumerate() {
        let x = ((i as f32 + 0.5) / 5.0 * w as f32) as u32;
        let got = px[(h / 2 * w + x) as usize][0];
        let expect = engine::hdr::roll_off([*want, *want, *want], 4.0)[0];
        println!("pattern+output h=4 patch {i}: want {expect:.4}, got {got:.4}");
        assert!((got - expect).abs() < 0.02, "patch {i}");
        assert!(got >= prev && got <= 4.0);
        prev = got;
    }
}
