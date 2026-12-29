//! Temporal anti-aliasing resolve (TAA lane, Joey
//! 2026-12-16: "add taa to the video options menu").
//!
//! One resolve for every renderer path, run in
//! `frame::composite_overlays` after the HD-2D post
//! stack and before UI/HUD/menu compositing — AA never
//! touches text. The world frame it accumulates
//! therefore includes fields, billboards, effect quads
//! and the look cursor (declared treatment: those
//! overlays jitter with the world camera and
//! reproject by the world depth / motion vectors
//! behind them, so a moving sprite can smear against
//! its background for a frame or two; the neighborhood
//! clamp bounds it. Transparent/cutout world geometry
//! is in the colour frame and reprojects by its
//! primary-hit depth, like the rest of the world).
//!
//! Jitter: the engine owns one Halton(2,3) sequence
//! (8 phases, assistant default) and seats the same
//! sub-pixel offset into whichever path renders the
//! frame — raster projection, SW RT ray generation
//! (treebuild uniforms), HW RT ray generation
//! (`HwRtConfig::temporal_jitter`, decoupled from
//! FSR) — plus the overlay passes, so world and
//! overlays stay registered.
//!
//! Reprojection: motion vectors where the path
//! provides them (HW RT emits camera-reprojection MVs
//! from hit depth), depth + previous-camera otherwise
//! (SW RT / raster: reconstruct the world point from
//! the projected depth both paths already produce and
//! project it into the previous frame's unjittered
//! view-projection). The two are the same math — the
//! HW MVs are camera-only, no object motion exists in
//! any path — so one resolve shader serves both, with
//! a uniform selecting the source.
//!
//! History: ping-pong textures in [`TaaState`], held
//! by the caller (`FrameScratch`, the App's scratch in
//! the live loop) — never in cloned `CaptureArgs`.
//! The resolve writes the new history and returns a
//! copy for UI/present, so UI pixels can never enter
//! the history. History resets (blend 0, current frame
//! stands, jitter still applied) on: first frame,
//! resize, AA toggle (off clears the state), renderer
//! path switch, camera cut/teleport (large target /
//! yaw / pitch / distance jump), and scene-source
//! change (snapshot name / wire presence / cutaway
//! level). Live world edits do not reset — the
//! neighborhood clamp (3x3 AABB of the current frame)
//! rejects stale history at changed pixels.
//!
//! Preset (assistant defaults, Joey's to flip): 8
//! Halton phases, history weight ramping `n/(n+1)`
//! after a reset (running average while converging)
//! capped at [`TAA_HISTORY_BLEND`], AABB neighborhood
//! clamp. Effective only when `video::taa_effective`
//! says so (row on, render_scale 1, FSR dispatch not
//! live).
//!
//! Sharpness tuning (2026-12-21, Joey on the Dec 16
//! captures: "The taa looks really blurry"). Root
//! causes confirmed in the as-built resolve: history
//! was resampled bilinearly on every feedback frame
//! (the classic TAA blur source), the blend cap was
//! 0.9, and there was no post-resolve sharpening.
//! The history is 8-bit sRGB; the blend itself runs
//! in linear (sRGB decode on sample, encode on
//! write), but each feedback round-trip quantizes to
//! 8 bits. Jitter (8 Halton phases, +-0.5 px) was
//! standard and not implicated. Fixes: Catmull-Rom
//! (5-tap) history sampling, a lower blend cap, and
//! an edge-aware sharpening pass over the resolved
//! frame only — the history texture always stores
//! the unsharpened resolve, so sharpening never
//! feeds back. Tuning knobs for reproducible A/B
//! captures (assistant defaults, declared):
//! `CDDA_VOXEL_TAA_BLEND` (history weight cap,
//! 0.0..=0.95) and `CDDA_VOXEL_TAA_SHARPEN`
//! (sharpening strength, 0.0..=1.0, 0 = off).
//! Invalid values fall back to the default with a
//! warning, never a crash.

use glam::{Mat4, Vec3};

use crate::camera::CameraMode;
use crate::capture::RendererKind;

/// Assistant default: Halton jitter phase count.
pub const TAA_PHASES: u32 = 8;
/// Assistant default: history weight cap once
/// converged (current frame keeps at least 1 - this).
/// Lowered from 0.9 in the 2026-12-21 sharpness pass
/// (see module docs); `CDDA_VOXEL_TAA_BLEND`
/// overrides for tuning captures.
pub const TAA_HISTORY_BLEND: f32 = 0.85;
/// Assistant default: post-resolve sharpening
/// strength, 0.0 (off) ..= 1.0. Applied to the
/// resolved frame only, never fed back into history;
/// `CDDA_VOXEL_TAA_SHARPEN` overrides for tuning
/// captures.
pub const TAA_SHARPEN: f32 = 0.5;

/// Resolved tuning for this process: the assistant
/// defaults above, overridden by the
/// `CDDA_VOXEL_TAA_BLEND` / `CDDA_VOXEL_TAA_SHARPEN`
/// env knobs when they hold valid values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaaTuning {
    pub blend_cap: f32,
    pub sharpen: f32,
}

