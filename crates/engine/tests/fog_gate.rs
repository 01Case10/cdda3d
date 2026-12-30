//! Volumetric fog gate (plan 2026-12-26 §8, slice 1;
//! D1 world grid). A/B region luminance, not pixel
//! goldens:
//! - beam brightens the pool (raster + SW RT);
//! - DARK never brightens;
//! - memorized / black (BLANK) regions byte-identical to
//!   fog-off; enclosed interior identical;
//! - sealed-room lamp adds nothing outdoors (CPU
//!   shadowcast occlusion);
//! - zoom invariance at fixed pitch/yaw;
//! - blended billboard fogged by its own depth, not the
//!   background depth (slice-1 in-shader march);
//! - fog-off byte-identical across two renders and no
//!   Fog pass recorded.
//!
//! GPU note: unlike the house vacuous-pass pattern, this
//! gate PANICS without an adapter — genuinely-run GPU
//! gates only (llvmpipe via VK_ICD_FILENAMES on this VM).

use engine::capture::{CaptureArgs, RendererKind};
use engine::fog::{FogMode, FogSettings};
use engine::frame::{readback_rgba, render_frame, EmitterScene, FramePass, SkyScene};

fn gpu() -> (
    wgpu::Device,
    wgpu::Queue,
    String,
    Option<std::sync::Arc<hwrt::HwContext>>,
) {
    // Shared-device branch: HW RT runs on the engine device
    // (RT features + experimental opt-in + HwContext), so the
    // gate creates its device through the same helper as the
    // live/capture paths instead of a plain device of its own.
    let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(instance_desc);
    let gpu = engine::gpu::create_device(&instance, None, "fog-gate-device")
        .expect("fog gate: no GPU adapter — NOT RUN is a failure, not a pass");
    let info = gpu.adapter.get_info();
    let name = format!("{} ({:?}, {:?})", info.name, info.device_type, info.backend);
    eprintln!("fog gate adapter: {name} rt_device={}", gpu.rt_device);
    // Slice-0 device-limit evidence: the limits the fog
    // pass relies on (3D storage texture, sampled 3D,
    // storage buffer, compute workgroups) vs the
    // adapter's actual limits.
    let lim = gpu.adapter.limits();
    eprintln!(
        "adapter limits: max_texture_dimension_3d={} max_storage_textures_per_shader_stage={} max_sampled_textures_per_shader_stage={} max_storage_buffers_per_shader_stage={} max_bindings_per_bind_group={} max_compute_workgroups_per_dimension={}",
        lim.max_texture_dimension_3d,
        lim.max_storage_textures_per_shader_stage,
        lim.max_sampled_textures_per_shader_stage,
        lim.max_storage_buffers_per_shader_stage,
        lim.max_bindings_per_bind_group,
        lim.max_compute_workgroups_per_dimension,
    );
    (gpu.device, gpu.queue, name, gpu.hw_context)
}

fn srgb_decode(c: u8) -> f64 {
    let v = c as f64 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn lum(px: [u8; 4]) -> f64 {
    0.2126 * srgb_decode(px[0]) + 0.7152 * srgb_decode(px[1]) + 0.0722 * srgb_decode(px[2])
}

/// Project a fog-space-ish point (tile x, tile y, height
/// blocks) to pixels under the args camera.
fn project(args: &CaptureArgs, tile: (f32, f32), height_blocks: f32) -> (i32, i32) {
    let mut camera = engine::camera::OrbitCamera::new(glam::Vec3::new(
        args.camera_target.0,
        1.0,
        -args.camera_target.1,
    ));
    camera.yaw_deg = args.yaw_deg;
    camera.pitch_deg = args.pitch_deg;
    camera.distance = args.distance;
    camera.clamp();
    let (w, h) = (args.size.0 as f32, args.size.1 as f32);
    let vp = camera.view_projection(w / h);
    let p = glam::Vec3::new(tile.0, height_blocks, -tile.1);
    let clip = vp * p.extend(1.0);
    assert!(clip.w > 0.0, "point behind camera");
    let ndc = clip.truncate() / clip.w;
    (
        ((ndc.x * 0.5 + 0.5) * w) as i32,
        ((1.0 - (ndc.y * 0.5 + 0.5)) * h) as i32,
    )
}

fn disc_lum(args: &CaptureArgs, img: &image::RgbaImage, tile: (i32, i32), radius: i32) -> f64 {
    let (cx, cy) = project(args, (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5), 1.0);
    let mut sum = 0.0;
    let mut n = 0usize;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let (x, y) = (cx + dx, cy + dy);
            if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
                continue;
            }
            sum += lum(img.get_pixel(x as u32, y as u32).0);
            n += 1;
        }
    }
    assert!(n >= 8, "tile {tile:?} disc too small");
    sum / n as f64
}

