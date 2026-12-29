//! Hardware ray-tracing pipeline renderer for CDDA Voxel.
//!
//! This crate implements the wgpu 31 ray-tracing *pipeline*
//! path (`create_ray_tracing_pipeline` /
//! `begin_ray_tracing_pass` / `trace_rays`): exposed voxel
//! faces become BLASes, one TLAS instance per chunk wraps
//! them, and ray-generation / closest-hit / miss shaders
//! trace primary rays plus shadow/AO rays.
//!
//! Since the readback-removal lane (2026-12-27) the whole
//! engine is on wgpu 31 (menu stack vendored in
//! `third-party/`) and this crate runs on the engine's
//! shared device through [`HwContext`]; the CPU readback
//! ring remains until Step 3 hands GPU textures to
//! composition. [`own_device_context`] is the standalone
//! form for gates/probes/one-shot renders.
//!
//! Default-on contract (Joey, 2026-12-14): exposed
//! alongside the software renderer, this path is on by
//! default — [`HwRtConfig::default`] has `enabled: true`.
//! The video-options toggle is the opt-out: with
//! `enabled: false`, [`render_voxel_world`] returns
//! [`HwRtError::Disabled`] before touching geometry or the
//! GPU. On adapters without the RT pipeline features it
//! returns [`HwRtError::Unsupported`] and the caller falls
//! back to the software 64-tree tracer, so default-on never
//! strands a machine without RT hardware. (This VM's
//! llvmpipe does expose the features in software, which is
//! how the gate tests trace for real; set
//! `CDDA_VOXEL_REQUIRE_HW_RT=1` to make their skips fail.)
//!
//! Textures and fine-prop models are at parity with the
//! software tracer's inputs (same `TextureSpec`, same fine
//! world at 1/32 scale; see docs/hw-rt-pipeline.md).

pub mod caps;
pub mod fsr;
pub mod geometry;
mod pipeline;
pub mod shader;

use std::fmt;

use treebuild::render::{AoShade, RtCamera};

pub use treebuild::render::AoShade as HwAoShade;
use treebuild::world::VoxelWorld;

pub use caps::{caps_from_inputs, fsr_dll_path, CapsInputs, FsrSupport, HwCaps};
pub use fsr::FsrMode;
pub use geometry::{geometry_from_world, geometry_from_worlds, FaceRecord, HwChunk, HwGeometry};
pub use pipeline::{
    install_device_lost_exit_handler, install_device_lost_handler, own_device_context, probe_caps,
    union_limits, HwContext, HwRtRenderer, REQUIRED_FEATURES,
};
/// The wgpu version this crate's GPU handles belong to
/// (the whole engine is on wgpu 31 since Step 1).
pub use wgpu;

/// `CDDA_VOXEL_REQUIRE_HW_RT=1` (readback-removal plan,
/// Step 0): the GPU gates' graceful `Unsupported` skips
/// become failures, so a green run proves hardware traces
/// actually ran instead of silently falling back. Set it on
/// llvmpipe (software RT pipelines) and on the RX 9070 XT;
/// leave it unset on adapters with no RT pipeline support.
pub fn require_hw_rt() -> bool {
    parse_require_hw_rt(std::env::var("CDDA_VOXEL_REQUIRE_HW_RT").ok().as_deref())
}

fn parse_require_hw_rt(value: Option<&str>) -> bool {
    matches!(value, Some("1") | Some("on") | Some("true"))
}