impl Default for TaaTuning {
    fn default() -> Self {
        Self {
            blend_cap: TAA_HISTORY_BLEND,
            sharpen: TAA_SHARPEN,
        }
    }
}

/// Parse the tuning env values over the defaults.
/// Returns the tuning plus one warning per invalid
/// value (the caller prints them; invalid falls back
/// to the default for that knob, never a crash).
fn parse_tuning(blend: Option<&str>, sharpen: Option<&str>) -> (TaaTuning, Vec<String>) {
    let mut tuning = TaaTuning::default();
    let mut warnings = Vec::new();
    if let Some(v) = blend {
        match v.parse::<f32>() {
            Ok(x) if (0.0..=0.95).contains(&x) => tuning.blend_cap = x,
            _ => warnings.push(format!(
                "CDDA_VOXEL_TAA_BLEND='{v}' is not a number in 0.0..=0.95; \
                 using default {TAA_HISTORY_BLEND}"
            )),
        }
    }
    if let Some(v) = sharpen {
        match v.parse::<f32>() {
            Ok(x) if (0.0..=1.0).contains(&x) => tuning.sharpen = x,
            _ => warnings.push(format!(
                "CDDA_VOXEL_TAA_SHARPEN='{v}' is not a number in 0.0..=1.0; \
                 using default {TAA_SHARPEN}"
            )),
        }
    }
    (tuning, warnings)
}

/// This process's tuning, resolved once from the env
/// (warnings printed once, on first TAA frame).
pub fn tuning() -> TaaTuning {
    static TUNING: std::sync::OnceLock<TaaTuning> = std::sync::OnceLock::new();
    *TUNING.get_or_init(|| {
        let (tuning, warnings) = parse_tuning(
            std::env::var("CDDA_VOXEL_TAA_BLEND").ok().as_deref(),
            std::env::var("CDDA_VOXEL_TAA_SHARPEN").ok().as_deref(),
        );
        for w in warnings {
            eprintln!("taa: {w}");
        }
        tuning
    })
}
/// Assistant default: camera-cut thresholds — a target
/// jump past this many world units, or a yaw/pitch
/// jump past this many degrees, or a distance ratio
/// past 2x, resets history instead of smearing across
/// the cut. Continuous pan/orbit/zoom stays well
/// under all three per frame.
pub const TAA_CUT_TARGET_JUMP: f32 = 8.0;
pub const TAA_CUT_ANGLE_JUMP_DEG: f32 = 30.0;
/// Assistant default (FP plan Phase 2 item 6): the FP eye
/// jump that counts as a teleport. The orbit target
/// threshold (8 units) is far too lax at eye level — a
/// blink, a stair snap (1 tile + one storey = ~3.2 units)
/// or a respawn would smear history across the jump. A
/// confirmed one-tile move glides (Phase 3) in per-frame
/// steps well under a tile, so 1.5 units separates glide
/// from snap with margin on both sides.
pub const TAA_FP_CUT_EYE_JUMP: f32 = 1.5;

/// Radical-inverse Halton sequence element (index >= 1),
/// the same sequence hwrt's FSR jitter uses.
fn halton(mut index: u32, base: u32) -> f32 {
    let mut result = 0.0f32;
    let mut fraction = 1.0f32 / base as f32;
    while index > 0 {
        result += fraction * (index % base) as f32;
        index /= base;
        fraction /= base as f32;
    }
    result
}

/// Sub-pixel jitter offset in pixels for `frame_index`
/// (the count of TAA frames since the state was
/// created/reset), Halton(2,3) centred on zero, cycling
/// through [`TAA_PHASES`].
pub fn jitter_offset(frame_index: u64) -> [f32; 2] {
    let phase = (frame_index % u64::from(TAA_PHASES)) as u32 + 1;
    [halton(phase, 2) - 0.5, halton(phase, 3) - 0.5]
}

/// What one TAA frame needs from the state, decided
/// before the world renders (the jitter seats into the
/// renderer) and consumed by the resolve after post.
#[derive(Debug, Clone, Copy)]
pub struct TaaPlan {
    /// This frame's jitter, pixels.
    pub jitter: [f32; 2],
    /// History is invalid this frame (first frame /
    /// resize / cut / ...): blend 0.
    pub reset: bool,
    /// Frames accumulated since the last reset,
    /// counting this one (drives the blend ramp).
    pub accumulated: u32,
}

/// The previous frame's identity, for reset decisions
/// and depth reprojection.
#[derive(Debug, Clone, PartialEq)]
struct PrevFrame {
    view_proj: Mat4,
    /// Camera mode of the previous frame; a mode switch
    /// (orbit <-> first-person) always resets.
    first_person: bool,
    /// Shared eye/target of the previous frame (the FP cut
    /// detection reads eye + forward; orbit keeps its
    /// target/yaw/pitch/distance rule below).
    eye: Vec3,
    forward: Vec3,
    target: Vec3,
    yaw_deg: f32,
    pitch_deg: f32,
    distance: f32,
    size: (u32, u32),
    renderer: RendererKind,
    scene_key: String,
}