fn disc_bytes_equal(
    args: &CaptureArgs,
    a: &image::RgbaImage,
    b: &image::RgbaImage,
    tile: (i32, i32),
    radius: i32,
) -> bool {
    let (cx, cy) = project(args, (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5), 1.0);
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let (x, y) = (cx + dx, cy + dy);
            if x < 0 || y < 0 || x >= a.width() as i32 || y >= a.height() as i32 {
                continue;
            }
            if a.get_pixel(x as u32, y as u32) != b.get_pixel(x as u32, y as u32) {
                return false;
            }
        }
    }
    true
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    hw_context: &Option<std::sync::Arc<hwrt::HwContext>>,
    args: &CaptureArgs,
) -> (image::RgbaImage, engine::frame::FrameStats) {
    let mut args = args.clone();
    if args.hw_context.is_none() {
        args.hw_context = hw_context.clone();
    }
    let frame = render_frame(device, queue, &args).expect("frame");
    let (img, _) = readback_rgba(device, queue, &frame.texture, frame.size).expect("readback");
    (img, frame.stats)
}

/// Headlight-car scene, midnight fog sky, emitters on.
fn headlight_args(mode: FogMode, renderer: RendererKind) -> CaptureArgs {
    let scene = EmitterScene::headlight_car();
    let mut args = CaptureArgs {
        snapshot: "sample-scene".to_string(),
        camera_target: (11.0, 18.0),
        yaw_deg: 45.0,
        pitch_deg: 45.0,
        distance: 28.0,
        size: (480, 360),
        renderer,
        ao_mode: engine::video::AoMode::Base,
        ..CaptureArgs::default()
    };
    scene.seat_companions(&mut args);
    args.emitters = Some(scene);
    args.sky = Some(SkyScene::named("midnight-fog").expect("sky"));
    args.fog = FogSettings { mode, measure: true, ..FogSettings::default() };
    args
}

const POOL: &[(i32, i32)] = &[(7, 17), (8, 17), (7, 19), (8, 19), (14, 18), (15, 18)];

fn pool_lum(args: &CaptureArgs, img: &image::RgbaImage) -> f64 {
    POOL.iter().map(|&t| disc_lum(args, img, t, 3)).sum::<f64>() / POOL.len() as f64
}

#[test]
fn fog_beam_brightens_and_dark_never_brightens() {
    let (device, queue, _name, hw_context) = gpu();
    for renderer in [RendererKind::Raster, RendererKind::Rt] {
        let off_args = headlight_args(FogMode::Off, renderer);
        let (off, off_stats) = render(&device, &queue, &hw_context, &off_args);
        assert!(
            !off_stats.passes.contains(&FramePass::Fog),
            "fog-off must not record a Fog pass"
        );
        // Fog-off determinism (byte-identical control).
        let (off2, _) = render(&device, &queue, &hw_context, &off_args);
        assert_eq!(off.as_raw(), off2.as_raw(), "fog-off renders differ ({renderer:?})");
        let pool_off = pool_lum(&off_args, &off);
        let dark_off = disc_lum(&off_args, &off, (11, 18), 3);
        for mode in [FogMode::WorldGrid] {
            let args = headlight_args(mode, renderer);
            let (img, stats) = render(&device, &queue, &hw_context, &args);
            assert!(stats.passes.contains(&FramePass::Fog), "{mode:?} pass not recorded");
            let pool = pool_lum(&args, &img);
            let dark = disc_lum(&args, &img, (11, 18), 3);
            eprintln!(
                "{renderer:?} {mode:?}: pool {pool_off:.4} -> {pool:.4}, dark {dark_off:.4} -> {dark:.4}, fog_ms {:?}",
                stats.fog_ms
            );
            assert!(
                pool > pool_off + 0.01,
                "{renderer:?} {mode:?} beam did not brighten pool: {pool_off:.4} -> {pool:.4}"
            );
            assert!(
                dark <= dark_off + 0.002,
                "{renderer:?} {mode:?} DARK brightened: {dark_off:.4} -> {dark:.4}"
            );
        }
    }
}