/// Caller-facing switch + shading inputs for the hardware path.
///
/// `enabled` is the video-menu toggle's eventual target; it
/// defaults to `true` (hardware path preferred, software
/// fallback on unsupported adapters) and the toggle is the
/// opt-out.
#[derive(Debug, Clone, PartialEq)]
pub struct HwRtConfig {
    /// Master switch. Default `true`; the video-options
    /// toggle turns it off.
    pub enabled: bool,
    /// Trace a shadow ray toward the sun from each primary hit.
    /// Silently inactive when the adapter's max ray recursion
    /// depth is below 2 (reported in [`HwRtStats::shadows_active`]).
    pub shadows: bool,
    /// Shade AO mode (RTAO spike 2026-12-15; three-way
    /// since the AO-modes lane): `RayTraced` traces 8
    /// fixed hemisphere AO rays per primary hit,
    /// `Occupancy` uses the precomputed per-face count
    /// (`face.data.w`, Base), `None` computes no shade AO
    /// (GTAO mode — the engine depth post pass owns AO).
    /// Default `RayTraced`. RTAO is silently inactive
    /// (occupancy fallback) when max ray recursion
    /// depth < 2 (same constraint as `shadows`); `None`
    /// holds regardless of recursion depth.
    pub ao: AoShade,
    /// Far distance for primary and shadow rays (grid units).
    pub max_distance: f32,
    /// Sky/GI uniforms, grid space — the same
    /// `lighting::SkyUniforms` block the SW tracer consumes
    /// (`to_grid_space` form; `neutral()` default, matching the
    /// SW no-sky path). Drives miss sky, hemisphere indirect,
    /// sun/moon direct + shadow, overcast collapse, interior
    /// floor (Option B composition, ported from SW shade()).
    pub sky: lighting::SkyUniforms,
    /// FSR upscaling mode. Default `Off` (Joey D1: off until
    /// toggled). When on, the renderer jitters the camera
    /// (Halton) and emits per-pixel motion vectors; the caller
    /// traces at `fsr_mode.render_size(display)` and upscales.
    pub fsr_mode: FsrMode,
    /// Temporal-AA jitter (TAA lane, 2026-12-16):
    /// `Some(offset)` jitters ray generation by this
    /// sub-pixel offset (pixels) and emits motion
    /// vectors, independent of FSR — TAA drives the
    /// same jitter/MV machinery FSR does, at native
    /// resolution. When `fsr_mode` is on, FSR's own
    /// jitter sequence wins and this is ignored (FSR
    /// accumulation owns the frame). `None` (default)
    /// is the unjittered frame, byte-identical.
    pub temporal_jitter: Option<[f32; 2]>,
    /// Declared local light emitters (headlights et al.), grid
    /// space — the same `lighting::EmitterUniforms` block the SW
    /// tracer consumes (`to_grid_space` form). Empty (default)
    /// renders byte-identically to the pre-emitter frame.
    pub emitters: lighting::EmitterUniforms,
    /// Black-unseen background policy (Joey, 2026-12-24):
    /// primary-miss classification. Default ForceSky —
    /// byte-identical legacy miss. Shadow/RTAO rays never
    /// read it.
    pub background: lighting::BackgroundPolicy,
    /// The classification grid for `background` (shared;
    /// the renderer uploads on version change). Empty
    /// default pairs with ForceSky.
    pub background_grid: std::sync::Arc<lighting::BackgroundGrid>,
    /// HDR frame (plan phase 2): colour output is linear
    /// `Rgba16Float` with highlights above 1.0 (one
    /// extended-sRGB decode at the final store). Default
    /// false — the SDR `Rgba8Unorm` frame, byte-identical.
    pub hdr: bool,
}

impl Default for HwRtConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            shadows: true,
            ao: AoShade::RayTraced,
            max_distance: 512.0,
            sky: lighting::SkyUniforms::neutral(),
            fsr_mode: FsrMode::Off,
            temporal_jitter: None,
            emitters: lighting::EmitterUniforms::empty(),
            background: lighting::BackgroundPolicy::default(),
            background_grid: std::sync::Arc::new(lighting::BackgroundGrid::empty(3.0)),
            hdr: false,
        }
    }
}

/// Camera in grid space, mirroring `treebuild::render::RtCamera`
/// (the engine converts world -> grid exactly once, as today).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HwRtCamera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub fov_y_deg: f32,
    pub aspect: f32,
}

impl From<RtCamera> for HwRtCamera {
    fn from(camera: RtCamera) -> Self {
        Self {
            eye: [camera.eye.x, camera.eye.y, camera.eye.z],
            target: [camera.target.x, camera.target.y, camera.target.z],
            fov_y_deg: camera.fov_y_deg,
            aspect: camera.aspect,
        }
    }
}

