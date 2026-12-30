//! Headless capture mode (Phase 2 deliverable, plan §5/§7, test 2.10).
//!
//! Offscreen wgpu rendering with no window, no surface, and no event
//! loop: `Instance`/`Adapter`/`Device` with `compatible_surface: None`,
//! then the shared live frame (`frame::render_frame` — the same
//! composition the windowed app presents) into an offscreen
//! `Rgba8UnormSrgb` texture, read back, and written as a PNG.
//!
//! On a machine with no wgpu adapter this returns
//! `CaptureError::NoAdapter` — a named, clean failure. It never panics
//! and never writes a blank PNG presented as a pass.

use std::fmt;
use std::path::PathBuf;

/// Which renderer a capture uses (Phase 2c added the ray-traced
/// path; raster remains the default — see docs/phase2c-rt.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererKind {
    Raster,
    Rt,
}

impl RendererKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "raster" => Some(RendererKind::Raster),
            "rt" => Some(RendererKind::Rt),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            RendererKind::Raster => "raster",
            RendererKind::Rt => "rt",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CaptureArgs {
    /// Scene source: "stub-house" (the Phase 2 fixture) or
    /// "sample-scene" (the 24x24 yard + house sample world).
    /// Ignored as a world source when `wire` is seated (the
    /// name still keys fixture companion lookups, which the
    /// wire branch does not consult).
    pub snapshot: String,
    /// Wire-fed scene source (Phase 11 follow-up, Lane A): a
    /// world built from a server's `TileDefs` + `Snapshot`
    /// (and, for a live session, its delta-fed state) instead
    /// of a fixture name. `Some` = both renderer paths prepare
    /// from the wire map; the fixture dispatch is untouched
    /// when `None`, byte-for-byte. Companions seat as usual:
    /// `lighting` / `vehicles` apply to the wire world exactly
    /// as to a fixture world; `textures`, `effects` and the
    /// Phase 9 fixture prop scenes are fixture-keyed and are
    /// not consulted for a wire world. Since Lane G the wire
    /// scene itself can carry a furniture prop scene
    /// (`WireScene::props`, derived from the snapshot through
    /// the voxelizer model table), which both renderer paths
    /// stamp — that is the wire world's own prop seating, not
    /// the fixture one.
    pub wire: Option<crate::wire::WireScene>,
    /// Renderer selection (Phase 2c).
    pub renderer: RendererKind,
    /// Voxelizer output directory for RT textures (Phase 5
    /// hookup). `None` = flat-color RT rendering.
    pub textures: Option<std::path::PathBuf>,
    /// Voxelizer `effects.json` for the Phase 2g.1 fx wiring:
    /// field volumes + the HD-2D post stack over the fake-house
    /// field scene. `None` (and no `effects_defs`) = the pre-2g
    /// render, byte-for-byte.
    pub effects: Option<std::path::PathBuf>,
    /// Effect defs supplied directly (tests); takes precedence
    /// over `effects` when both are set.
    pub effects_defs: Option<Vec<fx::effect::EffectDef>>,
    /// Draw the field volumes (only meaningful with effects).
    pub fx_fields: bool,
    /// Run the post stack (only meaningful with effects).
    pub fx_post: bool,
    /// Animation time for the field shader, pinned so captures
    /// are deterministic (the fx harness pins 1.25 s too).
    pub fx_time: f32,
    /// Follow-target tile coords (x = east, y = south).
    pub camera_target: (f32, f32),
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    /// First-person camera (plan Phase 0): `Some` renders the
    /// frame from this eye-level camera instead of the orbit
    /// fields above (`frame::capture_camera_mode` derives the
    /// `CameraMode`; the orbit fields still seat the
    /// camera-target-derived companions — background tile,
    /// emitter selection — and whoever seats `fp` seats
    /// `camera_target` to the FP tile to match). `None` = the
    /// orbit frame, byte-identical to the pre-Phase-0 frame.
    pub fp: Option<crate::camera::FirstPersonCamera>,
    /// First-person scene policy's player tile (plan Phase 1):
    /// seated with `fp` by whoever knows the tile — captures
    /// seat the `--fp` tile, the live loop (Phase 3) the
    /// actual player tile. `None` with `fp` seated derives
    /// the tile from the anchor + cutaway seating
    /// (`scene_policy::ScenePolicy::from_fp`).
    pub fp_player_tile: Option<[i32; 3]>,
    pub size: (u32, u32),
    /// Stage A internal resolution: when > 1, the frame is
    /// composed at `size / render_scale` and integer-upscaled with
    /// nearest filtering into the full-size output (the
    /// PresentBlit pass), for a consistent texel density and the
    /// deliberate pixel look. 1 = render at full size (the
    /// pre-Stage-A behavior, byte-for-byte). Sizes should be
    /// multiples of the scale for an exact integer upscale.
    pub render_scale: u32,
    /// FSR upscaling mode (dispatch plan slice 1). Default
    /// `Off` (Joey D1, 2026-12-14: off until toggled). When
    /// on, the world + overlays compose at
    /// `fsr_mode.render_size(size)`, FSR (pass-through bilinear
    /// until slice 3 dispatch) upscales to `size`, and post/UI
    /// run at `size` (D1=A). FSR on forces `render_scale = 1`
    /// (D4=A: the two internal-resolution paths never stack).
    /// `CDDA_VOXEL_FSR` in the environment overrides this field
    /// (env first, until the slice-4 Options row exists).
    /// FSR is hw-RT-only: raster or software-tracer frames fall
    /// back to native resolution, logged once.
    pub fsr_mode: hwrt::FsrMode,
    /// Stage F proof mode (`--macro-debug-height`): render macro
    /// materials' top faces as their height-layer grayscale
    /// instead of color, in both renderers. Off = normal render.
    pub macro_debug_height: bool,
    pub out: PathBuf,
    /// Player z for the cutaway (levels <= this z are drawn).
    pub cutaway_z: i32,
    /// Phase 2h.3: lighting scene (game light grid + environment)
    /// for the visibility mask + bake. `None` = the pre-2h
    /// unlit render, byte-for-byte.
    pub lighting: Option<crate::frame::LightingScene>,
    /// Phase 10 (§6): sky scene (game environment + clock) the
    /// frame's `SkyUniforms` are evaluated from — the raster sky
    /// pass + GI (slice 10.3) and the RT sky/GI (slice 10.4) both
    /// read this one field. `None` = the §6 neutral default
    /// (`SkyUniforms::neutral()`): legacy background stops and
    /// legacy-equivalent GI, so pre-Phase-10 captures keep their
    /// geometry shading byte-for-byte.
    pub sky: Option<crate::frame::SkyScene>,
    /// Addendum 11 (emitter prototype): the frame's declared
    /// local light emitters — fixture data only, no wire/protocol
    /// change. Both renderer paths read this one field (the
    /// raster converts it to mesher world space, the RT path to
    /// grid space, at the upload site). `None` = the empty
    /// emitter set: byte-for-byte the pre-Addendum-11 frame.
    pub emitters: Option<crate::frame::EmitterScene>,
    /// Addendum 11 live wiring (Joey option C, 2026-12-26):
    /// emitters declared over the wire (Snapshot/Delta
    /// `emitters`), converted to game space by the wire scene
    /// and seated by the live consumers every publish. Empty
    /// = none declared. Transported only when
    /// `live_emitters_enabled` — the toggle gates the live
    /// set, never the `--emitters` fixture above.
    pub live_emitters: Vec<lighting::Emitter>,
    /// Live-emitters toggle value for this frame (settings +
    /// `CDDA_VOXEL_LIVE_EMITTERS` env above it; default ON,
    /// Joey's explicit exception 2026-12-26 — see
    /// `video::VideoSettings::live_emitters`).
    /// `render_frame` is pure in this field.
    pub live_emitters_enabled: bool,
    /// Wall panels (fine walls) seating value for this
    /// frame (menu setting + `CDDA_VOXEL_WALL_LINE` env
    /// above it; default OFF, D8 — see
    /// `video::VideoSettings::wall_panels`). Seated by
    /// the live loop from the video settings and by
    /// headless capture from `--wall-panels` / env.
    /// `render_frame` is pure in this field: raster and
    /// RT wire seating both read it, never the env.
    pub wall_panels: bool,
    /// Wall-line distance LOD for this frame (perf
    /// programme 2026-12-29): radius + hysteresis
    /// previous fine set, seated by the caller via
    /// `scene_prep::wall_lod_seat` (env
    /// `CDDA_VOXEL_WALL_LINE_LOD`, AD radius 16, only
    /// inside `wall_panels`). `None` = full fine.
    /// `render_frame` is pure in this field; the new
    /// fine set returns in
    /// `FrameOutcome::wall_lod_fine_set` for the live
    /// loop to feed back.
    pub wall_lod: Option<crate::scene_prep::WallLod>,
    /// Volumetric fog (plan 2026-12-26, slice 1):
    /// default Off = byte-identical frame (plan D3).
    /// Seated by `--fog` / `CDDA_VOXEL_FOG` in `main`;
    /// `render_frame` is pure in this field.
    pub fog: crate::fog::FogSettings,
    /// Phase 2h.2: billboard scene drawn between the fields and
    /// the post. `None` = no billboard pass.
    pub billboards: Option<crate::frame::BillboardScene>,
    /// Phase 2h.4: prepared UI frame composited last, over the
    /// post-processed world. `None` = no UI pass.
    pub ui: Option<crate::frame::UiPrepared>,
    /// Slice 1B retry: a Blitz-rendered menu texture composited
    /// last, over the post-processed world. Slice 8: seating
    /// this (or `blitz_hud`) SUPPRESSES the sim grid UI — in
    /// Modern the sim publishes data, never pixels, and no
    /// sim-drawn grid/sidebar/log composites under a Blitz
    /// menu or HUD (Joey's rule). Classic (neither seated)
    /// draws the grid exactly as before. `None` = no Blitz
    /// menu pass. The texture must be in the ui-share
    /// `FORMAT`.
    pub blitz_ui: Option<crate::frame::BlitzUiFrame>,
    /// Slice 8: a Blitz-rendered Modern HUD texture (sidebar
    /// + message log from the `HudView` payload), composited
    /// over the world and under `blitz_ui`. Seating it
    /// suppresses the sim grid UI, as `blitz_ui` does.
    /// `None` = no HUD pass (Classic).
    pub blitz_hud: Option<crate::frame::BlitzUiFrame>,
    /// HW RT context on the shared device (Step 2 of the
    /// readback-removal plan), seated by whoever created
    /// the device (`gpu::create_device` callers: windowed
    /// loop, headless capture, gates). `None` = plain
    /// device / no context seated; the HW path then builds
    /// a temporary context on the frame's device if it can,
    /// else falls back to software. Not part of the scene
    /// cache key (it does not change the scene).
    pub hw_context: Option<std::sync::Arc<hwrt::HwContext>>,
    /// Slice 1B retry: request a Blitz menu render for this
    /// capture (`--blitz-menu options`): `run_capture` stages
    /// the named menu in a live sim world and, since slice
    /// 8b, seats HUD + menu from the live publish payloads
    /// (`blitz_hud` under `blitz_ui`) before composing.
    /// `None` = no Blitz menu. Unknown names are a CLI
    /// error in `main.rs`.
    pub blitz_menu: Option<String>,
    /// Look-cursor marker (2026-11-30): the tile the sim's
    /// look-around cursor sits on, drawn as a translucent
    /// highlight box + edge outline between billboards and
    /// post (`engine::cursor`). Seated in the live loop from
    /// the prepared UI frame's `look_cursor`; `None` = no
    /// marker, byte-for-byte the pre-cursor frame.
    pub look_cursor: Option<[i32; 3]>,
    /// Phase 8 wiring: vehicles stamped into the world pass as
    /// blocks (their exported absolute part positions, verbatim).
    /// `None` = the pre-wiring render, byte-for-byte.
    pub vehicles: Option<crate::frame::VehicleScene>,
    /// Phase 8 wiring: transient emitters (animations /
    /// projectiles from `Effects` messages) drawn in the fields
    /// pass through the fx shader classes. `None` = no emitters.
    pub transients: Option<crate::frame::TransientScene>,
    /// Phase 9 slice 2 rollout (9.10): enable fine prop
    /// stamping (`--fine-props`). When true and `props` is
    /// `None`, the frame uses `frame::PropScene::fixture`
    /// for the snapshot. When `props` is `Some`, that scene
    /// is used regardless of this flag.
    /// D3-A (2026-12-01, Joey: "Fine props should always be
    /// on"): for TEXTURED captures the fixture scene seats
    /// whether or not this flag is set — the flag is a
    /// no-op there and remains accepted by the CLI. It
    /// keeps its old meaning only for untextured (palette)
    /// captures, whose named gate scenes select props
    /// explicitly through it.
    pub fine_props: bool,
    /// Phase 9 slice 2: an explicit prop scene (models +
    /// placements) to stamp into the raster world pass.
    /// `None` = no props unless `fine_props` selects the
    /// snapshot's fixture scene.
    pub props: Option<crate::frame::PropScene>,
    /// Ambient-occlusion mode (AO-modes lane, 2026-12-15):
    /// the Video-options row's engine-confirmed value,
    /// seated by the live loop from the video settings
    /// (env override above it) and by headless capture
    /// from the env/default. `render_frame` is pure in
    /// this field — it never reads the env itself.
    /// Default `RayTraced` (assistant default: goldens do
    /// not move).
    pub ao_mode: crate::video::AoMode,
    /// Whether `ao_mode` came from an explicit env/CLI
    /// override (`CDDA_VOXEL_AO` > legacy `CDDA_VOXEL_RTAO`
    /// > `--ao`) rather than the Video Options row /
    /// default, seated by whoever resolved it. First-person
    /// replaces GTAO with RTAO (plan Phase 2 item 5) but an
    /// explicit override still wins (`crate::fp_effects`);
    /// `render_frame` is pure in this field.
    pub ao_env_override: bool,
    /// Anti-aliasing mode (TAA lane, 2026-12-16): the
    /// Video-options row's engine-confirmed value,
    /// seated by the live loop from the video settings
    /// and by headless capture from `--aa`. Default
    /// `Off` — the pre-lane frame, byte-identical.
    /// `render_frame` is pure in this field.
    pub aa_mode: crate::video::AaMode,
    /// Headless accumulation frames (TAA lane): render
    /// this many consecutive frames through one
    /// scratch/history and capture the last, so a TAA
    /// capture converges deterministically. 1 = the
    /// single-frame capture, as before.
    pub aa_frames: u32,
    /// Black-unseen background policy (Joey, 2026-12-24):
    /// sky is for lighting and for a player outside; unseen
    /// space reads as black tiles. Live seating
    /// (`main::sync_frame_args`, `client::capture_args_with`)
    /// sets `Auto` from the actual player tile + the game's
    /// outside verdict, always on, no menu toggle (D7).
    /// Fixtures default `ForceSky` (D5) so showcase/golden
    /// captures keep the legacy sky; `--background
    /// auto|sky|black` overrides the mode for captures.
    pub background: lighting::BackgroundPolicy,
    /// Pre-derived classification grid for `background`,
    /// seated by the live loop on each publish so the
    /// per-frame path does not rebuild it (slice-5 perf:
    /// full-bubble build is milliseconds even clipped).
    /// `None` = derive in `frame::background_for` (one-shot
    /// captures, fixtures).
    pub background_grid: Option<std::sync::Arc<lighting::BackgroundGrid>>,
    /// Wall cutaway (Joey, 2026-12-24, D7=A): the Video
    /// options toggle's engine-confirmed value, default ON.
    /// Seated by the live loop from the video settings (env
    /// override above it) and by headless capture from
    /// `--wall-cutaway` / env. `render_frame` is pure in
    /// this field.
    pub wall_cutaway: bool,
    /// Cardinal signs toward the camera eye in grid space
    /// (`cutaway::eye_dir_for_yaw`), seated with quadrant
    /// hysteresis by the windowed loop so orbiting across a
    /// cardinal boundary rebuilds the scene once, not per
    /// frame. Default NE, the yaw-45 default view.
    pub wall_eye_dir: [i32; 2],
    /// HDR output (plan 2026-12-28): the composed scene
    /// texture's format, threaded through every pass that
    /// targets it (world, GTAO, fog composite, fields,
    /// billboards, effect quads, look cursor, post,
    /// upscale, UI). `Rgba8UnormSrgb`
    /// (`render::CAPTURE_FORMAT`, the default) is the SDR
    /// frame, byte-identical to the pre-HDR composition;
    /// `Rgba16Float` is the HDR frame (linear values,
    /// highlights above 1.0). Seated by the live loop from
    /// the surface choice and by headless capture from
    /// `--hdr`; `render_frame` is pure in this field.
    /// Source textures (atlases, texture arrays, the
    /// Blitz menu texture) never take this format.
    pub scene_format: wgpu::TextureFormat,
    /// Display headroom for the HDR output pass (phase 3),
    /// seated live. 0.0 (default) = no output pass
    /// (offscreen HDR keeps raw highlights). Live >= 1.
    pub hdr_headroom: f32,
    /// Phase 4 debug pattern replaces the world frame
    /// (still through output roll-off + UI + present).
    pub hdr_test_pattern: bool,
    /// F1 E3 pre-world void: a live session with no wire world
    /// yet (fork main menu / chargen before TileDefs+Snapshot)
    /// renders the menu/grid over black instead of the default
    /// stub-house fixture. Seated by the live loop while
    /// `wire` is None; ignored once a wire world exists.
    /// Default false = fixture frame byte-identical.
    pub pre_world_void: bool,
    /// Held-item viewmodel (Joey's held-item plan v1): the
    /// "Show held item" Options row's engine-confirmed
    /// value, seated by the live loop from the video
    /// settings (env override above it). FP only; orbit
    /// never draws it. Default true [AD: plan intent,
    /// default ON in FP].
    pub show_held_item: bool,
}