#[test]
fn fog_memorized_and_black_identical() {
    let (device, queue, _name, hw_context) = gpu();
    // Headlight grid with a memorized and a BLANK tile
    // seated in open ground south-east of the house.
    let mut base = headlight_args(FogMode::Off, RendererKind::Raster);
    if let Some(lit) = &mut base.lighting {
        lit.grid.set(
            20,
            20,
            0,
            lighting::TileLight::new(proto::LitLevel::MEMORIZED, 128).outside(true),
        );
        lit.grid.set(21, 20, 0, lighting::TileLight::BLANK);
    }
    base.camera_target = (16.0, 18.0);
    let (off, _) = render(&device, &queue, &hw_context, &base);
    for mode in [FogMode::WorldGrid] {
        let mut args = base.clone();
        args.fog.mode = mode;
        let (img, _) = render(&device, &queue, &hw_context, &args);
        for tile in [(20, 20), (21, 20)] {
            assert!(
                disc_bytes_equal(&args, &off, &img, tile, 2),
                "{mode:?} tile {tile:?} (memorized/black) changed under fog"
            );
        }
        eprintln!("{mode:?}: memorized + black discs byte-identical");
    }
}

#[test]
fn fog_enclosed_surface_identical() {
    let (device, queue, _name, hw_context) = gpu();
    // Synthetic enclosed columns on open ground (the
    // fixture houses keep their roofs on from above, so
    // no interior floor is visible to sample; the mask
    // contract is what is gated): ground tiles marked
    // enclosed (outside=false) must be byte-identical
    // under fog while lit neighbours change.
    let mut base = headlight_args(FogMode::Off, RendererKind::Raster);
    if let Some(lit) = &mut base.lighting {
        for y in 19..=21 {
            for x in 17..=19 {
                lit.grid.set(
                    x,
                    y,
                    0,
                    lighting::TileLight::new(proto::LitLevel::LIT, 255).outside(false),
                );
            }
        }
    }
    base.camera_target = (16.0, 18.0);
    let (off, _) = render(&device, &queue, &hw_context, &base);
    for mode in [FogMode::WorldGrid] {
        let mut args = base.clone();
        args.fog.mode = mode;
        let (img, _) = render(&device, &queue, &hw_context, &args);
        assert!(
            disc_bytes_equal(&args, &off, &img, (18, 20), 2),
            "{mode:?} enclosed centre tile changed under fog"
        );
        let neighbour_off = disc_lum(&args, &off, (15, 20), 3);
        let neighbour = disc_lum(&args, &img, (15, 20), 3);
        eprintln!(
            "{mode:?}: enclosed discs identical, lit neighbour {neighbour_off:.4} -> {neighbour:.4}"
        );
        assert!(
            (neighbour - neighbour_off).abs() > 0.005,
            "{mode:?} fog not live at lit neighbour"
        );
    }
}