/// What the best Vulkan adapter on this machine offers the
/// hardware path. Returned by [`probe_support`], which only
/// enumerates adapters — it creates no device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwRtSupport {
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    /// `EXPERIMENTAL_RAY_TRACING_PIPELINES` present.
    pub ray_tracing_pipelines: bool,
    /// `EXPERIMENTAL_RAY_QUERY` present (acceleration-structure
    /// creation is gated on it in wgpu 31).
    pub ray_query: bool,
    /// `PRIMITIVE_INDEX` present (closest-hit face lookup).
    pub primitive_index: bool,
    pub max_ray_recursion_depth: u32,
}

impl HwRtSupport {
    /// All features the render path requires.
    pub fn is_supported(&self) -> bool {
        self.ray_tracing_pipelines && self.ray_query && self.primitive_index
    }
}

/// Per-render bookkeeping: scene size, adapter identity, and the
/// two wall times a PC run needs (BLAS/TLAS build vs trace +
/// readback). Wall time, not GPU timestamps.
#[derive(Debug, Clone, PartialEq)]
pub struct HwRtStats {
    pub cells: usize,
    pub faces: usize,
    pub triangles: usize,
    pub adapter_name: String,
    pub backend: String,
    pub blas_build_ms: f64,
    /// Chunk BLAS built fresh vs reused from the content-hash
    /// cache at renderer construction.
    pub chunks_built: usize,
    pub chunks_reused: usize,
    pub trace_ms: f64,
    pub shadows_active: bool,
    pub max_recursion_depth: u32,
}

/// One rendered frame as GPU handles on the context's
/// device (Step 3 GPU handover): the trace already
/// submitted on the shared queue ahead of composition, so
/// queue order is the only synchronization. Outputs are
/// allocated fresh per frame and owned by this frame —
/// valid while the caller holds them, no ring slot to
/// overwrite. There is no CPU pixel data; gates read back
/// through a test-only helper.
pub struct HwRtFrame {
    pub width: u32,
    pub height: u32,
    /// Device/queue the outputs live on (the shared engine
    /// device in production; clones are cheap handles).
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Rgba8Unorm storage texture, row-major pixels.
    pub color: wgpu::Texture,
    /// Linear ray distance per pixel (`max_distance` on
    /// miss) in a storage buffer — the same contract the
    /// software tracer's depth buffer carries, so the
    /// existing depth converters consume it unchanged.
    pub depth: wgpu::Buffer,
    /// The camera this frame was traced with — the current
    /// camera (the async ring and its one-frame lag are
    /// gone).
    pub camera: HwRtCamera,
    /// Per-pixel motion vectors in render-resolution
    /// pixels, `prev_pixel - curr_pixel` (Rg32Float
    /// texture; camera reprojection from depth, sky pixels
    /// reproject by rotation at max depth). Jitter-free
    /// (FSR slice 0): the current frame's sub-pixel jitter
    /// is subtracted in raygen, so a static camera yields
    /// MVs of ~0. Camera motion only; moving objects rely
    /// on the reactive mask in v1. `None` when neither FSR
    /// nor temporal (TAA) jitter is on.
    pub motion: Option<wgpu::Texture>,
    /// Per-pixel transparent-overlay alpha (R32Float
    /// texture; the nearer transparent surface's coverage,
    /// 0 where the opaque/cutout hit won) — the hwrt
    /// contribution to FSR's reactive mask, clamped to 0.9
    /// by the engine's convert pass. `None` with `motion`.
    pub reactive: Option<wgpu::Texture>,
    /// Sub-pixel jitter applied to this frame, in
    /// render-resolution pixels. `[0, 0]` when neither
    /// FSR nor temporal jitter is on.
    pub jitter: [f32; 2],
    /// FSR mode this frame was traced for.
    pub fsr_mode: FsrMode,
    /// Temporal history must be discarded for this frame
    /// (FSR/TAA `reset`): first frame of a renderer,
    /// resize, background flip, FSR mode change, or a
    /// software fallback frame presented in between
    /// (`HwRtRenderer::note_software_fallback`).
    pub reset: bool,
    pub stats: HwRtStats,
}