impl CaptureArgs {
    /// This frame is the HDR frame (linear `Rgba16Float`
    /// scene; see `crate::hdr`).
    pub fn hdr(&self) -> bool {
        crate::hdr::is_hdr(self.scene_format)
    }

    /// This frame's scene-build policy (plan Phase 1): orbit
    /// unless an FP camera is seated. Heading/pitch are not
    /// part of it — turning never rebuilds the scene.
    pub fn scene_policy(&self) -> crate::scene_policy::ScenePolicy {
        crate::scene_policy::ScenePolicy::from_fp(self.fp, self.fp_player_tile, self.cutaway_z)
    }

    /// The AO mode this frame renders with: FP replaces
    /// GTAO with RTAO unless explicitly overridden (plan
    /// Phase 2 item 5, `crate::fp_effects`).
    pub fn effective_ao_mode(&self) -> crate::video::AoMode {
        crate::fp_effects::effective_ao_mode(
            self.fp.is_some(),
            self.ao_mode,
            self.ao_env_override,
        )
    }

    /// Whether volumetric fog runs this frame: forced off
    /// in FP (plan Phase 2 item 4, `crate::fp_effects`).
    pub fn fog_enabled(&self) -> bool {
        crate::fp_effects::fog_enabled(self.fp.is_some(), self.fog.mode)
    }
}