#[test]
fn fog_sealed_room_lamp_adds_nothing_outdoors() {
    let (device, queue, _name, hw_context) = gpu();
    // Sample house made sealed in the grid (interior
    // enclosed, perimeter occluding), strong lamp
    // inside. The fog-added delta outdoors (lamp vs
    // no-lamp, fog on) must not exceed the surface-only
    // delta (same pair, fog off) — i.e. the beam volume
    // adds nothing outside the walls (CPU shadowcast).
    let mut base = headlight_args(FogMode::Off, RendererKind::Raster);
    base.emitters = None;
    if let Some(lit) = &mut base.lighting {
        for y in 4..=8 {
            for x in 4..=9 {
                lit.grid.set(
                    x,
                    y,
                    0,
                    lighting::TileLight::new(proto::LitLevel::LIT, 255).outside(false),
                );
            }
        }
        for x in 3..=10 {
            for y in [3, 9] {
                let t = lit.grid.get(x, y, 0);
                lit.grid.set(x, y, 0, t.occluding(true));
            }
        }
        for y in 3..=9 {
            for x in [3, 10] {
                let t = lit.grid.get(x, y, 0);
                lit.grid.set(x, y, 0, t.occluding(true));
            }
        }
    }
    base.camera_target = (10.0, 10.0);
    let lamp_emitter = lighting::Emitter::new(
        [6.5, -6.5, 0.6],
        [1.0, 0.0, 0.0],
        180.0,
        20.0,
        6.0,
        [1.0, 0.8, 0.5],
    );
    let mut renders = Vec::new();
    for mode in [FogMode::Off, FogMode::WorldGrid] {
        for with_lamp in [false, true] {
            let mut args = base.clone();
            args.fog.mode = mode;
            if with_lamp {
                args.live_emitters = vec![lamp_emitter];
                args.live_emitters_enabled = true;
            }
            renders.push(render(&device, &queue, &hw_context, &args).0);
        }
    }
    // renders: [off, off+lamp, fog, fog+lamp]
    for tile in [(14, 6), (16, 6), (14, 12)] {
        let surface_delta =
            disc_lum(&base, &renders[1], tile, 3) - disc_lum(&base, &renders[0], tile, 3);
        let fog_delta =
            disc_lum(&base, &renders[3], tile, 3) - disc_lum(&base, &renders[2], tile, 3);
        eprintln!(
            "sealed lamp tile {tile:?}: surface delta {surface_delta:.4}, fog delta {fog_delta:.4}"
        );
        assert!(
            fog_delta <= surface_delta + 0.004,
            "sealed-room lamp beam leaked outdoors at {tile:?}: fog delta {fog_delta:.4} > surface delta {surface_delta:.4}"
        );
    }
}

#[test]
fn fog_zoom_invariance() {
    let (device, queue, _name, hw_context) = gpu();
    // Same scene/pitch/yaw, distance 14 vs 56: pool
    // luminance should barely move (the volume is
    // world-anchored, plan §4.5).
    for mode in [FogMode::WorldGrid] {
        let mut lums = Vec::new();
        for distance in [14.0f32, 56.0] {
            let mut args = headlight_args(mode, RendererKind::Raster);
            args.distance = distance;
            args.size = (640, 480);
            let (img, _) = render(&device, &queue, &hw_context, &args);
            lums.push(pool_lum(&args, &img));
        }
        let drift = (lums[0] - lums[1]).abs();
        eprintln!("{mode:?} zoom pool lum {:.4} (d14) vs {:.4} (d56), drift {drift:.4}", lums[0], lums[1]);
        assert!(drift < 0.03, "world-grid zoom drift too large: {drift:.4}");
    }
}

fn disc_lum_h(
    args: &CaptureArgs,
    img: &image::RgbaImage,
    tile: (f32, f32),
    height_blocks: f32,
    radius: i32,
) -> f64 {
    let (cx, cy) = project(args, tile, height_blocks);
    let mut sum = 0.0;
    let mut n = 0usize;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let (x, y) = (cx + dx, cy + dy);
            if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
                continue;
            }
            sum += lum(img.get_pixel(x as u32, y as u32).0);
            n += 1;
        }
    }
    assert!(n >= 8, "disc too small");
    sum / n as f64
}