impl fmt::Debug for HwRtFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HwRtFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("camera", &self.camera)
            .field("motion", &self.motion.is_some())
            .field("reactive", &self.reactive.is_some())
            .field("jitter", &self.jitter)
            .field("fsr_mode", &self.fsr_mode)
            .field("reset", &self.reset)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HwRtError {
    /// `HwRtConfig::enabled` was false. Nothing was built,
    /// probed, or traced; the caller keeps the software path.
    Disabled,
    /// No Vulkan adapter, or the best one lacks the required
    /// experimental features. Caller falls back to software.
    Unsupported(String),
    /// The world produced no exposed faces.
    EmptyScene,
    /// Bad size/camera/config values, caught before any GPU work.
    InvalidInput(String),
    /// Adapter/device request failed.
    Device(String),
    /// A wgpu validation error was captured during the render.
    Validation(String),
    /// Output readback failed.
    Readback(String),
}

impl fmt::Display for HwRtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HwRtError::Disabled => {
                write!(
                    f,
                    "hardware RT pipeline is disabled (HwRtConfig::enabled = false)"
                )
            }
            HwRtError::Unsupported(msg) => write!(f, "hardware RT pipeline unsupported: {msg}"),
            HwRtError::EmptyScene => write!(f, "hardware RT pipeline: world has no exposed faces"),
            HwRtError::InvalidInput(msg) => write!(f, "hardware RT pipeline: invalid input: {msg}"),
            HwRtError::Device(msg) => write!(f, "hardware RT pipeline: device error: {msg}"),
            HwRtError::Validation(msg) => {
                write!(f, "hardware RT pipeline: validation error: {msg}")
            }
            HwRtError::Readback(msg) => write!(f, "hardware RT pipeline: readback failed: {msg}"),
        }
    }
}

impl std::error::Error for HwRtError {}

fn validate(config: &HwRtConfig, camera: &HwRtCamera, size: (u32, u32)) -> Result<(), HwRtError> {
    if size.0 == 0 || size.1 == 0 {
        return Err(HwRtError::InvalidInput(format!(
            "size must be non-zero, got {}x{}",
            size.0, size.1
        )));
    }
    let finite3 = |v: [f32; 3]| v.iter().all(|c| c.is_finite());
    if !finite3(camera.eye) || !finite3(camera.target) {
        return Err(HwRtError::InvalidInput(
            "camera eye/target not finite".into(),
        ));
    }
    if camera.eye == camera.target {
        return Err(HwRtError::InvalidInput("camera eye equals target".into()));
    }
    if !(camera.fov_y_deg.is_finite() && camera.fov_y_deg > 0.0 && camera.fov_y_deg < 180.0) {
        return Err(HwRtError::InvalidInput(format!(
            "fov_y_deg out of range: {}",
            camera.fov_y_deg
        )));
    }
    if !(camera.aspect.is_finite() && camera.aspect > 0.0) {
        return Err(HwRtError::InvalidInput(format!(
            "aspect out of range: {}",
            camera.aspect
        )));
    }
    if !(config.max_distance.is_finite() && config.max_distance > 0.0) {
        return Err(HwRtError::InvalidInput(format!(
            "max_distance out of range: {}",
            config.max_distance
        )));
    }
    Ok(())
}

/// Enumerate Vulkan adapters and report what the best one offers.
/// Creates no device and traces nothing; safe to call for a
/// video-menu "supported?" check once the toggle exists.
pub fn probe_support() -> Result<HwRtSupport, HwRtError> {
    pipeline::probe_support()
}

/// Render `world` through the hardware RT pipeline.
///
/// Refuses with [`HwRtError::Disabled`] when the caller opted
/// out (`config.enabled == false`) — that check runs before
/// geometry extraction or any GPU contact. When enabled but
/// the adapter cannot run RT
/// pipelines, returns [`HwRtError::Unsupported`] for the caller
/// to fall back to the software tracer.
pub fn render_voxel_world(
    config: &HwRtConfig,
    world: &VoxelWorld,
    camera: &HwRtCamera,
    size: (u32, u32),
) -> Result<HwRtFrame, HwRtError> {
    render_voxel_scene(config, world, None, None, 3.0, camera, size)
}