impl Default for CaptureArgs {
    fn default() -> Self {
        Self {
            snapshot: "stub-house".to_string(),
            wire: None,
            renderer: RendererKind::Raster,
            textures: None,
            effects: None,
            effects_defs: None,
            fx_fields: true,
            fx_post: true,
            fx_time: 1.25,
            camera_target: (6.0, 6.0),
            yaw_deg: 45.0,
            pitch_deg: 45.0,
            distance: 28.0,
            fp: None,
            fp_player_tile: None,
            size: (1280, 720),
            render_scale: 1,
            fsr_mode: hwrt::FsrMode::Off,
            macro_debug_height: false,
            out: PathBuf::from("captures/house.png"),
            cutaway_z: 1,
            lighting: None,
            sky: None,
            emitters: None,
            live_emitters: Vec::new(),
            live_emitters_enabled: false,
            wall_panels: false,
            wall_lod: None,
            fog: crate::fog::FogSettings::default(),
            billboards: None,
            ui: None,
            blitz_ui: None,
            hw_context: None,
            blitz_hud: None,
            blitz_menu: None,
            look_cursor: None,
            vehicles: None,
            transients: None,
            fine_props: false,
            props: None,
            ao_mode: crate::video::AoMode::RayTraced,
            ao_env_override: false,
            aa_mode: crate::video::AaMode::Off,
            aa_frames: 1,
            background: lighting::BackgroundPolicy::default(),
            background_grid: None,
            wall_cutaway: true,
            wall_eye_dir: [1, -1],
            scene_format: wgpu::TextureFormat::Rgba8UnormSrgb,
            hdr_headroom: 0.0,
            hdr_test_pattern: false,
            pre_world_void: false,
            show_held_item: true,
        }
    }
}