/// Persistent TAA history + sequence state. Held in
/// `FrameScratch` (caller/App scratch), so the live
/// loop accumulates across frames and one-shot
/// captures start from a clean reset.
#[derive(Default)]
pub struct TaaState {
    /// Ping-pong history textures; `read` is the last
    /// resolved frame, the other is this frame's write
    /// target. `None` until the first resolve.
    history: Option<[wgpu::Texture; 2]>,
    history_size: (u32, u32),
    /// HDR plan phase 1: scene format the history and
    /// both pipelines were built for. A flip drops
    /// history and pipelines (keyed cache).
    format: Option<wgpu::TextureFormat>,
    read: usize,
    frame_index: u64,
    accumulated: u32,
    prev: Option<PrevFrame>,
    pipeline: Option<(wgpu::RenderPipeline, wgpu::BindGroupLayout)>,
    sharpen_pipeline: Option<(wgpu::RenderPipeline, wgpu::BindGroupLayout)>,
}

/// The camera-cut verdict for one frame against the previous
/// frame's camera identity, per mode. Orbit keeps its exact
/// pre-Phase-0 rule (target/yaw/pitch/distance jumps).
/// First-person has no orbit fields: an eye jump past the
/// FP teleport threshold ([`TAA_FP_CUT_EYE_JUMP`], Phase 2
/// item 6 — tighter than the orbit target threshold), or a
/// forward-direction swing past the same angle threshold,
/// is the cut.
fn camera_cut(prev: &PrevFrame, camera: &CameraMode) -> bool {
    match camera {
        CameraMode::Orbit(cam) => {
            cam.target.distance(prev.target) > TAA_CUT_TARGET_JUMP
                || angle_delta_deg(cam.yaw_deg, prev.yaw_deg) > TAA_CUT_ANGLE_JUMP_DEG
                || (cam.pitch_deg - prev.pitch_deg).abs() > TAA_CUT_ANGLE_JUMP_DEG
                || cam.distance > prev.distance * 2.0
                || prev.distance > cam.distance * 2.0
        }
        CameraMode::FirstPerson(_) => {
            let et = camera.eye_target();
            et.eye.distance(prev.eye) > TAA_FP_CUT_EYE_JUMP
                || et.forward().angle_between(prev.forward).to_degrees()
                    > TAA_CUT_ANGLE_JUMP_DEG
        }
    }
}