/// Render a full scene through the hardware RT pipeline: the
/// coarse world plus the fine (prop) world at 1/32 scale, with
/// the software tracer's texture spec driving albedo
/// (`level_blocks` is the side-face v span, the scene scale's
/// blocks-per-z-level). This is the engine's live-path entry;
/// [`render_voxel_world`] is the coarse-only form.
#[allow(clippy::too_many_arguments)]
pub fn render_voxel_scene(
    config: &HwRtConfig,
    coarse: &VoxelWorld,
    fine: Option<&VoxelWorld>,
    spec: Option<&treebuild::render::TextureSpec>,
    level_blocks: f32,
    camera: &HwRtCamera,
    size: (u32, u32),
) -> Result<HwRtFrame, HwRtError> {
    if !config.enabled {
        return Err(HwRtError::Disabled);
    }
    validate(config, camera, size)?;
    if !(level_blocks.is_finite() && level_blocks > 0.0) {
        return Err(HwRtError::InvalidInput(format!(
            "level_blocks out of range: {level_blocks}"
        )));
    }
    let geometry = geometry_from_worlds(coarse, fine);
    if geometry.is_empty() {
        return Err(HwRtError::EmptyScene);
    }
    // One-shot form: a fresh own-device context per call
    // (pipeline compile included). The live engine path
    // holds an HwContext on the shared device instead.
    let context = own_device_context()?;
    pipeline::render(context, config, &geometry, spec, level_blocks, camera, size)
}

/// Build a persistent [`HwRtRenderer`] for a scene on
/// `context`'s device: geometry extraction, BLAS build, and
/// texture upload happen here, once; frames through it are
/// GPU work plus readback (until Step 3 removes it).
pub fn renderer_for_scene(
    context: std::sync::Arc<HwContext>,
    coarse: &VoxelWorld,
    fine: Option<&VoxelWorld>,
    spec: Option<&treebuild::render::TextureSpec>,
    level_blocks: f32,
) -> Result<HwRtRenderer, HwRtError> {
    if !(level_blocks.is_finite() && level_blocks > 0.0) {
        return Err(HwRtError::InvalidInput(format!(
            "level_blocks out of range: {level_blocks}"
        )));
    }
    let geometry = geometry_from_worlds(coarse, fine);
    if geometry.is_empty() {
        return Err(HwRtError::EmptyScene);
    }
    HwRtRenderer::new(context, &geometry, spec, level_blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use treebuild::world::VoxelCell;

    fn camera() -> HwRtCamera {
        HwRtCamera {
            eye: [-4.0, -4.0, 4.0],
            target: [0.5, 0.5, 0.5],
            fov_y_deg: 60.0,
            aspect: 1.0,
        }
    }

    fn world() -> VoxelWorld {
        let mut world = VoxelWorld::new();
        world.set([0, 0, 0], VoxelCell::new([1.0, 0.0, 0.0], 1));
        world
    }

    #[test]
    fn default_config_is_enabled() {
        assert!(HwRtConfig::default().enabled);
    }

    #[test]
    fn require_hw_rt_parses_only_affirmative_values() {
        assert!(parse_require_hw_rt(Some("1")));
        assert!(parse_require_hw_rt(Some("on")));
        assert!(parse_require_hw_rt(Some("true")));
        assert!(!parse_require_hw_rt(Some("0")));
        assert!(!parse_require_hw_rt(Some("off")));
        assert!(!parse_require_hw_rt(Some("banana")));
        assert!(!parse_require_hw_rt(None));
    }

    #[test]
    fn disabled_render_refuses_before_any_work() {
        // Even with an empty world and a degenerate size, the
        // disabled check wins: no geometry, no GPU probe.
        let config = HwRtConfig {
            enabled: false,
            ..Default::default()
        };
        let err = render_voxel_world(&config, &VoxelWorld::new(), &camera(), (0, 0)).unwrap_err();
        assert_eq!(err, HwRtError::Disabled);
    }

    #[test]
    fn enabled_render_validates_input() {
        let config = HwRtConfig {
            enabled: true,
            ..Default::default()
        };
        let err = render_voxel_world(&config, &world(), &camera(), (0, 8)).unwrap_err();
        assert!(matches!(err, HwRtError::InvalidInput(_)), "{err}");
    }

    #[test]
    fn enabled_render_rejects_empty_world() {
        let config = HwRtConfig {
            enabled: true,
            ..Default::default()
        };
        let err = render_voxel_world(&config, &VoxelWorld::new(), &camera(), (8, 8)).unwrap_err();
        assert_eq!(err, HwRtError::EmptyScene);
    }
}