#[test]
fn fog_billboard_fogged_by_own_depth_not_background() {
    // Slice-1 regression gate for the spike's named
    // deviation: composite-after-overlays fogged blended
    // billboards by the depth BEHIND them (measured on
    // spike code: contrast ratio 0.000, creature washed
    // exactly into the background). Geometry is chosen
    // from the optical depths: creature 5 tiles from a
    // pitch-25 camera at sigma_scale 2 (sigma ~= 0.60)
    // has tau ~= 1.65, T ~= 0.19 to its torso; the ground
    // behind it in the same disc is ~3 tiles farther
    // along the ray, tau ~= 2.6, T ~= 0.07. Fogged by its
    // own depth the creature keeps ~0.19 of its fog-off
    // contrast in the idealised math (measured 0.122 —
    // disc dilution and the lid cap eat some); fogged by
    // the background depth it would keep ~0.07 idealised,
    // ~0.045 at the same dilution. Threshold 0.08 sits
    // between the two with margin on both sides.
    // sigma_scale 2 pins the optical depth regardless of
    // AD recalibration.
    let (device, queue, _name, hw_context) = gpu();
    let creature_scene = |with_creature: bool| {
        let mut scene = engine::frame::BillboardScene::fixture_crowd();
        scene.entities = if with_creature {
            vec![billboard::instance::FakeEntity::creature(
                1,
                "mon_zombie",
                [14, 20, 0],
            )]
        } else {
            Vec::new()
        };
        scene.items.clear();
        scene.decorations = Vec::new();
        scene
    };
    let mk = |mode: FogMode, with_creature: bool| {
        let mut args = headlight_args(mode, RendererKind::Raster);
        args.camera_target = (14.0, 20.0);
        args.distance = 5.0;
        args.pitch_deg = 25.0;
        args.size = (640, 480);
        args.fog.sigma_scale = 2.0;
        args.billboards = Some(creature_scene(with_creature));
        args
    };
    let off_args = mk(FogMode::Off, true);
    let (off, _) = render(&device, &queue, &hw_context, &off_args);
    let (off_bg, _) = render(&device, &queue, &hw_context, &mk(FogMode::Off, false));
    let fog_args = mk(FogMode::WorldGrid, true);
    let (fog, _) = render(&device, &queue, &hw_context, &fog_args);
    let (fog_bg, _) = render(&device, &queue, &hw_context, &mk(FogMode::WorldGrid, false));
    // Creature torso disc vs the same disc without it.
    let c_off = disc_lum_h(&off_args, &off, (14.5, 20.5), 1.2, 8);
    let b_off = disc_lum_h(&off_args, &off_bg, (14.5, 20.5), 1.2, 8);
    let c_fog = disc_lum_h(&fog_args, &fog, (14.5, 20.5), 1.2, 8);
    let b_fog = disc_lum_h(&fog_args, &fog_bg, (14.5, 20.5), 1.2, 8);
    let contrast_off = (c_off - b_off).abs();
    let contrast_fog = (c_fog - b_fog).abs();
    eprintln!(
        "billboard own-depth: creature {c_off:.4}->{c_fog:.4}, bg {b_off:.4}->{b_fog:.4}, contrast {contrast_off:.4}->{contrast_fog:.4} (ratio {:.3})",
        contrast_fog / contrast_off.max(1e-9)
    );
    assert!(
        contrast_off > 0.01,
        "scene invalid: creature has no fog-off contrast ({contrast_off:.4})"
    );
    assert!(
        contrast_fog > 0.08 * contrast_off,
        "billboard washed into background (fogged by background depth): contrast {contrast_off:.4} -> {contrast_fog:.4}"
    );
}

#[test]
fn fog_hw_rt_forced_asserts_hw_ran() {
    // Plan §8: forced HW RT capture asserts HW actually
    // ran. On an adapter without HW RT caps this prints
    // NOT RUN with the caps summary and returns — the
    // report must carry it as not-run (PC acceptance),
    // never as a pass. Where caps say HW RT is usable,
    // the assertion is hard.
    let (device, queue, _name, hw_context) = gpu();
    let caps = hwrt::probe_caps();
    match &caps {
        Ok(c) => eprintln!("hwrt caps: {} reasons={:?}", c.summary(), c.reasons),
        Err(e) => eprintln!("hwrt caps probe failed: {e}"),
    }
    let hw_usable = caps.as_ref().map(|c| c.hw_rt).unwrap_or(false);
    std::env::set_var("CDDA_VOXEL_HW_RT", "1");
    let args = headlight_args(FogMode::WorldGrid, RendererKind::Rt);
    let (_img, stats) = render(&device, &queue, &hw_context, &args);
    std::env::remove_var("CDDA_VOXEL_HW_RT");
    eprintln!("forced HW RT: hw_rt_ran={} hw_usable={hw_usable}", stats.hw_rt_ran);
    if hw_usable {
        assert!(stats.hw_rt_ran, "HW RT usable but forced capture fell back to software");
        assert!(stats.passes.contains(&FramePass::Fog));
    } else {
        eprintln!("NOT RUN: no HW RT on this adapter (llvmpipe VM); PC run required");
    }
}