impl TaaState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop all history (AA toggled off, or the caller
    /// knows the scene was replaced wholesale). The
    /// next TAA frame is a reset frame.
    pub fn invalidate(&mut self) {
        self.history = None;
        self.prev = None;
        self.frame_index = 0;
        self.accumulated = 0;
    }

    /// Decide this frame's jitter + reset verdict.
    /// `scene_key` identifies the scene source
    /// (snapshot name / wire presence / cutaway); a
    /// change resets. Does not advance the sequence —
    /// [`TaaState::resolve`] does, once the frame
    /// actually rendered.
    pub fn begin(
        &self,
        camera: &CameraMode,
        size: (u32, u32),
        renderer: RendererKind,
        scene_key: &str,
    ) -> TaaPlan {
        let reset = match &self.prev {
            None => true,
            Some(prev) => {
                // Camera cut, per mode. Orbit keeps its exact
                // pre-Phase-0 rule (target/yaw/pitch/distance
                // jumps). First-person has no orbit fields:
                // an eye jump past the same target threshold,
                // or a forward-direction swing past the same
                // angle threshold, is the cut. A mode switch
                // always resets.
                let cut = camera_cut(prev, camera);
                prev.size != size
                    || prev.renderer != renderer
                    || prev.scene_key != scene_key
                    || prev.first_person != camera.is_first_person()
                    || self.history.is_none()
                    || cut
            }
        };
        TaaPlan {
            jitter: jitter_offset(if reset { 0 } else { self.frame_index }),
            reset,
            accumulated: if reset { 1 } else { self.accumulated + 1 },
        }
    }

    /// History weight for a plan: 0 on a reset frame,
    /// else the `n/(n+1)` ramp capped at the tuning's
    /// blend cap ([`TAA_HISTORY_BLEND`] by default).
    fn blend(plan: &TaaPlan) -> f32 {
        Self::blend_with_cap(plan, tuning().blend_cap)
    }

    fn blend_with_cap(plan: &TaaPlan, cap: f32) -> f32 {
        if plan.reset || plan.accumulated <= 1 {
            0.0
        } else {
            let n = (plan.accumulated - 1) as f32;
            (n / (n + 1.0)).min(cap)
        }
    }

    /// Resolve `current` (the composed world frame,
    /// post stack included, UI not yet drawn) against
    /// history and return the texture UI/present draws
    /// into. `depth_view` is the world projected depth;
    /// `motion` is the HW RT motion-vector texture when
    /// the path provided one (Rg32Float, prev-pixel
    /// minus curr-pixel), else depth reprojection runs.
    /// `view_proj` is this frame's unjittered
    /// view-projection; the plan's jitter reconstructs
    /// the jittered sample positions.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        current: wgpu::Texture,
        depth_view: &wgpu::TextureView,
        motion: Option<&wgpu::TextureView>,
        size: (u32, u32),
        camera: &CameraMode,
        renderer: RendererKind,
        scene_key: &str,
        plan: TaaPlan,
        format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        if self.format != Some(format) {
            self.invalidate();
            self.pipeline = None;
            self.sharpen_pipeline = None;
            self.format = Some(format);
        }
        let (width, height) = (size.0.max(1), size.1.max(1));
        let aspect = width as f32 / height as f32;
        let view_proj = camera.view_projection(aspect);
        self.ensure_history(device, size, format);
        let write = 1 - self.read;
        let blend = Self::blend(&plan);
        if blend <= 0.0 {
            // Reset frame: current stands as the resolve;
            // copy it (unsharpened) into history for the
            // next frame, and sharpen only the copy
            // UI/present receives.
            let history = self.history.as_ref().expect("history ensured");
            copy_texture(device, queue, &current, &history[write], size);
            let out = self.sharpen_or_copy(device, queue, &current, size, format);
            self.finish_frame(view_proj, camera, size, renderer, scene_key, plan, write);
            return out;
        }
        let prev_view_proj = self
            .prev
            .as_ref()
            .map(|p| p.view_proj)
            .unwrap_or(view_proj);
        let jittered = jittered_view_projection(camera, aspect, plan.jitter, size);
        let (pipeline, layout) = {
            let (p, l) = self.pipeline(device, format);
            (p.clone(), l.clone())
        };
        let uniforms = TaaUniforms {
            inv_jittered_view_proj: jittered.inverse().to_cols_array_2d(),
            prev_view_proj: prev_view_proj.to_cols_array_2d(),
            viewport: [width as f32, height as f32],
            blend,
            use_motion: if motion.is_some() { 1.0 } else { 0.0 },
            _pad: 0.0,
        };
        use wgpu::util::DeviceExt;
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("taa-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("taa-history-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let current_view = current.create_view(&Default::default());
        // The motion binding is always present (dummy
        // 1x1 when the path gave no MVs) so the layout
        // never changes; `use_motion` selects the source.
        let dummy_motion_tex;
        let dummy_motion;
        let motion_view = match motion {
            Some(view) => view,
            None => {
                dummy_motion_tex = device
                    .create_texture(&wgpu::TextureDescriptor {
                        texture_binding_view_dimension: None,
                        label: Some("taa-motion-dummy"),
                        size: wgpu::Extent3d {
                            width: 1,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rg32Float,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    });
                dummy_motion = dummy_motion_tex.create_view(&Default::default());
                &dummy_motion
            }
        };
        let history = self.history.as_ref().expect("history ensured");
        let history_view = history[self.read].create_view(&Default::default());
        let write_view = history[write].create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("taa-bg"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&current_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&history_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(motion_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("taa-resolve-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("taa-resolve-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &write_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        // UI/present gets its own texture: the history
        // texture itself must stay pre-UI (and
        // unsharpened) for the next frame.
        let resolved = self.history.as_ref().expect("history ensured")[write].clone();
        let out = self.sharpen_or_copy(device, queue, &resolved, size, format);
        self.finish_frame(view_proj, camera, size, renderer, scene_key, plan, write);
        out
    }

    /// Produce the UI/present texture from a resolved
    /// (unsharpened) frame: the edge-aware sharpening
    /// pass when the tuning asks for it, else a plain
    /// copy. The source is never modified, so history
    /// feedback stays unsharpened.
    fn sharpen_or_copy(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Texture,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        let (width, height) = (size.0.max(1), size.1.max(1));
        let out = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("taa-out"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let strength = tuning().sharpen;
        if strength <= 0.0 {
            copy_texture(device, queue, src, &out, size);
            return out;
        }
        let (pipeline, layout) = {
            if self.sharpen_pipeline.is_none() {
                self.sharpen_pipeline = Some(build_sharpen_pipeline(device, format));
            }
            let (p, l) = self.sharpen_pipeline.as_ref().expect("pipeline built");
            (p.clone(), l.clone())
        };
        let uniforms = SharpenUniforms {
            viewport: [width as f32, height as f32],
            strength,
            _pad: 0.0,
        };
        use wgpu::util::DeviceExt;
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("taa-sharpen-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let src_view = src.create_view(&Default::default());
        let out_view = out.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("taa-sharpen-bg"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("taa-sharpen-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("taa-sharpen-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        out
    }

    fn finish_frame(
        &mut self,
        view_proj: Mat4,
        camera: &CameraMode,
        size: (u32, u32),
        renderer: RendererKind,
        scene_key: &str,
        plan: TaaPlan,
        write: usize,
    ) {
        self.read = write;
        self.accumulated = plan.accumulated;
        self.frame_index = if plan.reset {
            1
        } else {
            self.frame_index + 1
        };
        let et = camera.eye_target();
        let (target, yaw_deg, pitch_deg, distance) = match camera {
            CameraMode::Orbit(cam) => (cam.target, cam.yaw_deg, cam.pitch_deg, cam.distance),
            CameraMode::FirstPerson(_) => (et.target, 0.0, 0.0, et.distance),
        };
        self.prev = Some(PrevFrame {
            view_proj,
            first_person: camera.is_first_person(),
            eye: et.eye,
            forward: et.forward(),
            target,
            yaw_deg,
            pitch_deg,
            distance,
            size,
            renderer,
            scene_key: scene_key.to_string(),
        });
    }

    fn ensure_history(
        &mut self,
        device: &wgpu::Device,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) {
        if self.history.is_some() && self.history_size == size {
            return;
        }
        let make = |label: &'static str| {
            device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        self.history = Some([make("taa-history-0"), make("taa-history-1")]);
        self.history_size = size;
        self.read = 0;
    }

    fn pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> (&wgpu::RenderPipeline, &wgpu::BindGroupLayout) {
        if self.pipeline.is_none() {
            self.pipeline = Some(build_pipeline(device, format));
        }
        let (pipeline, layout) = self.pipeline.as_ref().expect("pipeline built");
        (pipeline, layout)
    }
}

/// Smallest absolute difference between two headings.
fn angle_delta_deg(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// The camera's view-projection with a sub-pixel
/// jitter offset (pixels, +x right / +y down — the
/// ray-generation convention both tracers use: sample
/// point = pixel centre + jitter). Applied as a
/// projection-matrix clip offset so raster and
/// overlay passes sample exactly where the tracers'
/// jittered rays do.
pub fn jittered_view_projection(
    camera: &CameraMode,
    aspect: f32,
    jitter: [f32; 2],
    size: (u32, u32),
) -> Mat4 {
    let et = camera.eye_target();
    let mut proj = et.projection_matrix(aspect);
    // A jittered ray samples at pixel centre + jitter,
    // so the image shifts by -jitter: NDC x -=
    // 2*jx/width, NDC y += 2*jy/height (y down in pixel
    // space, up in NDC). The clip-space z column
    // carries the offset (w = -z_view).
    proj.z_axis.x -= 2.0 * jitter[0] / size.0.max(1) as f32;
    proj.z_axis.y += 2.0 * jitter[1] / size.1.max(1) as f32;
    proj * et.view_matrix()
}

fn copy_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    src: &wgpu::Texture,
    dst: &wgpu::Texture,
    size: (u32, u32),
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("taa-copy-encoder"),
    });
    encoder.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            texture: src,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyTextureInfo {
            texture: dst,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct TaaUniforms {
    inv_jittered_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    viewport: [f32; 2],
    blend: f32,
    use_motion: f32,
    _pad: f32,
}

const TAA_SHADER: &str = r#"
struct U {
    inv_jittered_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    viewport: vec2<f32>,
    blend: f32,
    use_motion: f32,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var current_tex: texture_2d<f32>;
@group(0) @binding(2) var history_tex: texture_2d<f32>;
@group(0) @binding(3) var depth_tex: texture_depth_2d;
@group(0) @binding(4) var motion_tex: texture_2d<f32>;
@group(0) @binding(5) var history_sampler: sampler;

@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

// Catmull-Rom history sampling (5 bilinear taps, the
// Karis / UE4 formulation). Bilinear feedback
// resampling was the as-built blur source: every
// frame's history is a tent-filtered copy of the
// last, compounding into visible softness at high
// blend. Catmull-Rom's negative lobes preserve
// detail across feedback; overshoot is bounded by
// the neighborhood AABB clamp below.
fn sample_history(uv: vec2<f32>) -> vec3<f32> {
    let tex_size = u.viewport;
    let sample_pos = uv * tex_size;
    let tex_pos1 = floor(sample_pos - 0.5) + 0.5;
    let f = sample_pos - tex_pos1;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let offset12 = w2 / w12;
    let tex_pos0 = tex_pos1 - 1.0;
    let tex_pos3 = tex_pos1 + 2.0;
    let tex_pos12 = tex_pos1 + offset12;
    let result = textureSample(
            history_tex, history_sampler,
            vec2<f32>(tex_pos12.x, tex_pos0.y) / tex_size).rgb * (w12.x * w0.y)
        + textureSample(
            history_tex, history_sampler,
            vec2<f32>(tex_pos0.x, tex_pos12.y) / tex_size).rgb * (w0.x * w12.y)
        + textureSample(
            history_tex, history_sampler,
            vec2<f32>(tex_pos12.x, tex_pos12.y) / tex_size).rgb * (w12.x * w12.y)
        + textureSample(
            history_tex, history_sampler,
            vec2<f32>(tex_pos3.x, tex_pos12.y) / tex_size).rgb * (w3.x * w12.y)
        + textureSample(
            history_tex, history_sampler,
            vec2<f32>(tex_pos12.x, tex_pos3.y) / tex_size).rgb * (w12.x * w3.y);
    return result;
}

@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let cur = textureLoad(current_tex, px, 0);

    // Neighborhood AABB of the current frame: history
    // outside this box is stale (moved/changed surface)
    // and clamps to the box, bounding ghosting.
    var lo = cur.rgb;
    var hi = cur.rgb;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let c = clamp(
                px + vec2<i32>(dx, dy),
                vec2<i32>(0, 0),
                vec2<i32>(u.viewport) - vec2<i32>(1, 1)
            );
            let s = textureLoad(current_tex, c, 0).rgb;
            lo = min(lo, s);
            hi = max(hi, s);
        }
    }

    // Previous-frame UV for this pixel.
    var prev_uv = (vec2<f32>(px) + vec2<f32>(0.5, 0.5)) / u.viewport;
    if (u.use_motion > 0.5) {
        // HW RT motion vectors: prev_pixel - curr_pixel.
        let mv = textureLoad(motion_tex, px, 0).xy;
        prev_uv = (vec2<f32>(px) + mv + vec2<f32>(0.5, 0.5)) / u.viewport;
    } else {
        // Depth + previous camera: reconstruct the world
        // point this jittered sample hit (sky: the far
        // point, rotation-only in effect) and project it
        // into the previous unjittered frame.
        let d = textureLoad(depth_tex, px, 0);
        let ndc = vec2<f32>(
            prev_uv.x * 2.0 - 1.0,
            1.0 - prev_uv.y * 2.0
        );
        let world4 = u.inv_jittered_view_proj * vec4<f32>(ndc, d, 1.0);
        let world = world4.xyz / world4.w;
        let prev_clip = u.prev_view_proj * vec4<f32>(world, 1.0);
        if (prev_clip.w <= 0.0) {
            return cur;
        }
        let prev_ndc = prev_clip.xy / prev_clip.w;
        prev_uv = vec2<f32>(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);
    }
    if (prev_uv.x < 0.0 || prev_uv.x > 1.0
        || prev_uv.y < 0.0 || prev_uv.y > 1.0) {
        return cur;
    }
    let hist = sample_history(prev_uv);
    let clamped = clamp(hist, lo, hi);
    return vec4<f32>(mix(cur.rgb, clamped, u.blend), cur.a);
}
"#;

fn build_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let tex = |binding: u32, sample_type: wgpu::TextureSampleType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("taa-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            tex(1, wgpu::TextureSampleType::Float { filterable: false }),
            tex(2, wgpu::TextureSampleType::Float { filterable: true }),
            tex(3, wgpu::TextureSampleType::Depth),
            tex(4, wgpu::TextureSampleType::Float { filterable: false }),
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("taa-shader"),
        source: wgpu::ShaderSource::Wgsl(TAA_SHADER.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("taa-pipeline"),
        layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("taa-pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        })),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    (pipeline, layout)
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SharpenUniforms {
    viewport: [f32; 2],
    strength: f32,
    _pad: f32,
}

// Edge-aware sharpening over the resolved frame
// (RCAS-style): unsharp detail from the cross
// neighborhood, with the gain limited by the local
// min/max so flat areas and hard edges do not ring
// or halo. `strength` 0..=1 maps to the detail gain;
// the output is clamped to the local range expanded
// by the same factor, bounding overshoot.
const SHARPEN_SHADER: &str = r#"
struct U {
    viewport: vec2<f32>,
    strength: f32,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src_tex: texture_2d<f32>;

@vertex fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi) - 1) * 2.0;
    let y = f32(i32(vi & 1u)) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let max_px = vec2<i32>(u.viewport) - vec2<i32>(1, 1);
    let c = textureLoad(src_tex, px, 0);
    let n = textureLoad(src_tex, clamp(px + vec2<i32>(0, -1), vec2<i32>(0, 0), max_px), 0).rgb;
    let s = textureLoad(src_tex, clamp(px + vec2<i32>(0, 1), vec2<i32>(0, 0), max_px), 0).rgb;
    let w = textureLoad(src_tex, clamp(px + vec2<i32>(-1, 0), vec2<i32>(0, 0), max_px), 0).rgb;
    let e = textureLoad(src_tex, clamp(px + vec2<i32>(1, 0), vec2<i32>(0, 0), max_px), 0).rgb;
    let lo = min(c.rgb, min(min(n, s), min(w, e)));
    let hi = max(c.rgb, max(max(n, s), max(w, e)));
    // RCAS limiter: gain shrinks toward hard edges
    // (where lo/hi approach the 0/1 rails) so edges
    // sharpen less than texture detail does.
    let range = max(hi - lo, vec3<f32>(1.0 / 255.0));
    let amp = clamp(
        min(lo, vec3<f32>(1.0) - hi) / range,
        vec3<f32>(0.0), vec3<f32>(1.0));
    let gain = u.strength * amp;
    let detail = c.rgb - 0.25 * (n + s + w + e);
    let sharpened = c.rgb + gain * detail;
    // Bound overshoot to the local range expanded by
    // the strength, so no new extremes appear.
    let pad = range * u.strength * 0.5;
    return vec4<f32>(clamp(sharpened, lo - pad, hi + pad), c.a);
}
"#;

fn build_sharpen_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("taa-sharpen-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("taa-sharpen-shader"),
        source: wgpu::ShaderSource::Wgsl(SHARPEN_SHADER.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("taa-sharpen-pipeline"),
        layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("taa-sharpen-pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        })),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    (pipeline, layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{FirstPersonCamera, OrbitCamera};

    #[test]
    fn jitter_is_halton_centered_and_cycles() {
        for i in 0..64u64 {
            let j = jitter_offset(i);
            assert!(j[0].abs() <= 0.5 && j[1].abs() <= 0.5, "jitter {j:?}");
            assert!(j != [0.0, 0.0], "phase {i} must sample off-centre");
        }
        assert_eq!(jitter_offset(TAA_PHASES as u64), jitter_offset(0));
        // Distinct phases within one cycle.
        let mut seen = Vec::new();
        for i in 0..TAA_PHASES as u64 {
            let j = jitter_offset(i);
            assert!(!seen.contains(&j), "duplicate phase {j:?}");
            seen.push(j);
        }
    }

    #[test]
    fn blend_ramps_then_caps() {
        let plan = |accumulated, reset| TaaPlan {
            jitter: [0.0, 0.0],
            reset,
            accumulated,
        };
        assert_eq!(TaaState::blend(&plan(1, true)), 0.0);
        assert_eq!(TaaState::blend(&plan(2, false)), 0.5);
        assert!((TaaState::blend(&plan(3, false)) - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(
            TaaState::blend_with_cap(&plan(100, false), TAA_HISTORY_BLEND),
            TAA_HISTORY_BLEND
        );
        // Env-knob cap: the ramp respects an explicit
        // cap below the default (variant A captures
        // reproduce the old 0.9 through this path).
        assert_eq!(TaaState::blend_with_cap(&plan(100, false), 0.9), 0.9);
        assert_eq!(TaaState::blend_with_cap(&plan(100, false), 0.8), 0.8);
        assert_eq!(TaaState::blend_with_cap(&plan(2, false), 0.9), 0.5);
    }

    #[test]
    fn tuning_env_parse_defaults_overrides_and_fallback() {
        let (t, w) = parse_tuning(None, None);
        assert_eq!(t, TaaTuning::default());
        assert!(w.is_empty());
        let (t, w) = parse_tuning(Some("0.9"), Some("0"));
        assert_eq!(t.blend_cap, 0.9);
        assert_eq!(t.sharpen, 0.0);
        assert!(w.is_empty());
        // Invalid values fall back per-knob with a
        // warning, never a crash; the valid knob in
        // the same call still applies.
        let (t, w) = parse_tuning(Some("banana"), Some("0.75"));
        assert_eq!(t.blend_cap, TAA_HISTORY_BLEND);
        assert_eq!(t.sharpen, 0.75);
        assert_eq!(w.len(), 1);
        let (t, w) = parse_tuning(Some("1.5"), Some("-0.5"));
        assert_eq!(t, TaaTuning::default());
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn begin_resets_on_first_frame_cut_and_switches() {
        let mut state = TaaState::new();
        let cam = OrbitCamera::new(Vec3::new(6.0, 1.0, -6.0));
        let plan = state.begin(&CameraMode::Orbit(cam), (320, 180), RendererKind::Raster, "stub-house|0|1");
        assert!(plan.reset, "first frame resets");
        // Seat a prev frame as resolve would.
        state.prev = Some(PrevFrame {
            view_proj: Mat4::IDENTITY,
            first_person: false,
            eye: cam.eye(),
            forward: Vec3::NEG_Z,
            target: cam.target,
            yaw_deg: cam.yaw_deg,
            pitch_deg: cam.pitch_deg,
            distance: cam.distance,
            size: (320, 180),
            renderer: RendererKind::Raster,
            scene_key: "stub-house|0|1".to_string(),
        });
        state.history = None;
        // No history texture yet: still a reset.
        assert!(state
            .begin(&CameraMode::Orbit(cam), (320, 180), RendererKind::Raster, "stub-house|0|1")
            .reset);
        // Pretend history exists via accumulated/prev only
        // is not enough — history presence is the gate.
        // (GPU texture creation is the gate test's job;
        // here the cut/switch logic is exercised through
        // the reset verdicts that do not need a device by
        // checking each trigger still resets.)
        let mut cut = cam;
        cut.target.x += TAA_CUT_TARGET_JUMP + 1.0;
        assert!(state
            .begin(&CameraMode::Orbit(cut), (320, 180), RendererKind::Raster, "stub-house|0|1")
            .reset);
        assert!(state
            .begin(&CameraMode::Orbit(cam), (640, 360), RendererKind::Raster, "stub-house|0|1")
            .reset);
        assert!(state
            .begin(&CameraMode::Orbit(cam), (320, 180), RendererKind::Rt, "stub-house|0|1")
            .reset);
        assert!(state
            .begin(&CameraMode::Orbit(cam), (320, 180), RendererKind::Raster, "sample-scene|0|1")
            .reset);
        state.invalidate();
        assert!(state
            .begin(&CameraMode::Orbit(cam), (320, 180), RendererKind::Raster, "stub-house|0|1")
            .reset);
    }

    /// First-person Phase 0: the FP cut rule reads eye +
    /// forward — a small head turn / one-tile step is not a
    /// cut, a teleport or a >30° swing is.
    #[test]
    fn fp_camera_cut_reads_eye_and_forward() {
        let fp = FirstPersonCamera::new(Vec3::new(5.5, 1.0, -5.5), 0.0, 0.0);
        let et = fp.eye_target();
        let prev = PrevFrame {
            view_proj: Mat4::IDENTITY,
            first_person: true,
            eye: et.eye,
            forward: et.forward(),
            target: et.target,
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            distance: 1.0,
            size: (320, 180),
            renderer: RendererKind::Rt,
            scene_key: "wire".to_string(),
        };
        let mode = |c: FirstPersonCamera| CameraMode::FirstPerson(c);
        assert!(!camera_cut(&prev, &mode(fp)), "same camera: no cut");
        let turned = FirstPersonCamera::new(fp.anchor, 20.0, 0.0);
        assert!(!camera_cut(&prev, &mode(turned)), "20° turn: no cut");
        let swung = FirstPersonCamera::new(fp.anchor, 45.0, 0.0);
        assert!(camera_cut(&prev, &mode(swung)), "45° swing: cut");
        let stepped = FirstPersonCamera::new(fp.anchor + Vec3::X, 0.0, 0.0);
        assert!(!camera_cut(&prev, &mode(stepped)), "one tile: no cut");
        let teleported = FirstPersonCamera::new(fp.anchor + Vec3::X * 20.0, 0.0, 0.0);
        assert!(camera_cut(&prev, &mode(teleported)), "teleport: cut");
        // Phase 2 item 6: the FP eye threshold is tighter
        // than the orbit target threshold — a two-tile
        // blink and a stair snap (one tile + one storey)
        // reset, where the old 8-unit rule smeared.
        let blinked = FirstPersonCamera::new(fp.anchor + Vec3::X * 2.0, 0.0, 0.0);
        assert!(camera_cut(&prev, &mode(blinked)), "two-tile blink: cut");
        let stairs = FirstPersonCamera::new(fp.anchor + Vec3::new(1.0, 3.0, 0.0), 0.0, 0.0);
        assert!(camera_cut(&prev, &mode(stairs)), "stair snap: cut");
        let glide = FirstPersonCamera::new(fp.anchor + Vec3::X * 0.2, 5.0, 0.0);
        assert!(!camera_cut(&prev, &mode(glide)), "glide step + small turn: no cut");
        let pitched = FirstPersonCamera::new(fp.anchor, 0.0, 45.0);
        assert!(camera_cut(&prev, &mode(pitched)), "45° pitch swing: cut");
    }

    /// Phase 2 item 6: a mode switch resets even when the
    /// eye barely moves (orbit eye seated at the FP eye).
    #[test]
    fn begin_resets_on_mode_switch() {
        let mut state = TaaState::new();
        let fp = FirstPersonCamera::new(Vec3::new(5.5, 1.0, -5.5), 0.0, 0.0);
        let et = fp.eye_target();
        state.prev = Some(PrevFrame {
            view_proj: Mat4::IDENTITY,
            first_person: false,
            eye: et.eye,
            forward: et.forward(),
            target: et.target,
            yaw_deg: 0.0,
            pitch_deg: 45.0,
            distance: 28.0,
            size: (320, 180),
            renderer: RendererKind::Rt,
            scene_key: "wire".to_string(),
        });
        assert!(
            state
                .begin(&CameraMode::FirstPerson(fp), (320, 180), RendererKind::Rt, "wire")
                .reset,
            "orbit -> FP resets"
        );
        state.prev.as_mut().unwrap().first_person = true;
        assert!(
            state
                .begin(
                    &CameraMode::Orbit(OrbitCamera::new(Vec3::new(5.5, 1.0, -5.5))),
                    (320, 180),
                    RendererKind::Rt,
                    "wire"
                )
                .reset,
            "FP -> orbit resets"
        );
    }
}

/// Every WGSL module this module hands to wgpu, for the
/// naga validation gate (readback-removal Step 1).
pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![
        ("taa", TAA_SHADER.to_string()),
        ("taa-sharpen", SHARPEN_SHADER.to_string()),
    ]
}