#[derive(Debug)]
pub enum CaptureError {
    NoAdapter,
    UnsupportedSnapshot(String),
    Device(String),
    Readback(String),
    Io(std::io::Error),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::NoAdapter => {
                write!(f, "headless-capture: no wgpu adapter available")
            }
            CaptureError::UnsupportedSnapshot(s) => write!(
                f,
                "headless-capture: unsupported --snapshot source '{s}' (supports 'stub-house' and 'sample-scene')"
            ),
            CaptureError::Device(e) => write!(f, "headless-capture: device error: {e}"),
            CaptureError::Readback(e) => {
                write!(f, "headless-capture: readback error: {e}")
            }
            CaptureError::Io(e) => write!(f, "headless-capture: io error: {e}"),
        }
    }
}

impl std::error::Error for CaptureError {}

impl From<std::io::Error> for CaptureError {
    fn from(e: std::io::Error) -> Self {
        CaptureError::Io(e)
    }
}

/// Outcome of a successful capture.
#[derive(Debug, Clone)]
pub struct CaptureOutcome {
    pub out: PathBuf,
    pub size: (u32, u32),
    /// Raster: mesh quads drawn. RT: tree leaves (voxels) traced.
    pub quads: usize,
    /// RT only (0 / 0.0 on the raster path): tree nodes,
    /// tree-build time in ms, and chunks the slice-2 frustum
    /// prune removed (D7).
    pub rt_nodes: usize,
    pub rt_build_ms: f64,
    pub rt_culled_chunks: usize,
    pub distinct_colors: usize,
    /// HDR captures only: the float readback's maximum RGB
    /// channel and how many pixels hold a channel above
    /// reference white (1.0). `None` on the SDR path. The
    /// PNG written is the 8-bit sRGB encode (clamped), so
    /// these numbers are the highlight evidence a PNG
    /// cannot show.
    pub hdr_max_rgb: Option<f32>,
    pub hdr_pixels_over_white: Option<usize>,
}

/// Save a capture image to `args.out` (creating parent dirs).
fn save_capture(args: &CaptureArgs, img: &image::RgbaImage) -> Result<(), CaptureError> {
    if let Some(parent) = args.out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    img.save(&args.out)
        .map_err(|e| CaptureError::Io(std::io::Error::new(std::io::ErrorKind::Other, e)))?;
    Ok(())
}

/// Run one headless capture. Synchronous (pollster drives the futures).
///
/// Phase 2h: the capture is the live frame loop read back —
/// `frame::render_frame` composes world → fields → billboards →
/// post → UI into one offscreen texture (the same function the
/// windowed app presents), and the PNG is that texture. Before
/// 2h this function held its own copy of the composition; the
/// golden harness (2g.3) pins that the delegation is
/// byte-stable for the pre-2h scenes.
pub fn run_capture(args: &CaptureArgs) -> Result<CaptureOutcome, CaptureError> {
    if args.wire.is_none() && args.snapshot != "stub-house" && args.snapshot != "sample-scene" {
        return Err(CaptureError::UnsupportedSnapshot(args.snapshot.clone()));
    }
    pollster::block_on(run_capture_async(args))
}

async fn run_capture_async(args: &CaptureArgs) -> Result<CaptureOutcome, CaptureError> {
    let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
    instance_desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(instance_desc);
    // Shared device (Step 2): RT features + union limits
    // when the adapter offers them, plain-device retry
    // otherwise; the HW context seats into the frame args.
    let gpu = crate::gpu::create_device(&instance, None, "headless-capture-device")
        .ok_or(CaptureError::NoAdapter)?;
    let crate::gpu::GpuDevice {
        adapter,
        device,
        queue,
        hw_context,
        rt_device: _,
    } = gpu;

    // Slice 1B retry (`--blitz-menu options`): build the named
    // menu's document from a live sim world, render it on the
    // capture device, and seat the texture for the UI stage. The
    // render happens here — after device creation, before the
    // frame composes — so the capture is the real composition.
    let mut args = args.clone();
    args.hw_context = hw_context;
    if let Some(name) = args.blitz_menu.clone() {
        // Slice 8b: the staging goes through the live
        // publish path, so a Modern menu capture seats
        // the HUD under the menu exactly as the live loop
        // does (either suppresses the sim grid).
        let (menu_frame, hud_frame) = crate::blitz_menu::render_menu_frame(
            &instance,
            &adapter,
            &device,
            &queue,
            &name,
            args.size,
        )
        .map_err(CaptureError::Device)?;
        if menu_frame.is_some() {
            args.blitz_ui = menu_frame;
        }
        if hud_frame.is_some() {
            args.blitz_hud = hud_frame;
        }
    }
    let args = &args;

    // TAA lane: accumulation captures render consecutive
    // frames through one scratch (TAA history) + RT scene
    // cache and keep the last — deterministic convergence
    // for gates/captures. One frame is the old path.
    let frame = if args.aa_frames > 1 {
        let mut scratch = crate::frame::FrameScratch::new();
        let mut rt_cache = None;
        let mut last = None;
        for _ in 0..args.aa_frames {
            last = Some(crate::frame::render_frame_with_rt_cache(
                &device,
                &queue,
                args,
                &mut rt_cache,
                Some(&mut scratch),
            )?);
        }
        last.expect("aa_frames > 1 renders at least once")
    } else {
        crate::frame::render_frame(&device, &queue, args)?
    };
    if args.hdr() {
        // Offscreen HDR capture (plan phase 2): float
        // readback, PNG is the clamped 8-bit encode, the
        // outcome carries the >1.0 evidence numerically.
        let pixels =
            crate::frame::readback_rgba_f32(&device, &queue, &frame.texture, frame.size)?;
        let mut max_rgb = 0.0f32;
        let mut over_white = 0usize;
        let mut bytes = Vec::with_capacity(pixels.len() * 4);
        for px in &pixels {
            max_rgb = max_rgb.max(px[0]).max(px[1]).max(px[2]);
            if px[0] > 1.0 || px[1] > 1.0 || px[2] > 1.0 {
                over_white += 1;
            }
            bytes.push(crate::hdr::encode_u8(px[0]));
            bytes.push(crate::hdr::encode_u8(px[1]));
            bytes.push(crate::hdr::encode_u8(px[2]));
            bytes.push((px[3].clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        let distinct: std::collections::HashSet<[u8; 4]> = bytes
            .chunks_exact(4)
            .map(|c| [c[0], c[1], c[2], c[3]])
            .collect();
        let img = image::RgbaImage::from_raw(frame.size.0, frame.size.1, bytes)
            .ok_or_else(|| CaptureError::Readback("pixel buffer size mismatch".into()))?;
        save_capture(args, &img)?;
        return Ok(CaptureOutcome {
            out: args.out.clone(),
            size: frame.size,
            quads: frame.quads,
            rt_nodes: frame.rt_nodes,
            rt_build_ms: frame.rt_build_ms,
            rt_culled_chunks: frame.rt_culled_chunks,
            distinct_colors: distinct.len(),
            hdr_max_rgb: Some(max_rgb),
            hdr_pixels_over_white: Some(over_white),
        });
    }
    let (img, distinct) = crate::frame::readback_rgba(&device, &queue, &frame.texture, frame.size)?;
    save_capture(args, &img)?;
    Ok(CaptureOutcome {
        out: args.out.clone(),
        size: frame.size,
        quads: frame.quads,
        rt_nodes: frame.rt_nodes,
        rt_build_ms: frame.rt_build_ms,
        rt_culled_chunks: frame.rt_culled_chunks,
        distinct_colors: distinct,
        hdr_max_rgb: None,
        hdr_pixels_over_white: None,
    })
}
