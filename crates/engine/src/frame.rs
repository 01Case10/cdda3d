//! Phase 2h: the live frame loop — ONE offscreen composition
//! shared by the windowed app and the headless capture path.
//!
//! Every rendering layer landed as its own gated crate (world
//! raster/RT, fx field volumes + HD-2D post, billboards, the
//! lighting bake, UI compositing) but they had never shared a
//! frame: the windowed app drew the Phase 2 world alone, and the
//! capture path composed world → fields → post with no billboards,
//! no lighting, no UI. [`render_frame`] is the single composition
//! both paths now run, in the canonical order fixed by the Phase
//! 2g/4/6/7 records:
//!
//! **world → fields → billboards → post → UI**
//! (plus, in GTAO mode, the GTAO pass immediately after
//! world — see below)
//!
//! - *world*: raster meshes (`scene_prep`, optionally light-baked
//!   per Phase 7 §12) or the Sparse-Voxel-64Tree tracer
//!   (`rt::render_rt_frame`, optionally visibility-filtered).
//! - *gtao*: the depth-only GTAO post pass (AO-modes lane,
//!   `crate::gtao`), only in GTAO mode, immediately after
//!   world and before fields/billboards/fx so sprite quads
//!   do not halo. Conditional like effect quads: not in
//!   [`FRAME_ORDER`], recorded in `FrameStats::passes` in
//!   canonical position when it runs.
//! - *fields*: the fx soft-particle field pass (2g.1), depth-tested
//!   against the world depth (for RT, the converted projected
//!   depth).
//! - *effect quads*: the fx oriented-quad pass (slice 4) — melee
//!   slashes + projectile streaks as camera-facing quads, after
//!   billboards, before post, depth-tested against the same
//!   depth. A conditional overlay pass: it runs only when a
//!   transient scene seats oriented emitters, and records
//!   itself in `FrameStats::passes` in canonical position.
//! - *billboards*: `billboard::render::BillboardPass` (Phase 6),
//!   shadows then sprites, depth-tested against the same depth,
//!   projected with the *world* camera via
//!   `prepare_with_view_proj`.
//! - *held item*: the FP viewmodel quad — wielded
//!   overlay sprite, whole canvas, bottom-right UI-icon
//!   seating (Joey 2026-12-30; centred seating rejected
//!   pending redrawn FP sprites, see `crate::viewmodel`),
//!   drawn in `composite_post_ui` after post+TAA, before
//!   HDR/UI, no depth test. `FrameStats::held_item`.
//! - *look cursor*: `cursor::CursorPass` (2026-11-30) — the
//!   look-around highlight box over the cursor's tile column,
//!   drawn after billboards, before post, depth-tested against
//!   the same depth. An overlay step, not a canonical
//!   `FramePass`: `FRAME_ORDER` is unchanged and the draw is
//!   recorded in `FrameStats::look_cursor`.
//! - *post*: the fx HD-2D post stack (2g.1) — always the final
//!   *world* pass.
//! - *taa*: the temporal anti-aliasing resolve (TAA lane,
//!   `crate::taa`), only when the Anti-aliasing row is TAA
//!   and effective (native render scale, FSR dispatch not
//!   live): history accumulation over the composed world
//!   frame, after post and before UI, so text is never
//!   touched. Conditional like GTAO: not in
//!   [`FRAME_ORDER`], recorded in `FrameStats::passes` in
//!   canonical position when it runs. The whole frame
//!   jitters (world + overlays, one Halton offset) so the
//!   accumulation has sub-pixel samples to resolve.
//! - *UI*: the resident `ui_share::UiPass` quad (Phase 4), drawn
//!   last, over the post-processed world, from the shared-memory
//!   store's current frame with its terrain rect masked per the
//!   frame itself.
//!
//! The windowed app renders through this function into an
//! offscreen texture and presents it with [`PresentBlit`]; the
//! headless capture reads the same texture back. That is §7's
//! capture-parity rule applied to the whole frame: a capture is
//! evidence about the windowed renderer because there is only one
//! composition. (This also closes 2g.1 deviation 1: the windowed
//! path now has the offscreen + post route.)
//!
//! Live game data seats into this loop through `CaptureArgs`'
//! `lighting` / `billboards` / `ui` inputs when the fork runs
//! (0.1/0.2); the gates run it on stub/snapshot data (fake house,
//! fixture + real-UltiCa crowd scenes, the Phase 7 fake-house
//! light grid, a synthetic UI store frame).

use std::time::{Duration, Instant};

use glam::Vec3;

use crate::camera::{CameraMode, OrbitCamera};
use crate::capture::{CaptureArgs, CaptureError, RendererKind};
use crate::frustum::Frustum;
use crate::overlay::MeshStats;
use crate::render::{self, Renderer};

// ---------------------------------------------------------------------
// Pass order (gate 2h.1: asserted in code structure)
// ---------------------------------------------------------------------

/// One layer of the composed frame, in draw order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramePass {
    World,
    /// AO-modes lane (2026-12-15): the depth-only GTAO
    /// post pass over world colour+depth. Conditional
    /// (only in GTAO mode), so not in [`FRAME_ORDER`];
    /// when it runs it sits immediately after World,
    /// before fields/billboards/fx, so sprite quads and
    /// soft particles do not halo.
    Gtao,
    Fields,
    Billboards,
    /// Slice 4: oriented effect quads (slashes + streaks). A
    /// conditional overlay pass — it runs only when a transient
    /// scene seats oriented emitters — so it is NOT in
    /// [`FRAME_ORDER`] (the base layers, all of which run when
    /// their input is present); when it runs it sits between
    /// Billboards and Post, in canonical position.
    EffectQuads,
    /// Volumetric fog (plan 2026-12-26, slice 1):
    /// conditional (fog mode != Off), so NOT in
    /// [`FRAME_ORDER`]; when it runs it sits right after
    /// GTAO (plan §7.1), fogging the world colour by
    /// world depth before fields/billboards/effect-quads,
    /// which march the same volume in-shader to their
    /// own fragment depth (§7.6).
    Fog,
    /// HDR output roll-off (phase 3): conditional, not in
    /// FRAME_ORDER; after Post/TAA, before UI.
    HdrOutput,
    /// Phase 4 debug pattern (conditional).
    HdrTestPattern,
    /// FSR upscale (dispatch plan slice 1): render-resolution
    /// composition -> display resolution. Conditional like
    /// [`FramePass::EffectQuads`] (FSR off = no upscale pass),
    /// so NOT in [`FRAME_ORDER`]; when it runs it sits after
    /// the world overlays (fields/billboards/quads/cursor at
    /// render res, D1=A) and before Post/UI at display res.
    /// Until slice 3 dispatch it is the declared pass-through
    /// bilinear stand-in.
    Upscale,
    Post,
    /// TAA lane (2026-12-16): the temporal resolve over
    /// the composed world frame. Conditional (only when
    /// AA is TAA and effective), so not in
    /// [`FRAME_ORDER`]; when it runs it sits after Post,
    /// before Ui.
    Taa,
    Ui,
}

/// The canonical frame order. [`render_frame`] executes its steps
/// in exactly this sequence and records the executed steps in
/// [`FrameStats::passes`]; the gate asserts the two agree.
/// [`FramePass::EffectQuads`] and [`FramePass::Upscale`] are
/// the conditional exceptions: each records itself in `passes`
/// in its canonical position (EffectQuads after Billboards,
/// Upscale after the world overlays, both before Post) only
/// on frames where it runs.
pub const FRAME_ORDER: [FramePass; 5] = [
    FramePass::World,
    FramePass::Fields,
    FramePass::Billboards,
    FramePass::Post,
    FramePass::Ui,
];

// ---------------------------------------------------------------------
// Scene inputs (stub/snapshot data until the fork runs)
// ---------------------------------------------------------------------

/// Lighting input for one frame (Phase 2h.3): the per-tile game
/// light grid (`lit_level` + seen — the game's visibility truth),
/// the environment state (day/night hour × weather) the bake is
/// evaluated under, and the game z of chunk level 0 (the grid is
/// indexed in game tile coordinates).
/// Which lighting baker the raster world pass uses (Phase 7
/// shipped both; the frame loop originally wired only one).
///
/// - `PerVertex` (default, the 2h wiring): `bake_pass_meshes`
///   after greedy meshing — air-side sampling, leak-proof across
///   a wall, but its resolution is the *mesh vertex density*: a
///   light change inside one greedy-merged mega-quad (a
///   MEMORIZED patch in the middle of a floor) has no vertices
///   to land on and changes 0 pixels (the recorded 2h.3 limit).
/// - `PerBlock`: `bake_chunk_map_with_offset` before meshing —
///   each block carries its own tile's presented light, so the
///   greedy mesher cannot merge across a light boundary and
///   every tile renders at tile resolution. The cost is the
///   per-block baker's known trade: a wall block takes its own
///   tile's centre sample on both faces (no air-side split).
///
/// The RT path is per-voxel in both modes and ignores this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BakeMode {
    #[default]
    PerVertex,
    PerBlock,
}

#[derive(Debug, Clone)]
pub struct LightingScene {
    pub grid: lighting::LightGrid,
    pub env: lighting::Environment,
    pub min_game_z: i32,
    pub bake_mode: BakeMode,
    /// Phase 10 slice 10.3 (§5.2 spike, decision 4A): per-tile
    /// sky exposure for the raster GI's `sky_factor`. `None` = no
    /// per-tile data (the vertex alpha is left at 1.0 and the GI
    /// applies globally — the 4B shape, reached by data absence,
    /// never by a silent rewrite).
    pub sky_exposure: Option<SkyExposure>,
}

impl LightingScene {
    /// A scene seated from a wire-built light grid (slice
    /// 10.6): the grid carries the game's per-tile `outside`
    /// verdicts, and the raster sky exposure is derived from
    /// them — the same feed the RT path reads off the same
    /// grid, so the two renderers cannot disagree about which
    /// tiles the sky reaches.
    pub fn from_grid(
        grid: lighting::LightGrid,
        env: lighting::Environment,
        min_game_z: i32,
    ) -> Self {
        let sky_exposure = Some(SkyExposure::from_grid(&grid));
        Self {
            grid,
            env,
            min_game_z,
            bake_mode: BakeMode::PerVertex,
            sky_exposure,
        }
    }

    /// A scene seated from a wire `Snapshot` (Phase 11
    /// follow-up, Lane H — the live session's lighting): the
    /// grid is the game's own lit/outside data via the proto
    /// adapter (`grid_from_snapshot` — the same conversion the
    /// capture path and the sim gates use), and the bake
    /// environment is derived from the snapshot's piggybacked
    /// environment — hour from `time_of_day_sec`, weather
    /// classified from the resolved numerics
    /// (`lighting::sky::classify_weather`, the §2.1 rule:
    /// classification never reads the weather id). A snapshot
    /// carrying no environment seats the grid under the
    /// neutral bake environment: the grid is the game's light
    /// truth either way, the environment only tempers it.
    pub fn from_snapshot(snap: &proto::SnapshotT, min_game_z: i32) -> Self {
        Self::from_snapshot_grid(
            snap,
            min_game_z,
            lighting::proto_adapter::grid_from_snapshot(snap),
        )
    }

    /// [`Self::from_snapshot`] with the real TileDefs: the
    /// grid's occlusion flag comes from the game's own
    /// transparency rule (opaque iff neither the terrain nor
    /// the furniture def carries TRANSPARENT/TRANSLUCENT; id 0
    /// is no layer; unknown defs fail closed opaque) instead
    /// of the proto adapter's fake-id default, which reads
    /// all-occluding on real def ids. Smoothing needs the real
    /// shell/floor distinction for the enclosed-ambient
    /// top-face rule (2026-12-24: a sheltered wall top follows
    /// the room's tile light, not its shell BRIGHT).
    pub fn from_snapshot_with_defs(
        snap: &proto::SnapshotT,
        min_game_z: i32,
        defs: &proto::TileDefsT,
    ) -> Self {
        let transparent = |id: u32| -> bool {
            if id == 0 {
                return true;
            }
            match defs
                .defs
                .as_ref()
                .and_then(|v| v.iter().find(|d| d.id == id))
            {
                Some(d) => d
                    .flags
                    .as_ref()
                    .map(|f| f.iter().any(|x| x == "TRANSPARENT" || x == "TRANSLUCENT"))
                    .unwrap_or(false),
                None => false,
            }
        };
        let grid = lighting::proto_adapter::grid_from_snapshot_with_occlusion(
            snap,
            &|terrain, furniture| !(transparent(terrain) && transparent(furniture)),
        );
        Self::from_snapshot_grid(snap, min_game_z, grid)
    }

    fn from_snapshot_grid(
        snap: &proto::SnapshotT,
        min_game_z: i32,
        grid: lighting::LightGrid,
    ) -> Self {
        let env = lighting::proto_adapter::game_environment_from_snapshot(snap)
            .map(|ge| {
                lighting::Environment::new(
                    ge.time_of_day_sec / 3600.0,
                    lighting::sky::classify_weather(&ge),
                )
            })
            .unwrap_or_else(lighting::Environment::neutral);
        Self::from_grid(grid, env, min_game_z)
    }

    /// The fake house under the Phase 7 night-interior light grid
    /// (exterior `DARK`, lamp falloff inside, walls occluding),
    /// evaluated at `hour` in `weather`. The fixture grid
    /// authors the stub-house `outside` rule, so the derived
    /// exposure is the hand-authored `SkyExposure::fake_house`
    /// set by construction.
    pub fn fake_house(hour: f32, weather: lighting::WeatherKind) -> Self {
        Self::from_grid(
            lighting::fixtures::fake_house_night_light(),
            lighting::Environment::new(hour, weather),
            crate::world::HOUSE_MIN_GAME_Z,
        )
    }

    /// The fake house under the *daytime* light grid
    /// ([`lighting::fixtures::fake_house_day_light`]): daylight
    /// lit-level ceilings, so the sky GI can actually reach the
    /// building. The gate 10.6 visual set uses this — the night
    /// fixture's `DARK` exterior caps the exterior to black at
    /// every hour, which made the house sheets a black
    /// silhouette against the sky gradient (Joey's review,
    /// 2026-11-23).
    pub fn fake_house_day(hour: f32, weather: lighting::WeatherKind) -> Self {
        Self::from_grid(
            lighting::fixtures::fake_house_day_light(),
            lighting::Environment::new(hour, weather),
            crate::world::HOUSE_MIN_GAME_Z,
        )
    }

    /// [`LightingScene::fake_house`] with specific tiles forced
    /// `BLANK` (never seen) and/or `MEMORIZED` (remembered) — the
    /// gate 2h.3 scene. Memorized tiles keep their occlusion flag.
    pub fn fake_house_marked(
        hour: f32,
        weather: lighting::WeatherKind,
        blank: &[[i32; 3]],
        memorized: &[[i32; 3]],
    ) -> Self {
        let mut s = Self::fake_house(hour, weather);
        for t in blank {
            s.grid.set(t[0], t[1], t[2], lighting::TileLight::BLANK);
        }
        for t in memorized {
            let occ = s.grid.get(t[0], t[1], t[2]).occluding;
            s.grid.set(
                t[0],
                t[1],
                t[2],
                lighting::TileLight::new(proto::LitLevel::MEMORIZED, 128).occluding(occ),
            );
        }
        s
    }
}

/// Per-tile sky exposure (Phase 10 §3.4): which game tiles the
/// sky reaches. The wire form is one bool per tile
/// (`SubmapBlock.outside` / `TileChange.outside`, slice 10.1 —
/// the game's `is_outside && !is_roofed` conjunction); this is
/// the engine-side set form the raster bake consumes: tiles in
/// `sheltered` have factor 0, every other tile factor 1. (The
/// §3.4 factor is continuous in principle; the wire is a bool,
/// so the raster factor is binary in v1.)
#[derive(Debug, Clone, Default)]
pub struct SkyExposure {
    /// Game tiles (x, y, game z) the sky does NOT reach.
    pub sheltered: std::collections::HashSet<[i32; 3]>,
}

impl SkyExposure {
    /// The §5.2 factor for one game tile.
    pub fn factor(&self, tile: [i32; 3]) -> f32 {
        if self.sheltered.contains(&tile) {
            0.0
        } else {
            1.0
        }
    }

    /// The exposure set from a light grid's wire `outside`
    /// data (slice 10.6): every stored tile the game marks not
    /// sky-exposed is sheltered. Tiles the grid does not store
    /// are absent from the set and so read factor 1 — the same
    /// no-data shape as `sky_exposure: None` (absence never
    /// shelters).
    pub fn from_grid(grid: &lighting::LightGrid) -> Self {
        let mut sheltered = std::collections::HashSet::new();
        for (pos, t) in grid.iter_tiles() {
            if !t.outside {
                sheltered.insert(pos);
            }
        }
        Self { sheltered }
    }

    /// The fake house's exposure, authored with the same
    /// knowledge as the Phase 7 light fixture and the proto
    /// sample's `outside` array (proto::samples): the interior
    /// floor tiles (x/y in 1..=10 at game z 0, inside the wall
    /// perimeter and under the roof layer) are sheltered; wall,
    /// roof and exterior tiles are exposed.
    pub fn fake_house() -> Self {
        let mut sheltered = std::collections::HashSet::new();
        for y in 1..=10 {
            for x in 1..=10 {
                sheltered.insert([x, y, crate::world::HOUSE_MIN_GAME_Z]);
            }
        }
        Self { sheltered }
    }
}

/// Sky input for one frame (Phase 10 §6): a game environment
/// plus the interpolation clock that evaluates it per frame.
/// This is the `CaptureArgs::sky` payload BOTH renderer paths
/// consume — the raster path (slice 10.3) evaluates it here;
/// the RT path (slice 10.4) reads the same scene from
/// `CaptureArgs` and evaluates it through [`SkyScene::uniforms`]
/// so there is exactly one evaluation of a frame's sky.
#[derive(Debug, Clone)]
pub struct SkyScene {
    /// The environment sample the scene was seeded with (the
    /// clock's current sample; later samples arrive via
    /// [`SkyScene::push`] in the live loop, slice 10.6).
    pub game_env: lighting::GameEnvironment,
    /// §3.3 interpolation + weather cross-fade clock.
    pub clock: lighting::SkyClock,
    /// Decision 3C cave factor (0 = surface sky, 1 = dark cave
    /// gradient), applied to the evaluated uniforms. Seated from
    /// the camera target tile by the live loop (10.6); captures
    /// leave it 0.
    pub cave_factor: f32,
}

impl SkyScene {
    /// A scene from one environment sample.
    pub fn new(game_env: lighting::GameEnvironment) -> Self {
        let clock = lighting::SkyClock::new(game_env.clone());
        Self {
            game_env,
            clock,
            cave_factor: 0.0,
        }
    }

    /// The §6 neutral environment (Clear noon, live-path form).
    pub fn neutral_env() -> Self {
        Self::new(lighting::GameEnvironment::neutral())
    }

    /// Fake-data scene (stub scenes / captures without a game):
    /// a clear day through the §3.2 fallback sun path, sunrise
    /// 06:00, sunset 18:00, summer, at `hour` (fractional) with
    /// the given moon phase (0..8).
    pub fn fake_day(hour: f32, moon_phase: u8) -> Self {
        Self::new(lighting::GameEnvironment::fake_day(
            hour * 3600.0,
            21_600.0,
            64_800.0,
            1,
            moon_phase,
        ))
    }

    /// Fake-data scene in a §8-matrix weather (slice 10.6):
    /// [`Self::fake_day`]'s day with the weather numerics of
    /// `lighting::GameEnvironment::fake_weather`.
    pub fn fake_weather(hour: f32, moon_phase: u8, kind: lighting::WeatherKind) -> Self {
        Self::new(lighting::GameEnvironment::fake_weather(
            hour * 3600.0,
            21_600.0,
            64_800.0,
            1,
            moon_phase,
            kind,
        ))
    }

    /// The named fake-sky matrix: `"neutral"` plus
    /// `"{midnight,dawn,noon,dusk}-{clear,rain,fog,thunderstorm}"`
    /// (the §8 gate set). One resolver shared by the `--sky`
    /// capture flag and the gates, so the CLI names and the
    /// gate matrix cannot drift. The pre-10.6 clear names keep
    /// their exact scenes (`noon-clear` IS `fake_day(12, 4)`,
    /// `neutral` IS `neutral_env()`).
    pub fn named(name: &str) -> Option<Self> {
        if name == "neutral" {
            return Some(Self::neutral_env());
        }
        let (time, weather) = name.split_once('-')?;
        let hour = match time {
            "midnight" => 0.0,
            "dawn" => 6.5,
            "noon" => 12.0,
            "dusk" => 17.5,
            _ => return None,
        };
        let kind = match weather {
            "clear" => lighting::WeatherKind::Clear,
            "rain" => lighting::WeatherKind::Rain,
            "fog" => lighting::WeatherKind::Fog,
            "thunderstorm" => lighting::WeatherKind::Thunderstorm,
            _ => return None,
        };
        Some(if kind == lighting::WeatherKind::Clear {
            Self::fake_day(hour, 4)
        } else {
            Self::fake_weather(hour, 4, kind)
        })
    }

    /// Seat a scene from one wire `EnvironmentUpdate` (slice
    /// 10.6 — the joint the live loop consumes: the client
    /// converts each update through the lighting proto adapter
    /// and either seats a fresh scene or `push`es into the
    /// running one).
    pub fn from_wire(u: &proto::EnvironmentUpdateT) -> Self {
        Self::new(lighting::proto_adapter::game_environment_from_update(u))
    }

    /// Seat a scene from a `Snapshot`'s piggybacked environment
    /// (§2.2), when the snapshot carries one.
    pub fn from_snapshot(snap: &proto::SnapshotT) -> Option<Self> {
        lighting::proto_adapter::game_environment_from_snapshot(snap).map(Self::new)
    }

    /// The §4 cave-factor seating rule for the live loop: the
    /// dark cave gradient (decision 3C, §9) engages only when
    /// the camera target tile is below ground (game z < 0) AND
    /// the sky does not reach it (its §3.4 factor is 0). A
    /// sheltered surface interior keeps the surface sky — the
    /// gradient is a cave treatment, not a roof treatment —
    /// and so does an exposed underground tile (a shaft the
    /// game marks outside). Captures leave the factor as
    /// authored (0); the windowed loop reseats it per frame
    /// from the camera target.
    pub fn cave_factor_for(exposure: &SkyExposure, target: [i32; 3]) -> f32 {
        if target[2] < 0 && exposure.factor(target) == 0.0 {
            1.0
        } else {
            0.0
        }
    }

    /// Record a newer environment sample (the §2.3 cadence).
    pub fn push(&mut self, env: lighting::GameEnvironment) {
        self.clock.push(env.clone());
        self.game_env = env;
    }

    /// The frame's derived sky state at the scene's current
    /// time of day.
    pub fn sky_state(&self) -> lighting::SkyState {
        self.clock.evaluate(self.game_env.time_of_day_sec)
    }

    /// The frame's uniform block: the one conversion
    /// (`SkyUniforms::from_sky_state`) plus this scene's cave
    /// factor. `from_sky_state` emits directions in SkyState
    /// space (east, north, up); the raster renderer consumes
    /// mesher world space (east, up, north), so the dirs are
    /// converted here via `to_mesher_world_space` (10.3 fix —
    /// unconverted, the noon sun's up component read −cos(alt),
    /// below the horizon). This conversion applies ONLY to the
    /// `from_sky_state` output: the no-sky default path binds
    /// raw `SkyUniforms::neutral()` (already grid-space legacy)
    /// and the calibrated GI form, neither of which passes
    /// through here.
    pub fn uniforms(&self) -> lighting::SkyUniforms {
        let state = self.sky_state();
        let mut u = lighting::SkyUniforms::from_sky_state(&state, self.game_env.time_of_day_sec)
            .to_mesher_world_space();
        u.set_cave_factor(self.cave_factor);
        u
    }

    /// The frame's uniform block in **grid space** (east,
    /// south, up) — the RT renderer's consumption form, the
    /// counterpart of [`Self::uniforms`] (mesher space, raster).
    /// Same single `from_sky_state` evaluation, converted via
    /// `to_grid_space` per the `render_rt_frame_sky` contract.
    pub fn uniforms_grid_space(&self) -> lighting::SkyUniforms {
        let state = self.sky_state();
        let mut u = lighting::SkyUniforms::from_sky_state(&state, self.game_env.time_of_day_sec)
            .to_grid_space();
        u.set_cave_factor(self.cave_factor);
        u
    }
}

/// Emitter input for one frame (Addendum 11 emitter prototype):
/// the frame's declared local light emitters plus the fixture
/// companions they shine in — the vehicle that carries them, the
/// light grid that caps them (the Phase 7 ceiling truth), and
/// the night sky they shine under. Fixture data ONLY: no
/// wire/protocol change; the real feed is the game side's
/// emitter declaration (plan.md Addendum 11), which this scene
/// stands in for. `CaptureArgs::emitters` carries it; both
/// renderer paths convert the emitters to their own space at the
/// upload site ([`EmitterScene::uniforms_mesher_space`] /
/// [`EmitterScene::uniforms_grid_space`]).
#[derive(Debug, Clone)]
pub struct EmitterScene {
    /// The declared emitters, authored in game space (east,
    /// north, up) — see `lighting::Emitter`.
    pub emitters: Vec<lighting::Emitter>,
    /// The fixture vehicle carrying the emitters.
    pub vehicles: VehicleScene,
    /// The scene's light grid (the ceiling truth).
    pub lighting: LightingScene,
    /// The scene's sky.
    pub sky: SkyScene,
}

impl EmitterScene {
    /// The named emitter fixture matrix: `"headlight-car"` (the
    /// prototype scene). One resolver shared by the `--emitters`
    /// capture flag and the gate, so the CLI name and the gate
    /// scene cannot drift — the `SkyScene::named` pattern.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "headlight-car" => Some(Self::headlight_car()),
            "flashlight" => Some(Self::flashlight()),
            _ => None,
        }
    }

    /// The prototype scene: the Phase 8 fixture car parked on
    /// the sample scene's south yard at night, headlights on,
    /// shining east across open grass; the yard's tree at game
    /// (13, 20) stands in the beam as the occluder (the RT shadow
    /// proof's subject). Layout (game tiles, x east / y south,
    /// z 0):
    ///
    /// - car pivot (3, 18), facing 0° (east): frame tiles
    ///   (3..=5, 18), wheels (3, 17), (5, 17), (3, 19), (5, 19),
    ///   roof part (4, 18) at z 1 — the `VehicleScene::fixture_car`
    ///   export, verbatim;
    /// - headlight emitters just proud of the front face
    ///   (x = 6.15, so the car's own front voxels cannot shadow
    ///   the beam at its origin), at south 17.4 / 18.6, half a
    ///   z-level up, pointing east with a slight downward tilt,
    ///   35° half-angle, range 14 tiles, warm white;
    /// - the light grid is an outdoor night grid: every z-0 tile
    ///   `LIT` (the yard is seen and lit — the ceiling is not
    ///   what limits the pool; the falloff is), EXCEPT a 3×3
    ///   `DARK` patch at (10..=12, 17..=19) inside the beam and
    ///   (11, 16) forced `BLANK` just north of it: the gate's
    ///   ceiling proof. The patch is 3×3 because the raster bake
    ///   smooths vertex light across tile borders — only the
    ///   patch's centre tile (11, 18) has all-DARK vertex
    ///   neighbourhoods, so only it proves the raster ceiling;
    ///   in RT (per-tile lit, no smoothing) every patch tile is
    ///   capped by the DARK lit factor. The BLANK tile must not
    ///   render at all in either renderer. Z-1 is `BLANK` except
    ///   the house roof footprint and the car's roof tile, the
    ///   only z-1 geometry.
    ///
    /// The grid is a fixture simplification: the whole 24×24
    /// yard is one outdoor grid (the house interior is scenery
    /// here, not a lit room).
    pub fn headlight_car() -> Self {
        use proto::LitLevel;
        let lit = lighting::TileLight::new(LitLevel::LIT, 255).outside(true);
        let mut grid = lighting::LightGrid::filled([0, 0, 0], [24, 24, 2], lit);
        // Z 1: only the house roof footprint and the car roof
        // tile carry geometry; everything else never-seen.
        for y in 0..24 {
            for x in 0..24 {
                grid.set(x, y, 1, lighting::TileLight::BLANK);
            }
        }
        for y in 3..=9 {
            for x in 3..=10 {
                grid.set(x, y, 1, lit);
            }
        }
        grid.set(4, 18, 1, lit);
        // The ceiling-proof patch + BLANK tile, inside the beam
        // (see above).
        let dark = lighting::TileLight::new(LitLevel::DARK, 255).outside(true);
        for y in 17..=19 {
            for x in 10..=12 {
                grid.set(x, y, 0, dark);
            }
        }
        grid.set(11, 16, 0, lighting::TileLight::BLANK);

        // Headlights: game space is (east, north, up), so south
        // yard rows 17.4 / 18.6 are north −17.4 / −18.6.
        let headlight = |north: f32| {
            lighting::Emitter::new(
                [6.15, north, 0.5],
                // Cone/dip match the live headlight defaults
                // (45 / -0.02, Joey 2026-12-26 crown fix).
                [1.0, 0.0, -0.02],
                45.0,
                14.0,
                2.2,
                [1.0, 0.85, 0.62],
            )
            .with_kind(1)
        };
        Self {
            emitters: vec![headlight(-17.4), headlight(-18.6)],
            vehicles: VehicleScene::fixture_car([3, 18, 0], 0.0),
            lighting: LightingScene::from_grid(
                grid,
                lighting::Environment::new(0.0, lighting::WeatherKind::Clear),
                crate::world::HOUSE_MIN_GAME_Z,
            ),
            sky: SkyScene::named("midnight-clear")
                .expect("midnight-clear is in the SkyScene::named matrix"),
        }
    }

    /// Fog spike fixture (slice 0b): one held-flashlight
    /// emitter on the sample scene's south yard, shining
    /// east; same outdoor night grid shape as
    /// [`Self::headlight_car`] (no DARK patch), no vehicle.
    /// Cone/dip match the live flashlight defaults
    /// (40 / -0.05, assistant defaults 2026-12-26).
    pub fn flashlight() -> Self {
        use proto::LitLevel;
        let lit = lighting::TileLight::new(LitLevel::LIT, 255).outside(true);
        let mut grid = lighting::LightGrid::filled([0, 0, 0], [24, 24, 2], lit);
        for y in 0..24 {
            for x in 0..24 {
                grid.set(x, y, 1, lighting::TileLight::BLANK);
            }
        }
        for y in 3..=9 {
            for x in 3..=10 {
                grid.set(x, y, 1, lit);
            }
        }
        Self {
            emitters: vec![lighting::Emitter::new(
                [6.5, -14.5, 0.6],
                [1.0, 0.0, -0.05],
                40.0,
                12.0,
                1.8,
                [0.95, 0.97, 1.0],
            )
            .with_kind(2)],
            vehicles: VehicleScene {
                models: Vec::new(),
                vpart_names: std::collections::HashMap::new(),
            },
            lighting: LightingScene::from_grid(
                grid,
                lighting::Environment::new(0.0, lighting::WeatherKind::Clear),
                crate::world::HOUSE_MIN_GAME_Z,
            ),
            sky: SkyScene::named("midnight-clear")
                .expect("midnight-clear is in the SkyScene::named matrix"),
        }
    }

    /// The frame's emitter block in **mesher world space** —
    /// the raster renderer's consumption form.
    pub fn uniforms_mesher_space(&self) -> lighting::EmitterUniforms {
        lighting::EmitterUniforms::from_emitters(&self.emitters).to_mesher_world_space()
    }

    /// The frame's emitter block in **grid space** — the RT
    /// renderer's consumption form.
    pub fn uniforms_grid_space(&self) -> lighting::EmitterUniforms {
        lighting::EmitterUniforms::from_emitters(&self.emitters).to_grid_space()
    }

    /// Seat this scene's companions (sky, vehicles, lighting)
    /// into capture args that don't already carry them — an
    /// explicit `--sky` / `--vehicle-fixture` / `--light-hour`
    /// still wins over the fixture's own. Used by the
    /// `--emitters` flag and the gate, so a capture of the scene
    /// is one flag, not four.
    pub fn seat_companions(&self, args: &mut CaptureArgs) {
        if args.sky.is_none() {
            args.sky = Some(self.sky.clone());
        }
        if args.vehicles.is_none() {
            args.vehicles = Some(self.vehicles.clone());
        }
        if args.lighting.is_none() {
            args.lighting = Some(self.lighting.clone());
        }
    }
}

/// The frame's full declared-emitter set (Addendum 11 live
/// wiring): the `--emitters` fixture scene's emitters plus —
/// only when the live toggle is on — the wire-declared live
/// set, capped to the nearest [`lighting::MAX_EMITTERS`] of
/// the camera target. Fixture-only and live-off frames return
/// exactly the pre-live set (selection preserves order under
/// the cap), so existing goldens cannot move.
pub fn frame_emitters(args: &CaptureArgs) -> Vec<lighting::Emitter> {
    let mut all: Vec<lighting::Emitter> = args
        .emitters
        .as_ref()
        .map(|s| s.emitters.clone())
        .unwrap_or_default();
    if args.live_emitters_enabled {
        all.extend_from_slice(&args.live_emitters);
    }
    let viewpoint = [
        args.camera_target.0,
        -args.camera_target.1,
        args.cutaway_z as f32,
    ];
    lighting::select_nearest(&all, viewpoint)
}

/// Billboard input for one frame (Phase 2h.2): a sprite atlas
/// (fixture or the voxelizer's real UltiCa output), the entities
/// to draw (protocol `Entity` shape, via billboard's mirror type),
/// optional per-tile item piles, and the animation time.
#[derive(Debug, Clone)]
pub struct BillboardScene {
    pub atlas: billboard::atlas::SpriteAtlas,
    pub entities: Vec<billboard::instance::FakeEntity>,
    /// Ground-item piles, one entry per submap block (Phase
    /// 4: the wire derivation seats every block's visible
    /// piles; the fixture crowd seats its one block). Empty
    /// = no item pass content.
    pub items: Vec<billboard::instance::FakeItemTiles>,
    pub time_s: f32,
    /// Stage F part 2 (§10.2): decoration scatter placements for
    /// this scene, derived client-side by `billboard::decor::scatter`
    /// (see [`sample_scene_decorations`] for the sample scene's).
    /// Drawn in the billboard pass from `decor_atlas` (or the scene
    /// atlas when it already carries the decoration sprites);
    /// never registered for picking — [`pick_billboard_entity`]
    /// iterates `entities` only, by construction.
    pub decorations: Vec<billboard::decor::Decoration>,
    /// The voxelizer's decoration atlas (Stage F part 2), when the
    /// caller built one. `None` = decorations address the scene
    /// atlas directly.
    pub decor_atlas: Option<billboard::atlas::SpriteAtlas>,
    /// World Y added to every billboard anchor (sprites, shadows,
    /// item piles, decorations) so feet stand on the surface the
    /// scene's world actually renders: the fixture worlds stamp
    /// a 1-block floor slab, so their lift is
    /// [`floor_surface_lift`]; a WIRE world stamps its
    /// ground/floor tiles slab-only too (the fill rule,
    /// 2026-11-30), so its rendered ground surface is likewise
    /// the slab top and the lift is the slab height above the
    /// level base, plus the snapshot window's z offset
    /// (`wire::WireScene::billboard_scene` /
    /// `billboard_base_lift`). (Lane G's full-level lift was
    /// correct only while wire ground filled its whole level;
    /// at that lift a billboard now floats two blocks up.)
    pub base_lift: f32,
}

impl BillboardScene {
    /// An atlas with no entities yet: the live windowed app's
    /// starting scene for a `--connect-window` session. The
    /// session's published wire scene supplies the entities and
    /// the base lift per publish (`App::sync_frame_args` copies
    /// `WireScene::entities` / `billboard_base_lift` into the
    /// seated scene), so until the first Snapshot lands this
    /// draws nothing — but the billboard PASS exists, which is
    /// what the pre-seating code lacked: with no scene seated
    /// at all, the sync had nowhere to put the wire entities
    /// and the player never rendered.
    pub fn empty_with_atlas(atlas: billboard::atlas::SpriteAtlas) -> Self {
        Self {
            atlas,
            entities: Vec::new(),
            items: Vec::new(),
            time_s: 0.0,
            decorations: Vec::new(),
            decor_atlas: None,
            base_lift: 0.0,
        }
    }

    /// Fixture-atlas crowd inside the fake house (hermetic — the
    /// composed-golden scene): an equipped zombie, a skeleton, a
    /// ghost, an oversized hulk, plus the fixture item piles.
    pub fn fixture_crowd() -> Self {
        use billboard::composite::Facing;
        use billboard::instance::FakeEntity;
        let mut z1 = FakeEntity::creature(1, "mon_zombie", [6, 5, 0]);
        z1.overlays = vec!["overlay_jacket".into(), "overlay_jeans".into()];
        let mut z3 = FakeEntity::creature(3, "mon_zombie", [5, 7, 0]);
        z3.facing = Facing::Left;
        Self {
            atlas: billboard::atlas::fixture_atlas(),
            entities: vec![
                z1,
                FakeEntity::creature(2, "mon_skeleton", [8, 6, 0]),
                z3,
                FakeEntity::creature(4, "mon_ghost", [4, 7, 0]),
                FakeEntity::creature(5, "mon_hulk", [9, 4, 0]),
            ],
            items: vec![billboard::scene::crowd_items()],
            time_s: 0.0,
            decorations: Vec::new(),
            decor_atlas: None,
            base_lift: floor_surface_lift(),
        }
    }

    /// Sample-scene crowd (Joey's request, 2026-11-15), placed
    /// against `world::build_sample_scene`'s coordinates with
    /// the real UltiCa atlas: a zombie, a skeleton and a dog
    /// *inside* the room (floor x 4..=9, y 4..=8); a zombie, a
    /// hulk, a second zombie and a skeleton *outside* on the
    /// grass. Sprite ids are the real-capture set.
    pub fn sample_crowd(dir: &std::path::Path) -> Result<Self, String> {
        use billboard::instance::FakeEntity;
        let atlas = billboard::atlas::SpriteAtlas::load(dir)?;
        let mut z1 = FakeEntity::creature(1, "mon_zombie_1", [5, 5, 0]);
        z1.overlays = vec!["overlay_effect_bleed".into()];
        Ok(Self {
            atlas,
            entities: vec![
                // Inside the room.
                z1,
                FakeEntity::creature(2, "mon_skeleton", [8, 7, 0]),
                FakeEntity::creature(3, "mon_dog", [6, 7, 0]),
                // Outside, on the grass.
                FakeEntity::creature(4, "mon_zombie_2", [14, 6, 0]),
                FakeEntity::creature(5, "mon_zombie_hulk", [18, 10, 0]),
                FakeEntity::creature(6, "mon_zombie_1", [12, 16, 0]),
                FakeEntity::creature(7, "mon_skeleton", [21, 4, 0]),
            ],
            items: Vec::new(),
            time_s: 0.0,
            decorations: Vec::new(),
            decor_atlas: None,
            base_lift: floor_surface_lift(),
        })
    }

    /// Real-UltiCa crowd for gate 2h.2, in the fake house's
    /// geometry (the Phase 6 real-capture composition seated in
    /// the engine's world): an equipped zombie and the hulk
    /// *inside*; one skeleton *outside* the north wall, fully
    /// occluded by it; one zombie *outside* the north wall behind
    /// the window tile at game (3, 0), visible through the
    /// window's transparent pass. Sprite ids are the real-capture
    /// set, verified present in the atlas by the caller/gate.
    pub fn ultica_crowd(dir: &std::path::Path) -> Result<Self, String> {
        use billboard::instance::FakeEntity;
        let atlas = billboard::atlas::SpriteAtlas::load(dir)?;
        let mut z1 = FakeEntity::creature(1, "mon_zombie_1", [6, 5, 0]);
        z1.overlays = vec!["overlay_effect_bleed".into()];
        Ok(Self {
            atlas,
            entities: vec![
                z1,
                // Behind the north wall (opaque): must not appear.
                FakeEntity::creature(7, "mon_skeleton", [1, -1, 0]),
                // Behind the north window (transparent): visible.
                FakeEntity::creature(6, "mon_zombie_2", [3, -1, 0]),
                // The picking target (oversized 64x96 sprite).
                FakeEntity::creature(8, "mon_zombie_hulk", [9, 4, 0]),
                FakeEntity::creature(10, "mon_dog", [10, 6, 0]),
            ],
            items: Vec::new(),
            time_s: 0.0,
            decorations: Vec::new(),
            decor_atlas: None,
            base_lift: floor_surface_lift(),
        })
    }
}

/// Stage F part 2 (§10.2): the sample scene's ground tiles in the
/// scatter's terms, derived from `world::build_sample_scene`'s
/// chunk map at data level (the same map both renderers mesh).
/// Kind comes from the tile's level-0 base block; `under_roof` is
/// a roof-slab block in the level above. `macro_height` is `None`
/// for every tile here — the sample scene's macro height lives in
/// the GPU texture array, not in CPU data this builder can sample
/// — so the scatter's documented fallback density
/// (`billboard::decor::FALLBACK_HEIGHT`) applies. Callers with a
/// CPU height layer (the Stage F2 gate does this with the
/// voxelizer's macro PNG) supply `Some` samples through
/// `billboard::decor::GroundTile` directly.
pub fn sample_scene_ground_tiles() -> Vec<billboard::decor::GroundTile> {
    use billboard::decor::{GroundKind, GroundTile};
    use mesher::block::{TILE_FLOOR_WOOD, TILE_GROUND, TILE_ROOF, TILE_WATER};
    let scale = mesher::scale::WorldScale::default();
    let map = crate::world::build_sample_scene(scale);
    let per_u = scale.blocks_per_z_level;
    // The roof deck is the first block of the level above
    // (mesher::chunk RoofSlab placement).
    let roof_z = per_u as i32;
    let mut out = Vec::new();
    let mut coords: Vec<[i32; 2]> = map.chunks.keys().copied().collect();
    coords.sort();
    for coord in coords {
        let chunk = &map.chunks[&coord];
        for ly in 0..mesher::chunk::CHUNK_H as i32 {
            for lx in 0..mesher::chunk::CHUNK_W as i32 {
                let base = chunk.grid.get(lx, ly, 0);
                let kind = match base.id {
                    TILE_GROUND => GroundKind::Grass,
                    TILE_FLOOR_WOOD => GroundKind::Floor,
                    TILE_WATER => GroundKind::Water,
                    _ => GroundKind::Other,
                };
                let under_roof = chunk.grid.get(lx, ly, roof_z).id == TILE_ROOF;
                out.push(
                    GroundTile::new(
                        [
                            coord[0] * mesher::chunk::CHUNK_W as i32 + lx,
                            coord[1] * mesher::chunk::CHUNK_H as i32 + ly,
                            0,
                        ],
                        kind,
                    )
                    .under_roof(under_roof),
                );
            }
        }
    }
    out
}

/// Stage F part 2 (§10.2): the sample scene's decoration scatter —
/// the perf-record population (instance count) for the built-in
/// sample scene, and the set a caller seats into
/// [`BillboardScene::decorations`] to draw it.
pub fn sample_scene_decorations() -> Vec<billboard::decor::Decoration> {
    billboard::decor::scatter(&sample_scene_ground_tiles())
}

/// Vehicle input for one frame (Phase 8 wiring): the vehicle
/// models to stamp into the world pass, in their exported state
/// (absolute part positions verbatim — the engine never
/// re-derives them from facing + mounts, the Phase 8 rule).
#[derive(Debug, Clone)]
pub struct VehicleScene {
    pub models: Vec<vehicles::VehicleModel>,
    /// Wire vpart id -> base string id (the TileDefs VehiclePart
    /// entries), for the textured path: `scene_prep` resolves
    /// each name to the vpart's voxelizer material (`vp_<name>`,
    /// falling back to `<name>`). Empty for scenes whose caller
    /// has no defs (fixtures) — those render flat, exactly as
    /// before materials were wired.
    pub vpart_names: std::collections::HashMap<u32, String>,
}

impl VehicleScene {
    /// Every vehicle currently in a `VehicleStore` (the live
    /// path once the fork seats data in the loop).
    pub fn from_store(store: &vehicles::VehicleStore) -> Self {
        Self {
            models: store
                .ids()
                .filter_map(|id| store.get(id).cloned())
                .collect(),
            vpart_names: std::collections::HashMap::new(),
        }
    }

    /// The Phase 8 fixture car at `pivot`, facing `face_deg`
    /// (mock game truth from the vehicles crate — the same
    /// fixture its gates prove the model against).
    pub fn fixture_car(pivot: [i32; 3], face_deg: f32) -> Self {
        let wire = vehicles::fixtures::truth_vehicle(1, pivot, face_deg);
        Self {
            models: vec![vehicles::VehicleModel::from_proto(&wire)],
            vpart_names: std::collections::HashMap::new(),
        }
    }
}

/// Prop input for one frame (Phase 9 slice 2, 9.10): the
/// furniture prop models to stamp into the raster world pass
/// as fine geometry, and where to stamp them. `models` maps a
/// furniture def id to its voxel model; `placements` say which
/// game tile (x, y, 0-based level from
/// `world::HOUSE_MIN_GAME_Z`) carries which furniture id —
/// the same placement shape `snapshot_world::stamp_furniture`
/// consumes.
#[derive(Debug, Clone)]
pub struct PropScene {
    /// `(furn_id, model)` pairs, in deterministic order.
    pub models: Vec<(u32, crate::materials::PropModelData)>,
    /// Where each modelled furniture item stands.
    pub placements: Vec<crate::snapshot_world::FurniturePlacement>,
    /// Code-3 Ground-model tiles (lava / ichor / *_olight /
    /// utility light) seated by the wire terrain extension:
    /// stamped flush with the slab top before furniture, so
    /// their dormant source voxels can recolour when an
    /// emitter seats (ground-stamping lane 2026-12-28).
    /// Empty for fixture/furniture scenes.
    pub ground_placements: Vec<crate::snapshot_world::FurniturePlacement>,
}

/// Fixture furniture ids for [`PropScene::fixture`] (above
/// every fake-data tile id in these scenes).
pub const FURN_FIXTURE_BOOKCASE: u32 = 200;
/// See [`FURN_FIXTURE_BOOKCASE`].
pub const FURN_FIXTURE_COUNTER: u32 = 201;
/// See [`FURN_FIXTURE_BOOKCASE`].
pub const FURN_FIXTURE_FRIDGE: u32 = 202;
/// See [`FURN_FIXTURE_BOOKCASE`].
pub const FURN_FIXTURE_TABLE: u32 = 203;
/// See [`FURN_FIXTURE_BOOKCASE`].
pub const FURN_FIXTURE_TANK: u32 = 204;
/// See [`FURN_FIXTURE_BOOKCASE`].
pub const FURN_FIXTURE_BED: u32 = 205;

/// Build one fixture [`crate::materials::PropModelData`] from
/// a per-voxel palette-index function (`u16::MAX` = empty),
/// in the model's `(y * d + z) * w + x` voxel order.
fn fixture_prop_model(
    size: [u32; 3],
    palette: Vec<[u8; 3]>,
    f: impl Fn(u32, u32, u32) -> u16,
) -> crate::materials::PropModelData {
    let [w, h, d] = size;
    let mut voxels = Vec::with_capacity((w * h * d) as usize);
    for y in 0..h {
        for z in 0..d {
            for x in 0..w {
                voxels.push(f(x, y, z));
            }
        }
    }
    crate::materials::PropModelData {
        size,
        palette,
        emissive_palette: Vec::new(),
        voxels,
    }
}

impl PropScene {
    /// Hand-built deterministic fixture prop scene for a
    /// snapshot name (Phase 9 slice 2): solid boxes / shelves /
    /// a leg tank built from palette literals, in the
    /// `phase9_stamp_gate` style. Every model carries 2–4
    /// distinct palette colours; the counter body colour and
    /// the steel colour are each shared between two models
    /// (counter/tank and fridge/tank), so scene-wide dedupe is
    /// exercised. Placements (tiles are `(x, y, level)`, level
    /// 0-based from `HOUSE_MIN_GAME_Z`):
    /// - `"sample-scene"`: bookcase (5,4,0), counter (7,4,0),
    ///   fridge (9,4,0), table (6,6,0), tank (15,5,0);
    /// - `"stub-house"`: bookcase (2,1,0), counter (5,1,0),
    ///   fridge (9,1,0), table (5,5,0).
    ///
    /// The bed model is part of the set (it is the sixth
    /// fixture model) but is placed in neither scene above.
    /// Returns `None` for any other snapshot.
    pub fn fixture(snapshot: &str) -> Option<PropScene> {
        // Shared palette literals (exact duplicates across
        // models are the point: they dedupe scene-wide).
        const BODY: [u8; 3] = [200, 180, 160];
        const STEEL: [u8; 3] = [140, 150, 160];
        const WOOD: [u8; 3] = [120, 72, 32];
        const EMPTY: u16 = crate::materials::PropModelData::EMPTY;

        // Bookcase: solid frame + shelves; books in red/blue
        // runs between shelf boards.
        let bookcase = fixture_prop_model(
            [28, 22, 8],
            vec![WOOD, [180, 140, 90], [200, 40, 40], [40, 80, 200]],
            |x, y, z| {
                let _ = z;
                if y == 0 || y == 21 || x == 0 || x == 27 || y % 6 == 5 {
                    if y % 6 == 5 && x > 0 && x < 27 && y != 21 {
                        1 // shelf board
                    } else {
                        0 // frame
                    }
                } else if (x / 3) % 2 == 0 {
                    2 // red books
                } else {
                    3 // blue books
                }
            },
        );
        // Counter: solid body, contrasting top slab, dark kick.
        let counter = fixture_prop_model(
            [28, 14, 10],
            vec![BODY, [90, 60, 40], [60, 60, 60]],
            |_x, y, _z| {
                if y == 13 {
                    1
                } else if y < 2 {
                    2
                } else {
                    0
                }
            },
        );
        // Fridge: solid white box, steel top, dark handle
        // column on the front face.
        let fridge = fixture_prop_model(
            [20, 26, 12],
            vec![[220, 220, 225], STEEL, [80, 80, 90]],
            |x, y, z| {
                if y >= 24 {
                    1
                } else if x >= 18 && z == 11 {
                    2
                } else {
                    0
                }
            },
        );
        // Table: top slab on four corner legs.
        let table = fixture_prop_model(
            [26, 10, 18],
            vec![[150, 100, 50], [100, 65, 30]],
            |x, y, z| {
                if y >= 8 {
                    0
                } else if (x < 3 || x >= 23) && (z < 3 || z >= 15) {
                    1
                } else {
                    EMPTY
                }
            },
        );
        // Tank: steel barrel on short feet (feet reuse the
        // counter's BODY colour; barrel reuses the fridge's
        // STEEL colour).
        let tank = fixture_prop_model([32, 12, 12], vec![STEEL, BODY], |x, y, _z| {
            if y < 2 {
                if x < 3 || x >= 29 {
                    1
                } else {
                    EMPTY
                }
            } else if (3..29).contains(&x) {
                0
            } else {
                EMPTY
            }
        });
        // Bed: wood frame, mattress, blanket over the front
        // (south) half, pillow at the back.
        let bed = fixture_prop_model(
            [20, 10, 28],
            vec![WOOD, [240, 240, 235], [200, 40, 40]],
            |_x, y, z| {
                if y < 3 {
                    0
                } else if y < 6 {
                    1
                } else if z < 4 {
                    1 // pillow (back / north end)
                } else {
                    2 // blanket
                }
            },
        );

        let models = vec![
            (FURN_FIXTURE_BOOKCASE, bookcase),
            (FURN_FIXTURE_COUNTER, counter),
            (FURN_FIXTURE_FRIDGE, fridge),
            (FURN_FIXTURE_TABLE, table),
            (FURN_FIXTURE_TANK, tank),
            (FURN_FIXTURE_BED, bed),
        ];
        let place = |x: i32, y: i32, furn_id: u32| crate::snapshot_world::FurniturePlacement {
            x,
            y,
            level: 0,
            furn_id,
            quarter_turns: 0,
        };
        let placements = match snapshot {
            "sample-scene" => vec![
                place(5, 4, FURN_FIXTURE_BOOKCASE),
                place(7, 4, FURN_FIXTURE_COUNTER),
                place(9, 4, FURN_FIXTURE_FRIDGE),
                place(6, 6, FURN_FIXTURE_TABLE),
                place(15, 5, FURN_FIXTURE_TANK),
            ],
            "stub-house" => vec![
                place(2, 1, FURN_FIXTURE_BOOKCASE),
                place(5, 1, FURN_FIXTURE_COUNTER),
                place(9, 1, FURN_FIXTURE_FRIDGE),
                place(5, 5, FURN_FIXTURE_TABLE),
            ],
            _ => return None,
        };
        Some(PropScene { models, placements, ground_placements: Vec::new() })
    }
}

/// Transient-emitter input for one frame (Phase 8 wiring,
/// gate 8.5's presentation half): the emitters alive at
/// `now_ms` in a `transient::TransientSystem` fed from
/// `Effects` messages. The scene owns a snapshot of the active
/// set, so a frame is a pure function of its inputs.
#[derive(Debug, Clone)]
pub struct TransientScene {
    pub emitters: Vec<transient::Emitter>,
    pub now_ms: u64,
}

impl TransientScene {
    /// Feed `Effects` messages into a fresh system in order,
    /// advance its clock to `now_ms`, and snapshot the emitters
    /// alive at `now_ms` (advance-before-ingest ordering per the soak
    /// driver's recorded lesson: ingest stamps emitters with
    /// the system's current time, so each message is ingested
    /// at the clock value the caller pairs with it — here all
    /// messages are ingested at t=0 and the clock then advances
    /// to `now_ms`, expiring what has finished). A delayed
    /// emitter whose start is still in the future is retained
    /// by `advance` but excluded here — it has not started yet.
    pub fn from_effects(messages: &[proto::EffectsT], now_ms: u64) -> Self {
        let mut system = transient::TransientSystem::new();
        for m in messages {
            system.ingest(m);
        }
        system.advance(now_ms);
        Self {
            emitters: system
                .active()
                .iter()
                .filter(|e| e.alive(now_ms))
                .cloned()
                .collect(),
            now_ms,
        }
    }

    /// Re-stamp a published snapshot to the frame clock (slice 4):
    /// the session publishes per flush, but frames run between
    /// flushes — without this, a tracer would freeze at its spawn
    /// tile until the next flush. Emitters whose life ended by
    /// `now_ms` are dropped (the published snapshot cannot expire
    /// on its own; it is a frozen set). `now_ms` is in the same
    /// epoch as the emitters' start times (the session clock —
    /// see `ConnectConfig::clock_start`).
    pub fn at(&self, now_ms: u64) -> Self {
        Self {
            emitters: self
                .emitters
                .iter()
                .filter(|e| e.alive(now_ms))
                .cloned()
                .collect(),
            now_ms,
        }
    }

    /// A deterministic demo burst for captures and the gate: an
    /// explosion on the fake-house floor tile (6, 6, 0) and a
    /// tracer projectile crossing the house, both spawned at
    /// t=0; at `now_ms` the projectile is mid-flight.
    pub fn fixture_burst(now_ms: u64) -> Self {
        let mut boom = proto::EffectEventT::default();
        boom.kind = proto::EffectKind::Explosion;
        boom.effect_id = Some("explosion".into());
        boom.from_pos = Some(proto::Vec3iT { x: 6, y: 6, z: 0 });
        boom.to_pos = Some(proto::Vec3iT { x: 6, y: 6, z: 0 });
        boom.duration_ms = 2000;
        let mut tracer = proto::EffectEventT::default();
        tracer.kind = proto::EffectKind::Projectile;
        tracer.effect_id = Some("bullet_tracer".into());
        tracer.from_pos = Some(proto::Vec3iT { x: 2, y: 2, z: 0 });
        tracer.to_pos = Some(proto::Vec3iT { x: 10, y: 10, z: 0 });
        tracer.duration_ms = 1000;
        let mut fx = proto::EffectsT::default();
        fx.seq = 1;
        fx.events = Some(vec![boom, tracer]);
        Self::from_effects(&[fx], now_ms)
    }
}

/// One UI frame prepared for compositing (Phase 2h.4): the store
/// snapshot's tight pixels with the terrain rect already masked
/// (alpha zeroed inside the rect *the frame itself* reported),
/// plus the validated notification data the input router needs.
#[derive(Debug, Clone)]
pub struct UiPrepared {
    pub tight: Vec<u8>,
    pub size: (u32, u32),
    pub mode: proto::UiMode,
    pub terrain_rect: Option<ui_share::TerrainRect>,
    pub seq: u64,
    /// Look-around cursor tile carried by the frame
    /// (2026-11-30): `Some` only while the sim is in
    /// LookAround. The frame args' `look_cursor` is seated
    /// from this in the live loop.
    pub look_cursor: Option<[i32; 3]>,
}

/// A Blitz-rendered menu texture, seated in `CaptureArgs::blitz_ui`
/// for the UI stage (slice 1B retry). The texture is rendered by
/// `BlitzMenuRenderer` on the frame's own device; `size` is its
/// pixel size (the document viewport it was laid out for). `view`
/// is the texture's sRGB view — the compositor samples it, so the
/// stored sRGB bytes decode exactly as the grid UI's do (the
/// texture itself is linear: Vello writes sRGB-encoded values,
/// see `blitz_menu::BLITZ_TEXTURE_FORMAT`).
#[derive(Debug, Clone)]
pub struct BlitzUiFrame {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub size: (u32, u32),
}

/// Build the stub UI store the gates and the windowed demo run
/// against: an in-memory `UiShmStore` holding one synthetic
/// gameplay frame (sidebar + message log, terrain rect unpainted
/// — Route B's shape), plus its `UiFrame` notification. With
/// `opaque_terrain`, the terrain rect is painted opaque red in
/// the stored frame first: compositing must still show the world
/// there, because the mask comes from the frame's own reported
/// rect, not from the stored alpha (gate 2h.4).
pub fn stub_ui_store(
    w: u32,
    h: u32,
    opaque_terrain: bool,
) -> Result<(ui_share::UiShmStore, proto::UiFrameT), String> {
    let store = ui_share::UiShmStore::create_memory(w, h).map_err(|e| e.to_string())?;
    let mut canvas = ui_share::synthetic::draw_gameplay_sidebar(w, h);
    let terrain = ui_share::synthetic::synthetic_terrain_rect(w, h);
    if opaque_terrain {
        canvas.fill_rect(
            terrain.x,
            terrain.y,
            terrain.w,
            terrain.h,
            [200, 30, 30, 255],
        );
    }
    store
        .write_frame_tight(&canvas.pixels, w, h, ui_share::DirtyRect::full(w, h))
        .map_err(|e| e.to_string())?;
    let snap = store.read_latest().map_err(|e| e.to_string())?;
    let note = ui_share::frame::frame_notification(&snap, proto::UiMode::MapInput, Some(terrain), None);
    Ok((store, note))
}

/// The engine's per-notification UI path (docs/phase4-ui.md wiring
/// step 3): validate the `UiFrame` notification against the store,
/// read the newest complete frame, mask its terrain rect. The
/// result is what [`render_frame`] composites and what the input
/// router is configured from.
pub fn prepare_ui(
    store: &ui_share::UiShmStore,
    note: &proto::UiFrameT,
) -> Result<UiPrepared, String> {
    let validated = ui_share::frame::validate_frame(store, note).map_err(|e| e.to_string())?;
    let snap = store.read_latest().map_err(|e| e.to_string())?;
    let tight = ui_share::frame::masked_tight_pixels(&snap, validated.terrain_rect);
    Ok(UiPrepared {
        tight,
        size: (snap.width, snap.height),
        mode: validated.mode,
        terrain_rect: validated.terrain_rect,
        seq: validated.seq,
        look_cursor: validated.look_cursor,
    })
}

// ---------------------------------------------------------------------
// Picking (engine side of gates 2h.2 / 2h.4)
// ---------------------------------------------------------------------

/// The `ui-share` picking camera for the engine's orbit camera
/// (same target/yaw/pitch/distance; the raster/RT FOV is 60°).
pub fn pick_camera(camera: &OrbitCamera) -> ui_share::picking::PickCamera {
    ui_share::picking::PickCamera {
        target: camera.target,
        yaw_deg: camera.yaw_deg,
        pitch_deg: camera.pitch_deg,
        distance: camera.distance,
        fov_y_deg: 60.0,
    }
}

/// Occupancy predicate over the fake-house chunk map, in tile
/// coordinates: a tile is occupied when any block of its z-level
/// segment is non-air (the DDA's stop condition).
pub fn fake_house_occupied() -> impl Fn(i32, i32, i32) -> bool {
    let map = crate::world::build_fake_house(mesher::scale::WorldScale::default());
    move |x: i32, y: i32, z: i32| {
        let per = mesher::scale::WorldScale::default().blocks_per_z_level as i32;
        let level = z - crate::world::HOUSE_MIN_GAME_Z;
        if level < 0 {
            return false;
        }
        let coord = [
            x.div_euclid(mesher::chunk::CHUNK_W as i32),
            y.div_euclid(mesher::chunk::CHUNK_H as i32),
        ];
        let Some(chunk) = map.chunks.get(&coord) else {
            return false;
        };
        let (lx, ly) = (
            x.rem_euclid(mesher::chunk::CHUNK_W as i32),
            y.rem_euclid(mesher::chunk::CHUNK_H as i32),
        );
        (0..per).any(|b| !chunk.grid.get(lx, ly, level * per + b).is_air())
    }
}

/// Alpha picking against a billboard scene (gate 2h.2's engine
/// half): compose each entity through a fresh `CompositeCache`
/// (the same cache the render path feeds from exported overlay
/// lists), build its instance, and return the nearest entity whose
/// *opaque* sprite pixels the ray crosses — transparent pixels
/// pass through.
pub fn pick_billboard_entity(
    scene: &BillboardScene,
    camera: &OrbitCamera,
    ray_origin: Vec3,
    ray_dir: Vec3,
) -> Option<u64> {
    let eye = camera.eye();
    let mut cache = billboard::composite::CompositeCache::new();
    let mut owned = Vec::new();
    for e in &scene.entities {
        let (comp, _missing) =
            cache.get_or_compose(&scene.atlas, &e.sprite_id, &e.overlays, e.facing);
        let inst = billboard::instance::entity_instance(
            e,
            &comp,
            [0.0, 0.0, 1.0, 1.0],
            eye,
            scene.time_s,
            billboard::instance::TILE_PIXEL_SIZE,
        );
        owned.push((inst, comp));
    }
    let refs: Vec<(
        &billboard::instance::BillboardInstance,
        &billboard::composite::Composite,
    )> = owned.iter().map(|(i, c)| (i, c.as_ref())).collect();
    billboard::instance::pick_any(ray_origin, ray_dir, &refs, eye)
}

// ---------------------------------------------------------------------
// Frame outcome
// ---------------------------------------------------------------------

/// Per-frame scratch owned by the live windowed loop (E1, slice
/// 4): the billboard pack (composite cache + packed atlas),
/// the uploaded packed-atlas texture, and the field/quad
/// instance buffers — all reused across frames with `clear()`,
/// capacity retained, instead of fresh allocations per frame.
/// One-shot callers (headless captures) pass `None` and get the
/// per-call behaviour. The instance/shadow `Vec`s inside a
/// built billboard frame are still fresh per call (small: one
/// struct per entity) — only the big buffers are hoisted.
#[derive(Default)]
pub struct FrameScratch {
    pub billboard_pack: billboard::scene::BillboardPack,
    pub atlas_cache: billboard::render::AtlasTextureCache,
    pub field_instances: Vec<fx::render::FieldInstGpu>,
    pub quad_instances: Vec<fx::render::EffectQuadGpu>,
    /// TAA lane: persistent history + jitter sequence,
    /// held by the caller/App scratch across frames —
    /// never in cloned `CaptureArgs`.
    pub taa: crate::taa::TaaState,
    /// FSR input textures + pipelines, pooled across frames
    /// (dispatch plan slice 1; see `crate::fsr::FsrScratch`).
    pub fsr: crate::fsr::FsrScratch,
    /// Volumetric fog pipelines + pooled textures (slice
    /// 1), created lazily on the first fog-on frame so
    /// fog-off frames allocate nothing.
    pub fog: Option<crate::fog::FogPass>,
    /// Chunk mesh cache (perf programme cache slice):
    /// pre-bake chunk meshes held across publishes so
    /// unchanged chunks skip meshing on the raster wire
    /// path. Content-keyed; destruction invalidates
    /// exactly the affected chunks.
    pub chunk_mesh_cache: mesher::chunk_cache::ChunkMeshCache,
}

impl FrameScratch {
    pub fn new() -> Self {
        Self::default()
    }
}

/// What one composed frame measured about itself.
#[derive(Debug, Clone, Default)]
pub struct FrameStats {
    /// Passes actually executed, in execution order — a subsequence
    /// of [`FRAME_ORDER`] (equal to it when every layer is on).
    pub passes: Vec<FramePass>,
    /// Billboard instances drawn (creatures + item piles +
    /// Stage F part 2 decorations).
    pub billboards: usize,
    /// Time inside the UI stage (upload + composite + GPU wait) —
    /// gate 4.12's in-loop measurement point (Phase 2h.4).
    pub ui_stage: Duration,
    /// Raster mesh stats for the world pass (RT reports leaves in
    /// `FrameOutcome::quads` instead).
    pub mesh_stats: Option<MeshStats>,
    /// Phase 8 wiring: vehicle models stamped into the world
    /// pass, and the tiles they occupy.
    pub vehicles: usize,
    pub vehicle_tiles: usize,
    /// Phase 8 wiring: transient emitters drawn in the fields
    /// pass.
    pub transients: usize,
    /// Slice 4: oriented effect quads drawn in the effect-quad
    /// pass (slashes + streaks).
    pub effect_quads: usize,
    /// Look-cursor overlay (2026-11-30): the marker was drawn
    /// this frame (between billboards and post).
    pub look_cursor: bool,
    /// FP held-item view (fp-review fix 4): the wielded
    /// sprite quad was drawn this frame.
    pub held_item: bool,
    /// First-person centre crosshair (Phase 4): drawn this
    /// frame (FP seated, no menu owning the screen).
    pub crosshair: bool,
    /// The centre pick's game tile when the crosshair drew
    /// and the ray hit a block within range (`None` = sky /
    /// out of range / no wire scene to pick against).
    /// Engine-side only — never sent as a `PickResult`.
    pub crosshair_pick: Option<[i32; 3]>,
    /// FSR frame info when the upscale branch ran (dispatch
    /// plan slice 1); `None` on native/render_scale frames.
    pub fsr: Option<FsrFrameInfo>,
    /// FSR was requested but the frame fell back to native
    /// (software tracer / raster): `render_frame_scaled`
    /// re-renders at display size and latches the fallback in
    /// the scratch. Internal signal, not a presented frame.
    pub fsr_fell_back: bool,
    /// Volumetric fog (slice 1): measured fog pass wall ms
    /// when `FogSettings::measure` was seated; `None`
    /// otherwise (including fog Off).
    pub fog_ms: Option<f64>,
    /// Fog gate: the hardware RT
    /// pipeline produced the world frame (false on
    /// raster / software RT / HW fallback).
    pub hw_rt_ran: bool,
    /// HDR frame: TAA was requested but forced off (plan
    /// phase 2 — history/sharpening assume 0..1). The
    /// forced-off is also logged once per process.
    pub hdr_taa_forced_off: bool,
    /// HDR frame: FSR was requested but forced off (same
    /// reasoning); the frame rendered native.
    pub hdr_fsr_forced_off: bool,
}

/// What the FSR branch did this frame (gate + log surface).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FsrFrameInfo {
    pub mode: hwrt::FsrMode,
    pub render_size: (u32, u32),
    pub display_size: (u32, u32),
    pub jitter: [f32; 2],
    pub reset: bool,
}

/// One composed frame: the final color texture (post-UI), ready
/// to present ([`PresentBlit`]) or read back (capture).
pub struct FrameOutcome {
    pub texture: wgpu::Texture,
    pub size: (u32, u32),
    /// The composed texture's format (`args.scene_format`):
    /// SDR `Rgba8UnormSrgb` or HDR `Rgba16Float`. Readback
    /// and present key on it.
    pub format: wgpu::TextureFormat,
    /// Raster: mesh quads drawn. RT: tree leaves (voxels) traced.
    pub quads: usize,
    /// RT only (0 / 0.0 on the raster path): tree nodes,
    /// tree-build time in ms, and chunks the slice-2 frustum
    /// prune removed (D7) — the capture CLI prints them for RT.
    pub rt_nodes: usize,
    pub rt_build_ms: f64,
    pub rt_culled_chunks: usize,
    pub stats: FrameStats,
    /// Wall-line LOD fine set this frame seated (empty
    /// when wall panels/LOD off or no wire walls): the
    /// live loop feeds it back as the next frame's
    /// hysteresis previous set (`CaptureArgs::wall_lod`).
    pub wall_lod_fine_set: std::collections::BTreeSet<(i32, i32, i32)>,
}

// ---------------------------------------------------------------------
// Shared helpers (moved from capture.rs — one composition, one copy)
// ---------------------------------------------------------------------

/// The effect defs a frame runs with, if fx is enabled: direct
/// defs win over the `effects.json` path.
pub(crate) fn fx_defs(
    args: &CaptureArgs,
) -> Result<Option<Vec<fx::effect::EffectDef>>, CaptureError> {
    if let Some(defs) = &args.effects_defs {
        return Ok(Some(defs.clone()));
    }
    if let Some(path) = &args.effects {
        return Ok(Some(
            crate::fxwire::load_defs(path).map_err(CaptureError::Device)?,
        ));
    }
    // Live wire world (2026-12-26): the launchers seat the
    // texture pack but never `--effects`, so live fields had
    // no defs and fire rendered spill-only. A wire frame with
    // a textures dir loads the pack's own `effects.json` —
    // the same file the explicit flag names. Fixture frames
    // are untouched (no wire = no auto-load, goldens keep
    // their exact seating), and a pack without the file
    // stays defs-less rather than erroring.
    if args.wire.is_some() {
        if let Some(dir) = &args.textures {
            let path = dir.join("effects.json");
            if path.exists() {
                return Ok(Some(
                    crate::fxwire::load_defs(&path).map_err(CaptureError::Device)?,
                ));
            }
        }
    }
    Ok(None)
}

/// The frame's camera (shared framing for both renderers —
/// the RT camera is built from the same values). First-person
/// Phase 0: a seated `args.fp` is the frame's camera; without
/// one this is exactly the pre-Phase-0 orbit camera (target
/// Y = 1.0, the duplicated seating in `rt::capture_camera`
/// now reads this same mode, so the two cannot drift).
pub(crate) fn capture_camera_mode(args: &CaptureArgs) -> CameraMode {
    if let Some(fp) = args.fp {
        return CameraMode::FirstPerson(fp);
    }
    let mut camera = OrbitCamera::new(Vec3::new(args.camera_target.0, 1.0, -args.camera_target.1));
    camera.yaw_deg = args.yaw_deg;
    camera.pitch_deg = args.pitch_deg;
    camera.distance = args.distance;
    camera.clamp();
    CameraMode::Orbit(camera)
}

/// Read an offscreen texture back into an image (+ its distinct
/// color count).
pub fn readback_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: (u32, u32),
) -> Result<(image::RgbaImage, usize), CaptureError> {
    let (width, height) = size;
    let unpadded = width * 4;
    let padded = unpadded.div_ceil(256) * 256;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("frame-staging"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("frame-copy"),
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
    let map_result: Result<(), wgpu::BufferAsyncError> = rx.recv()
        .map_err(|_| CaptureError::Readback("map channel closed".into()))?;
    map_result.map_err(|e| CaptureError::Readback(e.to_string()))?;

    let mut pixels = Vec::with_capacity((unpadded * height) as usize);
    {
        let data = slice
        .get_mapped_range()
        .map_err(|e| CaptureError::Readback(e.to_string()))?;
        for row in 0..height as usize {
            let start = row * padded as usize;
            pixels.extend_from_slice(&data[start..start + unpadded as usize]);
        }
    }
    staging.unmap();

    let distinct: std::collections::HashSet<[u8; 4]> = pixels
        .chunks_exact(4)
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect();
    let img = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| CaptureError::Readback("pixel buffer size mismatch".into()))?;
    Ok((img, distinct.len()))
}

/// Read an HDR (`Rgba16Float`) offscreen texture back as
/// linear f32 pixels (plan phase 2: offscreen HDR capture
/// with float readback, so tests need no HDR monitor).
pub fn readback_rgba_f32(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: (u32, u32),
) -> Result<Vec<[f32; 4]>, CaptureError> {
    let (width, height) = size;
    let unpadded = width * 8; // rgba16float: 4 channels x 2 bytes
    let padded = unpadded.div_ceil(256) * 256;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("frame-staging-hdr"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("frame-copy-hdr"),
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
    let map_result: Result<(), wgpu::BufferAsyncError> = rx
        .recv()
        .map_err(|_| CaptureError::Readback("map channel closed".into()))?;
    map_result.map_err(|e| CaptureError::Readback(e.to_string()))?;
    let mut pixels = Vec::with_capacity((width * height) as usize);
    {
        let data = slice
            .get_mapped_range()
            .map_err(|e| CaptureError::Readback(e.to_string()))?;
        for row in 0..height as usize {
            let start = row * padded as usize;
            for x in 0..width as usize {
                let o = start + x * 8;
                let mut px = [0.0f32; 4];
                for (c, slot) in px.iter_mut().enumerate() {
                    let bits = u16::from_le_bytes([data[o + c * 2], data[o + c * 2 + 1]]);
                    *slot = crate::hdr::f16_to_f32(bits);
                }
                pixels.push(px);
            }
        }
    }
    staging.unmap();
    Ok(pixels)
}

// ---------------------------------------------------------------------
// The composition
// ---------------------------------------------------------------------

/// The TAA scene-source identity: a change resets
/// history (world/scene change). Live world edits
/// under the same source do not reset — the resolve's
/// neighborhood clamp rejects stale pixels.
fn taa_scene_key(args: &CaptureArgs) -> String {
    // Black-unseen D6: an inside/outside (or mode) flip is a
    // hard background change — history from the sky side must
    // not smear into the black side, so the flip key rides
    // the scene key and resets TAA. Grid-content changes do
    // NOT ride it (they arrive every snapshot).
    let (mode, outside) = args.background.flip_key();
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{},{}",
        args.snapshot,
        u8::from(args.wire.is_some()),
        args.cutaway_z,
        mode,
        u8::from(outside),
        u8::from(args.wall_cutaway),
        // Wall panels toggle rebuilds the scene; TAA
        // history from the other seating must not smear.
        u8::from(args.wall_panels),
        // LOD radius likewise (a radius change reseats
        // the boundary; per-move band flips are world
        // edits under the neighborhood clamp, as grid
        // changes are).
        args.wall_lod
            .as_ref()
            .map(|l| l.radius().to_bits())
            .unwrap_or(0),
        args.wall_eye_dir[0],
        args.wall_eye_dir[1]
    )
}

/// The frame's resolved background: policy + classification
/// grid (black-unseen, Joey 2026-12-24). One derivation for
/// every renderer, so raster / SW RT / HW RT cannot disagree.
///
/// Resolution: the seated policy's mode always wins
/// (`--background` / fixture `ForceSky` / live `Auto`). In
/// `Auto` with no seated player facts, facts derive here:
/// from the wire scene's actual player tile + outside
/// verdict, else (fixture Auto) from the camera-target tile
/// in the lighting grid — fixtures have no player entity,
/// and `--background auto` on a fixture means "judge from
/// where the camera looks". The grid builds only when the
/// walk can run (Auto + player outside); other modes carry
/// an empty grid and the uniform mode decides alone.
pub fn background_for(
    args: &CaptureArgs,
) -> (lighting::BackgroundPolicy, lighting::BackgroundGrid) {
    let level_blocks = mesher::scale::WorldScale::default().blocks_per_z_level as f32;
    // First-person Phase 1 (item 4): sky for upward rays
    // crossing no Hidden tile, indoors or out; level/downward
    // misses black. Real roofs occlude (no cutting in FP), so
    // there is no inside/outside gate: the policy seats as
    // Auto with the outside gate forced open, over the FP
    // classification grid (unseen outdoor air above passes,
    // enclosed unseen above blackens, no Enclosed class —
    // nothing is cut open). This overrides the seated
    // background mode in FP (assistant default: the fixture
    // ForceSky default and `--background` are orbit capture
    // controls; an FP frame's background is the FP rule).
    // One derivation for raster / SW RT / HW RT, as orbit.
    // No lighting scene (unlit fixture): empty grid, and the
    // classifier's no-AABB rule is the same horizon rule.
    if let Some(player_tile) = args.scene_policy().player_tile() {
        let policy = lighting::BackgroundPolicy::auto(player_tile, true);
        let grid = match &args.lighting {
            Some(lit) => {
                let min_game_z = args
                    .wire
                    .as_ref()
                    .map(|w| w.min_game_z)
                    .unwrap_or(lit.min_game_z);
                lighting::build_background_grid_fp(
                    &lit.grid,
                    player_tile[2],
                    min_game_z,
                    level_blocks,
                )
            }
            None => lighting::BackgroundGrid::empty(level_blocks),
        };
        return (policy, grid);
    }
    let mut policy = args.background;
    if policy.mode != lighting::BackgroundMode::Auto {
        return (policy, lighting::BackgroundGrid::empty(level_blocks));
    }
    if policy.player_tile.is_none() {
        if let Some(wire) = &args.wire {
            let derived = wire.background_policy();
            policy.player_tile = derived.player_tile;
            policy.player_outside = derived.player_outside;
        } else if let Some(lit) = &args.lighting {
            let z = (args.cutaway_z - 1).clamp(
                lit.grid.origin[2],
                lit.grid.origin[2] + lit.grid.size[2] as i32 - 1,
            );
            let tile = [
                args.camera_target.0.floor() as i32,
                args.camera_target.1.floor() as i32,
                z,
            ];
            policy.player_outside = lit.grid.get(tile[0], tile[1], tile[2]).outside;
            policy.player_tile = Some(tile);
        }
    }
    if !policy.player_outside {
        return (policy, lighting::BackgroundGrid::empty(level_blocks));
    }
    if let Some(grid) = &args.background_grid {
        return (policy, (**grid).clone());
    }
    let Some(lit) = &args.lighting else {
        return (policy, lighting::BackgroundGrid::empty(level_blocks));
    };
    // Enclosed volume: the cut-open building footprint at
    // the player's z plus its cut roof column above.
    let mut enclosed: Vec<[i32; 3]> = Vec::new();
    if let Some(wire) = &args.wire {
        if let Some(pz) = wire.roof_cut_player_z {
            for &[x, y] in &wire.roof_cuts {
                enclosed.push([x, y, pz]);
                enclosed.push([x, y, pz + 1]);
            }
        }
    }
    let player_z = policy.player_tile.map(|t| t[2]).unwrap_or(args.cutaway_z);
    let min_game_z = args
        .wire
        .as_ref()
        .map(|w| w.min_game_z)
        .unwrap_or(lit.min_game_z);
    let grid = lighting::build_background_grid(
        &lit.grid,
        args.cutaway_z,
        &enclosed,
        player_z,
        min_game_z,
        level_blocks,
    );
    (policy, grid)
}

/// Derive and seat `args.background_grid` for the live
/// loop (called on publish, not per frame). The cutaway
/// top live is player_z + 1; `args.cutaway_z` is seated
/// from the same player z in `sync_frame_args`.
pub fn seat_background_grid(args: &mut CaptureArgs) {
    let (_, grid) = background_for(args);
    args.background_grid = Some(std::sync::Arc::new(grid));
}

/// Render one composed frame on an existing device/queue. This is
/// the only frame composition in the engine: the capture path and
/// the windowed app both call it (see the module docs).
///
/// Stage A internal resolution: with `args.render_scale > 1` the
/// composition runs at `size / render_scale` (see
/// `render_frame_inner`) and the result is integer-upscaled into a
/// full-size texture with the PresentBlit's nearest sampler — the
/// same blit the windowed app presents with, reused rather than a
/// second upscale path. `render_scale == 1` calls the inner
/// composition directly, byte-for-byte the pre-Stage-A frame.
pub fn render_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
) -> Result<FrameOutcome, CaptureError> {
    render_frame_scaled(device, queue, args, None, None, false)
}

/// [`render_frame`] with a caller-held RT scene cache (the
/// live windowed loop): on the RT path the built scene (trees,
/// textures, pipelines) is reused across frames whose
/// scene-determining inputs are unchanged — see
/// `rt::RtSceneCache`. One-shot callers use [`render_frame`],
/// which builds per call exactly as before.
///
/// This is the LIVE entry: the hardware RT pipeline is
/// preferred by default (Joey, 2026-12-14), including its
/// async readback ring, which returns the previous submitted
/// frame (one frame of latency by design). A live frame is
/// therefore NOT pixel-identical to the one-shot software
/// oracle — different tracer, and one frame behind on
/// per-frame inputs (camera, sky, emitters). Callers that
/// need the cache identity contract (cached == uncached,
/// bit for bit) use [`render_frame_with_rt_cache_oracle`].
pub fn render_frame_with_rt_cache(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    rt_cache: &mut Option<crate::rt::RtSceneCache>,
    scratch: Option<&mut FrameScratch>,
) -> Result<FrameOutcome, CaptureError> {
    render_frame_scaled(device, queue, args, Some(rt_cache), scratch, true)
}

/// [`render_frame_with_rt_cache`] on the software tracer —
/// the cache/gate oracle entry, mirroring
/// `rt::render_rt_frame_cached` vs
/// `rt::render_rt_frame_cached_live`. The cached frame is
/// pixel-identical to the uncached [`render_frame`] of the
/// same args (same tracer, same composition; only the scene
/// build is reused), which is the identity the rt_cache gate
/// proves. `CDDA_VOXEL_HW_RT=1` still forces hardware (the
/// documented override wins over both entries), and an FSR
/// mode still implies the hardware path.
pub fn render_frame_with_rt_cache_oracle(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    rt_cache: &mut Option<crate::rt::RtSceneCache>,
    scratch: Option<&mut FrameScratch>,
) -> Result<FrameOutcome, CaptureError> {
    render_frame_scaled(device, queue, args, Some(rt_cache), scratch, false)
}

/// [`render_frame`] with a caller-held [`FrameScratch`] and
/// no RT scene cache: the uncached half of a multi-frame
/// oracle sequence (TAA history lives in the scratch, so a
/// cached-vs-uncached TAA identity proof needs the same
/// scratch sequence on both sides). Software tracer, like
/// [`render_frame`].
pub fn render_frame_oracle(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    scratch: Option<&mut FrameScratch>,
) -> Result<FrameOutcome, CaptureError> {
    render_frame_scaled(device, queue, args, None, scratch, false)
}

fn render_frame_scaled(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    mut rt_cache: Option<&mut Option<crate::rt::RtSceneCache>>,
    mut scratch: Option<&mut FrameScratch>,
    hw_preferred: bool,
) -> Result<FrameOutcome, CaptureError> {
    // FSR internal resolution (dispatch plan slice 1): the
    // second internal-resolution branch beside render_scale.
    // Display size stays args.size; the world + overlays
    // compose at fsr_mode.render_size(display) inside
    // render_frame_inner, which upscales and runs post/UI at
    // display size (D1=A). FSR on forces render_scale = 1
    // (D4=A: never stack). FSR is hw-RT-only: the raster
    // renderer, a latched fallback, or a software-tracer
    // frame (signalled via stats.fsr_fell_back) forces the
    // native path, logged once.
    // HDR plan phase 2: FSR forced off in HDR (its colour
    // format/history assume 0..1); native render, logged.
    let fsr_mode = crate::fsr::effective_mode(args.fsr_mode);
    if args.hdr() && fsr_mode.is_on() {
        static LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        crate::hdr::log_once(
            &LOGGED,
            "FSR forced off in HDR (this version); rendering native",
        );
        let mut native_args = args.clone();
        native_args.fsr_mode = hwrt::FsrMode::Off;
        let mut outcome =
            render_frame_scaled(device, queue, &native_args, rt_cache, scratch, hw_preferred)?;
        outcome.stats.hdr_fsr_forced_off = true;
        return Ok(outcome);
    }
    if fsr_mode.is_on() {
        let latched = scratch.as_deref().is_some_and(|s| s.fsr.native_fallback);
        if args.renderer != RendererKind::Rt {
            crate::fsr::log_native_fallback_once(
                "FSR requested with the raster renderer (FSR is hw-RT-only)",
            );
        } else if !latched {
            let display_size = (args.size.0.max(1), args.size.1.max(1));
            let mut inner_args = args.clone();
            inner_args.size = fsr_mode.render_size(display_size);
            inner_args.render_scale = 1;
            inner_args.fsr_mode = fsr_mode;
            // The pooled FSR inputs live in the scratch; a
            // one-shot caller without one gets a local.
            let mut owned_scratch;
            let scratch_ref: &mut FrameScratch = match scratch.as_deref_mut() {
                Some(s) => s,
                None => {
                    owned_scratch = FrameScratch::new();
                    &mut owned_scratch
                }
            };
            let outcome = render_frame_inner(
                device,
                queue,
                &inner_args,
                rt_cache.as_mut().map(|c| &mut **c),
                Some(scratch_ref),
                Some(display_size),
                hw_preferred,
            )?;
            if !outcome.stats.fsr_fell_back {
                return Ok(outcome);
            }
            // Software tracer produced the frame: latch and
            // re-render native at display size below.
            scratch_ref.fsr.native_fallback = true;
            let mut native_args = args.clone();
            native_args.size = display_size;
            native_args.render_scale = 1;
            native_args.fsr_mode = hwrt::FsrMode::Off;
            return render_frame_inner(
                device,
                queue,
                &native_args,
                rt_cache,
                Some(scratch_ref),
                None,
                hw_preferred,
            );
        }
        // FSR requested but native: render_scale stays forced
        // to 1 (D4) and the tracer must not jitter.
        let mut native_args = args.clone();
        native_args.render_scale = 1;
        native_args.fsr_mode = hwrt::FsrMode::Off;
        return render_frame_inner(device, queue, &native_args, rt_cache, scratch, None, hw_preferred);
    }
    let scale = args.render_scale.max(1);
    if scale == 1 {
        return render_frame_inner(device, queue, args, rt_cache, scratch, None, hw_preferred);
    }
    let mut inner_args = args.clone();
    inner_args.size = ((args.size.0 / scale).max(1), (args.size.1 / scale).max(1));
    inner_args.render_scale = 1;
    // TAA lane: render_scale > 1 is the deliberate
    // pixel look — TAA no-ops there (declared), so the
    // inner composition must not see the row as on
    // just because its own scale reads 1.
    inner_args.aa_mode = crate::video::AaMode::Off;
    let inner = render_frame_inner(
        device,
        queue,
        &inner_args,
        rt_cache.as_mut().map(|c| &mut **c),
        scratch,
        None,
        hw_preferred,
    )?;
    let (width, height) = (args.size.0.max(1), args.size.1.max(1));
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("frame-upscaled"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: args.scene_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    PresentBlit::new(device, args.scene_format).draw(device, queue, &inner.texture, &view);
    Ok(FrameOutcome {
        texture,
        size: (width, height),
        format: args.scene_format,
        quads: inner.quads,
        rt_nodes: inner.rt_nodes,
        rt_build_ms: inner.rt_build_ms,
        rt_culled_chunks: inner.rt_culled_chunks,
        stats: inner.stats,
        wall_lod_fine_set: inner.wall_lod_fine_set,
    })
}

/// `fsr_display`: `Some(display_size)` runs the FSR branch —
/// `args.size` is the render size, the world + overlays
/// compose there, then upscale to `display_size` for post/UI
/// (D1=A). The caller (`render_frame_scaled`) guarantees the
/// RT renderer and a scratch for the pooled inputs.
fn render_frame_inner(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    rt_cache: Option<&mut Option<crate::rt::RtSceneCache>>,
    scratch: Option<&mut FrameScratch>,
    fsr_display: Option<(u32, u32)>,
    hw_preferred: bool,
) -> Result<FrameOutcome, CaptureError> {
    let defs = fx_defs(args)?;
    let mut stats = FrameStats::default();

    // TAA lane: the effective-AA decision (row on,
    // native render scale, FSR dispatch not live) and
    // this frame's plan (jitter + reset verdict) from
    // the caller's scratch history. One-shot callers
    // without scratch get a fresh state: a single
    // jittered reset frame, honestly. AA Off clears
    // any held history, so toggling back on resets.
    // HDR plan phase 2: TAA forced off in HDR (history and
    // sharpening assume 0..1); logged once, flagged in stats.
    if args.hdr() && args.aa_mode != crate::video::AaMode::Off {
        static LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        crate::hdr::log_once(
            &LOGGED,
            "TAA forced off in HDR (this version)",
        );
        stats.hdr_taa_forced_off = true;
    }
    let taa_on = !args.hdr()
        && fsr_display.is_none()
        && crate::video::taa_effective(
            args.aa_mode,
            args.render_scale,
            crate::fsr::dispatch_live(),
        );
    let mut owned_scratch = FrameScratch::new();
    let mut scratch = scratch;
    if taa_on && scratch.is_none() {
        scratch = Some(&mut owned_scratch);
    }
    if args.aa_mode == crate::video::AaMode::Off {
        if let Some(s) = scratch.as_mut() {
            s.taa.invalidate();
        }
    }
    let scene_key = taa_scene_key(args);
    let taa_plan = if taa_on {
        let camera = capture_camera_mode(args);
        scratch
            .as_ref()
            .map(|s| s.taa.begin(&camera, args.size, args.renderer, &scene_key))
    } else {
        None
    };
    // The TAA state rides beside the scratch (taken
    // out, restored after compositing) so the resolve
    // can borrow it while the overlay passes borrow
    // the scratch's other fields.
    let mut taa_state = if taa_plan.is_some() {
        scratch.as_mut().map(|s| std::mem::take(&mut s.taa))
    } else {
        None
    };
    let restore_taa = |scratch: &mut Option<&mut FrameScratch>,
                           state: &mut Option<crate::taa::TaaState>| {
        if let (Some(s), Some(state)) = (scratch.as_mut(), state.take()) {
            s.taa = state;
        }
    };

    // Phase 10 (§6): the frame's sky, evaluated ONCE here from
    // `CaptureArgs::sky` and shared by both renderer paths (the
    // RT branch's tracer reads the same `args.sky` scene through
    // `SkyScene::uniforms`, slice 10.4). No sky scene = the §6
    // neutral default (legacy stops, legacy-equivalent GI).
    let sky_uniforms = args
        .sky
        .as_ref()
        .map(|s| s.uniforms())
        .unwrap_or_else(lighting::SkyUniforms::neutral);

    // F1 E3 pre-world void: live session, no wire world yet --
    // skip the world render entirely (the fixture house must
    // never show behind the main menu, and tracing it at menu
    // frame rates is pure waste). Black frame through the same
    // post/UI composite: grid fallback or Blitz menu over void.
    if args.pre_world_void && args.wire.is_none() {
        let (width, height) = args.size;
        let color = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("frame-pre-world-void"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: args.scene_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = color.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame-pre-world-void-clear"),
        });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frame-pre-world-void-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
        }
        queue.submit([encoder.finish()]);
        stats.passes.push(FramePass::World);
        let camera = capture_camera_mode(args);
        let current = composite_post_ui(
            device,
            queue,
            args,
            None,
            &camera,
            color,
            None,
            args.size,
            &mut stats,
            None,
            None,
        )?;
        return Ok(FrameOutcome {
            texture: current,
            size: args.size,
            format: args.scene_format,
            quads: 0,
            rt_nodes: 0,
            rt_build_ms: 0.0,
            rt_culled_chunks: 0,
            stats,
            wall_lod_fine_set: Default::default(),
        });
    }

    if args.renderer == RendererKind::Rt {
        // Phase 9 slice 3 (9.5): fine props are wired for RT —
        // `render_rt_frame` resolves the effective prop scene
        // (explicit `props`, else the fixture scene under
        // `--fine-props`) and builds the two-tree scene.
        // World (RT): trace the frame, copy its color into an
        // engine-format target, and — when a downstream pass needs
        // depth (fields depth-fade, billboard depth test, post
        // DoF) — convert the tracer's linear depth buffer into the
        // projected-depth texture those passes consume (2g.1).
        // Phase 10 (10.6): a seated sky reaches the tracer
        // through the grid-space entry point — before 10.6
        // this branch called the no-sky entry, so an RT frame
        // through the live loop always rendered under the
        // renderer's built-in neutral sky whatever `args.sky`
        // said (the 10.4 gates called the sky entry directly
        // and never saw it). No seated sky keeps the exact
        // pre-10.6 call, so the §6 default is byte-unchanged.
        // Addendum 11 (emitter prototype): the frame's emitters
        // ride the same entry, converted to grid space here like
        // the sky block beside them. With neither a sky nor an
        // emitter scene seated this stays exactly the pre-10.6
        // call; with a sky only, the sky/emitters entry receives
        // `emitters: None`, which is `render_rt_frame_sky`'s own
        // inner path.
        let frame_emitters = frame_emitters(args);
        let emitter_uniforms = if frame_emitters.is_empty() {
            None
        } else {
            Some(
                lighting::EmitterUniforms::from_emitters(&frame_emitters).to_grid_space(),
            )
        };
        let sky_grid_uniforms = args.sky.as_ref().map(|s| s.uniforms_grid_space());
        // Slice 2 (D2=A): the frame's frustum, built from the
        // same camera values the tracer uses
        // (`rt::capture_camera`), so the frustum and the traced
        // rays agree by construction. The one-shot path below
        // prunes the RT tree to it; the cached (live) path
        // passes no frustum and keeps the full tree. The aspect
        // comes from `args.size` — the size this inner call
        // actually renders at (render_scale already applied by
        // the caller) — exactly as `render_built_rt` computes it.
        let camera = capture_camera_mode(args);
        let aspect = (args.size.0.max(1) as f32) / (args.size.1.max(1) as f32);
        let frustum = Frustum::from_camera_mode(&camera, aspect);
        // A caller-held cache (the live loop) traces from the
        // held scene — the cached entry subsumes the sky/emitter
        // call, since both are per-frame uniforms there.
        // Without a cache slot, one-shot callers keep the exact
        // build-per-call behaviour of the two entries below.
        // `hw_preferred` selects the live cached entry
        // (hardware RT preferred, async-ring latency) vs the
        // oracle cached entry (software tracer, pixel-
        // identical to the uncached frame) — the rt-level
        // `render_rt_frame_cached_live` /
        // `render_rt_frame_cached` split, threaded through
        // the composition. One-shot callers are always the
        // oracle.
        let frame = match (rt_cache, taa_plan) {
            (Some(cache), Some(plan)) if hw_preferred => {
                crate::rt::render_rt_frame_cached_live_jittered(
                    device,
                    queue,
                    args,
                    sky_grid_uniforms.as_ref(),
                    emitter_uniforms.as_ref(),
                    cache,
                    plan.jitter,
                )?
            }
            (Some(cache), Some(plan)) => {
                crate::rt::render_rt_frame_cached_jittered(
                    device,
                    queue,
                    args,
                    sky_grid_uniforms.as_ref(),
                    emitter_uniforms.as_ref(),
                    cache,
                    plan.jitter,
                )?
            }
            (Some(cache), None) if hw_preferred => crate::rt::render_rt_frame_cached_live(
                device,
                queue,
                args,
                sky_grid_uniforms.as_ref(),
                emitter_uniforms.as_ref(),
                cache,
            )?,
            (Some(cache), None) => crate::rt::render_rt_frame_cached(
                device,
                queue,
                args,
                sky_grid_uniforms.as_ref(),
                emitter_uniforms.as_ref(),
                cache,
            )?,
            (None, Some(plan)) => crate::rt::render_rt_frame_sky_emitters_jittered(
                device,
                queue,
                args,
                sky_grid_uniforms.as_ref(),
                emitter_uniforms.as_ref(),
                Some(&frustum),
                plan.jitter,
            )?,
            (None, None) if sky_grid_uniforms.is_none() && emitter_uniforms.is_none() => {
                crate::rt::render_rt_frame(device, queue, args, Some(&frustum))?
            }
            (None, None) => crate::rt::render_rt_frame_sky_emitters(
                device,
                queue,
                args,
                sky_grid_uniforms.as_ref(),
                emitter_uniforms.as_ref(),
                Some(&frustum),
            )?,
        };
        stats.hw_rt_ran = frame.hw_ran;
        let (width, height) = frame.size;
        let color_texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("frame-rt-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: args.scene_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        // HDR plan phase 2: SDR copies encoded bytes
        // (Rgba8Unorm -> Rgba8UnormSrgb, reinterpreted);
        // HDR copies float-to-float (Rgba16Float ->
        // Rgba16Float, linear highlights preserved).
        debug_assert_eq!(
            frame.color_format,
            if args.hdr() {
                wgpu::TextureFormat::Rgba16Float
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            }
        );
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame-rt-copy"),
        });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &frame.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        stats.passes.push(FramePass::World);

        // FSR branch: depth is always needed (overlay tests at
        // render res + display depth for post, D1=A).
        let needs_depth = defs.is_some()
            || args.billboards.is_some()
            || args.transients.is_some()
            || args.look_cursor.is_some()
            || args.effective_ao_mode() == crate::video::AoMode::Gtao
            || args.fog_enabled()
            || taa_plan.is_some()
            || fsr_display.is_some();
        let depth = if needs_depth {
            let (depth_texture, depth_view) = render::create_depth_texture(device, (width, height));
            crate::fxwire::RtDepthConvert::new(device).draw(
                device,
                queue,
                &frame.depth,
                frame.max_dist,
                &frame.camera,
                (width, height),
                &depth_view,
            );
            Some((depth_texture, depth_view))
        } else {
            None
        };
        if let Some(v) = &args.vehicles {
            stats.vehicles = v.models.len();
            let tiles: std::collections::BTreeSet<[i32; 3]> = v
                .models
                .iter()
                .flat_map(|m| m.parts.iter().map(|p| p.abs_pos))
                .collect();
            stats.vehicle_tiles = tiles.len();
        }
        // TAA lane: HW RT motion vectors, read directly
        // from the trace's Rg32Float texture (Step 3
        // handover; the SW path leaves it None and the
        // resolve reprojects by depth instead).
        let motion = if taa_plan.is_some() {
            frame
                .motion
                .as_ref()
                .map(|texture| texture.create_view(&Default::default()))
        } else {
            None
        };
        // FSR branch (dispatch plan slice 1): build the input
        // textures from the hwrt frame, composite overlays at
        // render res writing the reactive mask, upscale, then
        // post/UI at display res (D1=A). A software-tracer
        // frame (fsr_mode Off, no MVs) signals fell_back; the
        // caller re-renders native and latches.
        if let Some(display_size) = fsr_display {
            if !frame.fsr_mode.is_on() || frame.motion.is_none() {
                crate::fsr::log_native_fallback_once(
                    "FSR requested but the software tracer produced the frame \
                     (hardware RT unavailable or forced off)",
                );
                stats.fsr_fell_back = true;
                return Ok(FrameOutcome {
                    texture: color_texture,
                    size: (width, height),
                    format: args.scene_format,
                    quads: frame.leaves,
                    rt_nodes: frame.nodes,
                    rt_build_ms: frame.build_ms,
                    rt_culled_chunks: frame.culled_chunks,
                    stats,
                    wall_lod_fine_set: frame.wall_lod_fine_set.clone(),
                });
            }
            let scratch_ref = scratch
                .as_deref_mut()
                .expect("FSR branch requires a FrameScratch for pooled inputs");
            scratch_ref
                .fsr
                .prepare_inputs(device, queue, &frame, display_size, args.scene_format);
            let reactive_view = scratch_ref
                .fsr
                .inputs
                .as_ref()
                .expect("inputs prepared")
                .reactive_view();
            stats.fsr = Some(FsrFrameInfo {
                mode: frame.fsr_mode,
                render_size: (width, height),
                display_size,
                jitter: frame.jitter,
                reset: frame.reset,
            });
            // Slice 4 (plan D3=A): overlays reuse the frustum
            // declared above — same camera, same aspect.
            let composed = composite_world_overlays(
                device,
                queue,
                args,
                defs.as_deref(),
                &camera,
                &frustum,
                color_texture,
                depth.as_ref(),
                (width, height),
                &mut stats,
                Some(&mut *scratch_ref),
                Some(&reactive_view),
                None,
            )?;
            let upscaled = scratch_ref.fsr.upscale_pass_through(
                device,
                queue,
                &composed,
                display_size,
                args.scene_format,
            );
            stats.passes.push(FramePass::Upscale);
            let display_depth_view = depth.as_ref().map(|(_, view)| {
                scratch_ref.fsr.display_depth_view(
                    device,
                    queue,
                    view,
                    (width, height),
                    display_size,
                    args.scene_format,
                )
            });
            let texture = composite_post_ui(
                device,
                queue,
                args,
                defs.as_deref(),
                &camera,
                upscaled,
                display_depth_view.as_ref(),
                display_size,
                &mut stats,
                None,
                None,
            )?;
            return Ok(FrameOutcome {
                texture,
                size: display_size,
                format: args.scene_format,
                quads: frame.leaves,
                rt_nodes: frame.nodes,
                rt_build_ms: frame.build_ms,
                rt_culled_chunks: frame.culled_chunks,
                stats,
                wall_lod_fine_set: frame.wall_lod_fine_set.clone(),
            });
        }
        // Slice 4 (plan D3=A): the overlays reuse the frustum
        // declared above for the slice-2 tree prune — same
        // camera, same aspect (frame.size is args.size), one
        // extraction, so tree and overlays always agree.
        let texture = composite_overlays(
            device,
            queue,
            args,
            defs.as_deref(),
            &camera,
            &frustum,
            color_texture,
            depth,
            (width, height),
            &mut stats,
            match &mut scratch {
                Some(s) => Some(&mut **s),
                None => None,
            },
            match (taa_state.as_mut(), taa_plan) {
                (Some(state), Some(plan)) => Some((state, plan)),
                _ => None,
            },
            motion,
        )?;
        restore_taa(&mut scratch, &mut taa_state);
        return Ok(FrameOutcome {
            texture,
            size: (width, height),
            format: args.scene_format,
            quads: frame.leaves,
            rt_nodes: frame.nodes,
            rt_build_ms: frame.build_ms,
            rt_culled_chunks: frame.culled_chunks,
            stats,
            wall_lod_fine_set: frame.wall_lod_fine_set.clone(),
        });
    }

    // World (raster): same world, same meshing as the pre-2h
    // capture — scene preparation is shared with the windowed
    // remesh (`scene_prep`), and with a lighting scene it is the
    // lit preparation (visibility mask + per-vertex bake, 2h.3).
    // Scene policy (fp-review fix 3): FP raster takes the RT
    // build's rules — `All` levels (no cutaway top), both cuts
    // disabled inside the preparation, ceiling exemption,
    // unseen black fill, own-tile omission, build radius.
    // Orbit policy's visible levels are the legacy
    // `HideAbove(0)` selection verbatim.
    let policy = args.scene_policy();
    let visible = policy.visible_levels(args.cutaway_z);
    let mut renderer = Renderer::new(device, args.scene_format);
    // Slice 3 (plan D1=A, mesh-time culling): the camera is
    // built BEFORE the `prepare_raster_*` dispatch (it was
    // built after meshing before this slice) and its frustum
    // is passed into the wire / fixture preparation, so
    // off-screen chunks are never meshed. The RT branch above
    // is untouched by slice 3; the sky pass is not chunk
    // geometry and takes no frustum. The overlay passes take
    // this same frustum (slice 4) via `composite_overlays`.
    let camera = capture_camera_mode(args);
    let aspect = (args.size.0.max(1) as f32) / (args.size.1.max(1) as f32);
    let frustum = Frustum::from_camera_mode(&camera, aspect);
    // Wire-fed source (Phase 11 follow-up, Lane A): a seated
    // `wire` scene replaces the fixture-name dispatch below —
    // its map was built from wire data by the caller, and its
    // preparation is `scene_prep::prepare_raster_wire`. Since
    // Lane G the wire scene can carry its OWN furniture prop
    // scene (derived from the snapshot, not name-keyed), and
    // `prepare_raster_wire` stamps it. With no wire scene
    // seated, the preparation is exactly the pre-Lane-A
    // dispatch and the tail below is shared.
    // fp-review fix 5: raster scene preparation is the
    // per-step rebuild on this renderer (chunk cache
    // aside); time it when the timing env is set.
    let fp_step_t0 = std::time::Instant::now();
    let wire_prepared = match &args.wire {
        Some(w) => Some(
            crate::scene_prep::prepare_raster_wire_eye(
                &visible,
                w,
                args.wall_eye_dir,
                args.wall_cutaway,
                args.lighting.as_ref(),
                args.vehicles.as_ref(),
                args.textures.as_deref(),
                Some(&frustum),
                if args.live_emitters_enabled {
                    &args.live_emitters
                } else {
                    &[]
                },
                args.wall_panels,
                args.wall_lod.as_ref(),
                scratch
                    .as_deref_mut()
                    .map(|s| &mut s.chunk_mesh_cache),
                policy,
            )
            .map_err(CaptureError::Device)?,
        ),
        None => None,
    };
    let sample = args.snapshot == "sample-scene";
    // Phase 9 slice 2 (9.10): the effective prop scene — an
    // explicit `props` scene wins regardless of the flag; with
    // only `--fine-props` set, the snapshot's fixture scene is
    // used. With neither, `effective_props` is `None` and the
    // dispatch below is exactly the pre-Phase-9 one.
    // D3-A (2026-12-01, Joey: "Fine props should always be
    // on"): for a TEXTURED capture the fixture scene seats
    // unconditionally — `fine_props` survives only as the
    // opt-in for untextured (palette) captures, where the
    // named gate scenes depend on the flag's old meaning.
    let fixture_props: Option<PropScene> =
        if args.props.is_none() && (args.fine_props || args.textures.is_some()) {
            PropScene::fixture(&args.snapshot)
        } else {
            None
        };
    let effective_props: Option<&PropScene> = args.props.as_ref().or(fixture_props.as_ref());
    // Fixture raster source glow uses the same declared set
    // as fixture RT (fixture emitters plus toggle-gated live
    // emitters), so a headlight lens cannot glow in one
    // renderer and stay paint in the other.
    let source_emitters = frame_emitters(args);
    let mut wall_lod_fine_set = std::collections::BTreeSet::new();
    let (meshes, mstats, spec) = match wire_prepared {
        Some((meshes, mstats, spec, lod_stats)) => {
            wall_lod_fine_set = lod_stats.fine_set;
            (meshes, mstats, spec)
        }
        None => crate::scene_prep::prepare_raster_fixture(
            &visible,
            sample,
            args.lighting.as_ref(),
            effective_props,
            args.textures.as_deref(),
            args.vehicles.as_ref(),
            Some(&frustum),
            &source_emitters,
            policy,
        )
        .map_err(CaptureError::Device)?,
    };
    // Lane V: the effective vehicle scene — a wire world's
    // own vehicles when seated, else the caller's fixture.
    if let Some(v) = args
        .wire
        .as_ref()
        .and_then(|w| w.vehicles.as_ref())
        .or(args.vehicles.as_ref())
    {
        stats.vehicles = v.models.len();
        let tiles: std::collections::BTreeSet<[i32; 3]> = v
            .models
            .iter()
            .flat_map(|m| m.parts.iter().map(|p| p.abs_pos))
            .collect();
        stats.vehicle_tiles = tiles.len();
    }
    if args.macro_debug_height {
        renderer.set_macro_debug_height(true);
    }
    if let Some(spec) = &spec {
        renderer.set_textures(device, queue, spec);
    }
    if crate::scene_policy::fp_step_timing_enabled() {
        if let crate::scene_policy::ScenePolicy::FirstPerson { player_tile } = policy {
            eprintln!(
                "[fp-step] renderer=raster prepare_ms={:.1} quads={} chunks={} \
                 player_tile={player_tile:?} radius={}",
                fp_step_t0.elapsed().as_secs_f64() * 1000.0,
                mstats.quads,
                mstats.chunks,
                crate::scene_policy::FP_BUILD_RADIUS_TILES,
            );
        }
    }
    let gpu_meshes = renderer.upload(device, &meshes);
    let quads = mstats.quads;
    stats.mesh_stats = Some(mstats);

    let (width, height) = (args.size.0.max(1), args.size.1.max(1));
    let color_texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("frame-color"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: args.scene_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let color_view = color_texture.create_view(&Default::default());
    let (depth_texture, depth_view) = render::create_depth_texture(device, (width, height));

    // TAA lane: the raster world (and its sky pass,
    // via the inverse below) samples jittered, the
    // same offset the tracers' rays use.
    let view_proj = match taa_plan {
        Some(plan) => {
            crate::taa::jittered_view_projection(&camera, aspect, plan.jitter, (width, height))
        }
        None => camera.view_projection(aspect),
    };
    renderer.set_view_projection(queue, view_proj, camera.eye());
    // Phase 10 slice 10.3: the frame's sky (background pass +
    // GI uniforms), evaluated once above.
    renderer.set_sky(queue, &sky_uniforms, view_proj.inverse(), (width, height));
    // Black-unseen: classified background (sky only where
    // the walk escapes / player outside). Eye in grid space.
    {
        let (policy, grid) = background_for(args);
        let eye = camera.eye();
        renderer.set_background(
            device,
            queue,
            &policy,
            &grid,
            [eye.x, -eye.z, eye.y],
        );
    }
    // Addendum 11 (emitter prototype): the frame's emitters,
    // converted to mesher world space — the empty block when no
    // emitter scene is seated, so group 3 is always current and
    // an emitter-less frame is byte-identical.
    let emitter_uniforms =
        lighting::EmitterUniforms::from_emitters(&frame_emitters(args))
            .to_mesher_world_space();
    renderer.set_emitters(queue, &emitter_uniforms);
    renderer.draw(device, queue, &gpu_meshes, &color_view, &depth_view);
    stats.passes.push(FramePass::World);

    // Slice 4 (plan D3=A): the overlay passes share the
    // frustum already built above for the raster chunk dispatch
    // — one extraction per frame, chunks + overlays.
    let texture = composite_overlays(
        device,
        queue,
        args,
        defs.as_deref(),
        &camera,
        &frustum,
        color_texture,
        Some((depth_texture, depth_view)),
        (width, height),
        &mut stats,
        match &mut scratch {
            Some(s) => Some(&mut **s),
            None => None,
        },
        match (taa_state.as_mut(), taa_plan) {
            (Some(state), Some(plan)) => Some((state, plan)),
            _ => None,
        },
        None,
    )?;
    restore_taa(&mut scratch, &mut taa_state);
    Ok(FrameOutcome {
        texture,
        size: (width, height),
        format: args.scene_format,
        quads,
        rt_nodes: 0,
        rt_build_ms: 0.0,
        rt_culled_chunks: 0,
        stats,
        wall_lod_fine_set,
    })
}

/// Steps 2–5 of the frame, shared by both renderers: fields,
/// billboards, effect quads (slice 4, when oriented transients
/// are seated), post, UI — in [`FRAME_ORDER`] plus the
/// conditional effect-quad pass in canonical position. `color` is the world
/// pass's output; `depth` is the world depth (projected) the
/// overlay passes test against, present whenever any step that
/// needs it can run. Returns the final texture (the post output
/// when post ran, otherwise the world color texture with the
/// overlays drawn into it).
///
/// Split for FSR (dispatch plan slice 1, D1=A):
/// [`composite_world_overlays`] (fields..cursor, render res,
/// reactive-mask writes) and [`composite_post_ui`] (post + UI,
/// display res) are the two halves; this wrapper runs both at
/// one size, exactly the pre-FSR composition.
#[allow(clippy::too_many_arguments)]
fn composite_overlays(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    defs: Option<&[fx::effect::EffectDef]>,
    camera: &CameraMode,
    frustum: &Frustum,
    color: wgpu::Texture,
    depth: Option<(wgpu::Texture, wgpu::TextureView)>,
    size: (u32, u32),
    stats: &mut FrameStats,
    scratch: Option<&mut FrameScratch>,
    taa: Option<(&mut crate::taa::TaaState, crate::taa::TaaPlan)>,
    motion: Option<wgpu::TextureView>,
) -> Result<wgpu::Texture, CaptureError> {
    let taa_jitter = taa.as_ref().map(|(_, plan)| plan.jitter);
    let composed = composite_world_overlays(
        device,
        queue,
        args,
        defs,
        camera,
        frustum,
        color,
        depth.as_ref(),
        size,
        stats,
        scratch,
        None,
        taa_jitter,
    )?;
    composite_post_ui(
        device,
        queue,
        args,
        defs,
        camera,
        composed,
        depth.as_ref().map(|(_, view)| view),
        size,
        stats,
        taa,
        motion.as_ref(),
    )
}

/// The world overlays: fields, billboards, effect quads, look
/// cursor — everything before FSR upscale / post. With
/// `reactive` seated (FSR branch), each pass also max-blends
/// its alpha into the reactive mask.
#[allow(clippy::too_many_arguments)]
fn composite_world_overlays(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    defs: Option<&[fx::effect::EffectDef]>,
    camera: &CameraMode,
    frustum: &Frustum,
    color: wgpu::Texture,
    depth: Option<&(wgpu::Texture, wgpu::TextureView)>,
    size: (u32, u32),
    stats: &mut FrameStats,
    scratch: Option<&mut FrameScratch>,
    reactive: Option<&wgpu::TextureView>,
    taa_jitter: Option<[f32; 2]>,
) -> Result<wgpu::Texture, CaptureError> {
    let (width, height) = size;
    let aspect = width as f32 / height as f32;
    let mut current = color;
    // TAA lane: every world-space overlay pass draws
    // with the jittered projection, registered with
    // the jittered world frame it composites over.
    let view_proj = match taa_jitter {
        Some(jitter) => {
            crate::taa::jittered_view_projection(camera, aspect, jitter, size)
        }
        None => camera.view_projection(aspect),
    };

    // -- GTAO (AO-modes lane): depth-only horizon-integration
    // AO over the world colour+depth, immediately after the
    // world pass and before fields/billboards/fx so sprite
    // quads do not halo. Both renderer families arrive here
    // with the same projected-depth contract (raster depth
    // texture / converted RT depth). RT shade AO is off in
    // this mode (rt.rs), so there is no double AO; raster
    // per-corner fine-prop mesher AO stays (declared gap).
    // Phase 2 item 5: FP renders RTAO instead of GTAO
    // (explicit env/CLI override wins; see fp_effects).
    if args.effective_ao_mode() == crate::video::AoMode::Gtao {
        let (_, depth_view) = depth
            .as_ref()
            .expect("GTAO requires world depth (raster depth texture or converted RT depth)");
        let pass = crate::gtao::GtaoPass::new(device, args.scene_format);
        current = pass.apply(device, queue, &current, depth_view, size);
        stats.passes.push(FramePass::Gtao);
    }

    // E1 (slice 4): the instance buffers live in the caller's
    // scratch when one is passed (the live loop reuses them
    // across frames with `clear()`, capacity retained);
    // one-shot callers get fresh locals, as before.
    let mut owned_fields = Vec::new();
    let mut owned_quads = Vec::new();
    let mut owned_fog: Option<crate::fog::FogPass> = None;
    let (field_instances, quad_instances, billboard_pack, atlas_cache, fog_slot) = match scratch {
        Some(s) => {
            s.field_instances.clear();
            s.quad_instances.clear();
            (
                &mut s.field_instances,
                &mut s.quad_instances,
                Some(&mut s.billboard_pack),
                Some(&mut s.atlas_cache),
                &mut s.fog,
            )
        }
        None => (
            &mut owned_fields,
            &mut owned_quads,
            None,
            None,
            &mut owned_fog,
        ),
    };

    // -- Volumetric fog (slice 1, plan §7.1): right after
    // GTAO, before fields/billboards/effect-quads. The
    // world colour is fogged by world depth here; the
    // overlay passes below march the same injected
    // volume in-shader to their own fragment depth
    // (§7.6). Fog Off = nothing runs, nothing allocates,
    // overlay shaders are the pre-fog variants.
    // Phase 2 item 4: fog is forced off in FP.
    let fog_volume = if args.fog_enabled() {
        let (_, depth_view) = depth
            .expect("fog requires world depth (raster depth texture or converted RT depth)");
        let sky = args
            .sky
            .as_ref()
            .map(|scene| scene.uniforms())
            .unwrap_or_else(lighting::SkyUniforms::neutral);
        // HDR plan phase 1: the pooled fog pass is keyed
        // on the scene format — a flip rebuilds it (its
        // composite pipeline targets the format).
        if fog_slot
            .as_ref()
            .is_some_and(|pass| pass.scene_format != args.scene_format)
        {
            *fog_slot = None;
        }
        let pass = fog_slot
            .get_or_insert_with(|| crate::fog::FogPass::new(device, args.scene_format));
        let volume = pass.prepare(device, queue, args, camera, &sky, size);
        let (fogged, ms) = pass.composite_world(device, queue, &volume, &current, depth_view);
        current = fogged;
        stats.fog_ms = ms;
        stats.passes.push(FramePass::Fog);
        Some(volume)
    } else {
        None
    };

    // -- Fields (soft-particle volumes over the world) -----------
    // Field volumes (2g.1) and transient emitters (Phase 8 wiring)
    // share this pass: both are soft volumes in the fx shader
    // classes, depth-tested against the world. The pass runs when
    // either source produces instances; with neither, the frame
    // is exactly the pre-wiring one.
    {
        let mut instances = field_instances;
        let mut fields_ran = false;
        if let Some(defs) = defs {
            if args.fx_fields {
                if let Some(wire) = &args.wire {
                    // Live fields (2026-12-26): the snapshot's
                    // own field entries as volumes — fire is
                    // visibly fire, smoke/gas/liquid seat
                    // through the same general path. Unresolved
                    // ids log once per frame set, never invent.
                    let (fields, missing) =
                        crate::fxwire::placed_wire_fields(&wire.fields, defs);
                    if !missing.is_empty() {
                        static LOGGED: std::sync::atomic::AtomicBool =
                            std::sync::atomic::AtomicBool::new(false);
                        if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                            eprintln!(
                                "[fx] no effect def for live fields {missing:?}; volumes skipped"
                            );
                        }
                    }
                    if !fields.is_empty() {
                        instances
                            .extend(crate::fxwire::sorted_instances(&fields, camera.eye()));
                        fields_ran = true;
                    }
                } else {
                    let fields =
                        crate::fxwire::fake_house_fields(defs).map_err(CaptureError::Device)?;
                    instances.extend(crate::fxwire::sorted_instances(&fields, camera.eye()));
                    fields_ran = true;
                }
            }
        }
        if let Some(ts) = &args.transients {
            let before = instances.len();
            instances.extend(crate::fxwire::transient_instances(&ts.emitters, ts.now_ms));
            stats.transients = instances.len() - before;
        }
        // Live emitters: no overlay glow volume (Joey
        // 2026-12-26 rejected the floating square) — the
        // depicted source voxels of the model itself glow
        // via scene_prep::apply_emitter_source_glow at
        // stamp time.
        // Slice 4 (plan D3=A): frustum-cull the field instances
        // (fields + transients share this pass) by the sphere
        // test, before the sort and the field pass — a culled
        // volume pays no sort, upload, or draw work. Filtering
        // before the stable sort preserves the kept instances'
        // back-to-front order exactly.
        instances.retain(|inst| crate::fxwire::field_instance_visible(inst, frustum));
        if let Some((depth_texture, depth_view)) = depth {
            if !instances.is_empty() {
                // One combined back-to-front sort: with fields
                // only, this reproduces the pre-wiring order
                // exactly (the sort is stable and the field
                // instances arrive pre-sorted by the same key).
                crate::fxwire::sort_instances(&mut instances, camera.eye());
                // The soft-particle pass samples a COPY of the
                // scene depth (a pass cannot sample its own depth
                // attachment).
                let depth_copy = device.create_texture(&wgpu::TextureDescriptor {
                    texture_binding_view_dimension: None,
                    label: Some("frame-depth-copy"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: render::DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let depth_copy_view = depth_copy.create_view(&Default::default());
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("frame-depth-copy-encoder"),
                });
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: depth_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &depth_copy,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
                queue.submit([encoder.finish()]);

                let color_view = current.create_view(&Default::default());
                let pass = fx::passes::FieldPass::new_with_reactive_and_fog(
                    device,
                    args.scene_format,
                    render::DEPTH_FORMAT,
                    reactive.map(|_| wgpu::TextureFormat::R8Unorm),
                    fog_volume
                        .as_ref()
                        .map(|v| v.fx_overlay(fog_slot.as_ref().expect("fog pass seated"))),
                );
                let uniforms = fx::passes::FieldUniforms::new(
                    view_proj,
                    camera.eye(),
                    args.fx_time,
                    crate::fp_effects::soft_fade(camera),
                );
                let prepared = pass.prepare(device, &instances, &uniforms, &depth_copy_view);
                pass.draw_with_reactive(
                    device,
                    queue,
                    &prepared,
                    &color_view,
                    depth_view,
                    reactive,
                );
            }
        }
        if fields_ran || stats.transients > 0 {
            stats.passes.push(FramePass::Fields);
        }
    }

    // -- Billboards (shadows, then sprites; world-depth tested) --
    if let Some(scene) = &args.billboards {
        let (_, depth_view) = depth
            .expect("billboards require world depth (raster depth texture or converted RT depth)");
        let color_view = current.create_view(&Default::default());
        stats.billboards = draw_billboards(
            device,
            queue,
            scene,
            camera,
            frustum,
            &color_view,
            depth_view,
            size,
            billboard_pack,
            atlas_cache,
            taa_jitter,
            reactive,
            args.live_emitters_enabled,
            args.lighting.as_ref(),
            fog_volume
                .as_ref()
                .map(|v| v.billboard_overlay(fog_slot.as_ref().expect("fog pass seated"))),
            args.scene_format,
        )?;
        stats.passes.push(FramePass::Billboards);
    }

    // -- Effect quads (slice 4: melee slashes + projectile
    // streaks as camera-facing quads, world-depth tested) --
    // Oriented transient emitters only — bursts/flashes stay in
    // the field pass above. Runs after billboards so a tracer
    // composites over the sprite it passes, and before post so
    // the stack grades/blooms it like the rest of the world.
    // Shared by both renderers: the RT path's converted depth
    // is the same texture the billboards test against.
    if let Some(ts) = &args.transients {
        let quads = quad_instances;
        quads.extend(crate::fxwire::effect_quad_instances(&ts.emitters, ts.now_ms));
        if !quads.is_empty() {
            let (_, depth_view) = depth.expect(
                "effect quads require world depth (raster depth texture or converted RT depth)",
            );
            let color_view = current.create_view(&Default::default());
            let pass = fx::passes::EffectQuadPass::new_with_reactive_and_fog(
                device,
                args.scene_format,
                render::DEPTH_FORMAT,
                reactive.map(|_| wgpu::TextureFormat::R8Unorm),
                fog_volume
                    .as_ref()
                    .map(|v| v.fx_overlay(fog_slot.as_ref().expect("fog pass seated"))),
            );
            let uniforms = fx::passes::FieldUniforms::new(
                view_proj,
                camera.eye(),
                args.fx_time,
                crate::fp_effects::soft_fade(camera),
            );
            let prepared = pass.prepare(device, &quads, &uniforms);
            pass.draw_with_reactive(device, queue, &prepared, &color_view, depth_view, reactive);
            stats.effect_quads = quads.len();
            stats.passes.push(FramePass::EffectQuads);
        }
    }

    // Fog volume textures return to the pass pool for
    // the next frame (overlay draws already submitted;
    // their bind groups hold the resources by handle).
    if let Some(volume) = fog_volume {
        volume.recycle(fog_slot.as_mut().expect("fog pass seated"));
    }

    // -- Look cursor (translucent highlight box + edge outline
    // around the cursor's tile column; world-depth tested) --
    // CDDA draws its look cursor on the terrain; this is the
    // voxel equivalent (2026-11-30, D1=A/D2=A). A per-frame
    // overlay draw — never a voxel in the world, never a
    // scene rebuild. Runs between billboards and post, so the
    // post stack treats it like the rest of the world.
    if let Some(tile) = args.look_cursor {
        let (_, depth_view) = depth.expect(
            "look cursor requires world depth (raster depth texture or converted RT depth)",
        );
        let color_view = current.create_view(&Default::default());
        let pass = crate::cursor::CursorPass::new_with_reactive(
            device,
            args.scene_format,
            render::DEPTH_FORMAT,
            reactive.map(|_| wgpu::TextureFormat::R8Unorm),
        );
        pass.draw_with_reactive(
            device,
            queue,
            tile,
            view_proj,
            &color_view,
            depth_view,
            reactive,
        );
        stats.look_cursor = true;
    }

    Ok(current)
}

/// Post + UI: the display-resolution half of the composition
/// (FSR D1=A — post and UI never enter FSR history, so they
/// run after upscale at display size; on the native path this
/// is simply the tail of [`composite_overlays`] at the same
/// size). `depth_view` is the projected depth post's DoF
/// consumes (render-res depth natively, nearest-upscaled
/// display depth under FSR).
#[allow(clippy::too_many_arguments)]
fn composite_post_ui(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    args: &CaptureArgs,
    defs: Option<&[fx::effect::EffectDef]>,
    camera: &CameraMode,
    color: wgpu::Texture,
    depth_view: Option<&wgpu::TextureView>,
    size: (u32, u32),
    stats: &mut FrameStats,
    taa: Option<(&mut crate::taa::TaaState, crate::taa::TaaPlan)>,
    motion: Option<&wgpu::TextureView>,
) -> Result<wgpu::Texture, CaptureError> {
    let (width, height) = size;
    let mut current = color;

    // -- HDR test pattern (phase 4): replaces the world,
    // skips post/TAA, still through output + UI.
    if args.hdr_test_pattern {
        let pass = crate::hdr::PatternPass::new(device, args.scene_format);
        current = pass.draw(device, queue, size);
        stats.passes.push(FramePass::HdrTestPattern);
    }

    // -- Post (HD-2D stack; the final world pass) ----------------
    if let Some(_defs) = defs {
        // Post runs only when effects were seated explicitly
        // (`--effects` / test defs): the live auto-load above
        // exists for field volumes, and silently grading the
        // live world would change its look unasked.
        if !args.hdr_test_pattern
            && args.fx_post
            && (args.effects.is_some() || args.effects_defs.is_some())
        {
            let depth_view = depth_view.expect("post requires world depth");
            let out_tex = device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("frame-post-out"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: args.scene_format,
                // TEXTURE_BINDING: the post output can be the
                // final frame texture, which PresentBlit samples.
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let out_view = out_tex.create_view(&Default::default());
            let color_view = current.create_view(&Default::default());
            let post = fx::passes::PostPass::new(device, args.scene_format);
            post.draw(
                device,
                queue,
                &color_view,
                depth_view,
                &out_view,
                // Phase 2 item 4: tilt-shift DoF forced
                // off in FP (focal band is orbit-seated).
                &crate::fp_effects::post_config(camera.is_first_person()),
                fx::passes::projected_depth(camera.distance()),
                size,
            );
            current = out_tex;
            stats.passes.push(FramePass::Post);
        }
    }

    // -- TAA resolve (TAA lane): history accumulation over
    // the composed world frame (post included), before
    // UI/HUD/menu compositing — AA never touches text.
    if let Some((state, plan)) = taa.filter(|_| !args.hdr_test_pattern) {
        let depth_view = depth_view
            .expect("TAA requires world depth (raster depth texture or converted RT depth)");
        current = state.resolve(
            device,
            queue,
            current,
            depth_view,
            motion,
            size,
            camera,
            args.renderer,
            &taa_scene_key(args),
            plan,
            args.scene_format,
        );
        stats.passes.push(FramePass::Taa);
    }

    // -- Held-item viewmodel (bottom-right icon look,
    // Joey 2026-12-30): after post + TAA, before HDR
    // output and UI — no TAA
    // ghosting, sharp under FSR (this composition runs at
    // display size), and menus/sidebar/HUD draw over it
    // (the UI stage below). FP only, "Show held item" row
    // on, hidden in look mode (look cursor seated). Empty
    // hands / orbit / no billboard scene = nothing drawn,
    // byte-identical frame.
    if camera.is_first_person()
        && args.show_held_item
        && args.look_cursor.is_none()
        && !args.hdr_test_pattern
    {
        if let Some(scene) = &args.billboards {
            let color_view = current.create_view(&Default::default());
            stats.held_item = draw_held_item(
                device,
                queue,
                scene,
                args.lighting.as_ref(),
                &color_view,
                size,
                args.scene_format,
            );
        }
    }

    // -- HDR output (phase 3): roll off after post,
    // before UI. SDR never runs it.
    if args.hdr() && args.hdr_headroom >= 1.0 {
        let pass = crate::hdr::OutputPass::new(device);
        current = pass.apply(device, queue, &current, size, args.hdr_headroom);
        stats.passes.push(FramePass::HdrOutput);
    }

    // -- UI (last pass, over the post-processed world) -----------
    // Slice 8 (Joey's rule): in Modern the sim publishes
    // DATA, never pixels — when a Blitz HUD or menu is
    // seated, the sim grid UI is NOT drawn at all (no
    // sim-drawn grid/sidebar/log under Modern); the HUD
    // draws first, then the menu over it. Classic (neither
    // seated) draws the grid exactly as before,
    // byte-for-byte. With nothing seated this block is a
    // no-op, byte-for-byte.
    let modern_blitz = args.blitz_hud.is_some() || args.blitz_ui.is_some();
    if (args.ui.is_some() && !modern_blitz) || modern_blitz {
        // No queue drain around the UI stage (Step 3 of the
        // readback-removal plan): the two wait_indefinitely
        // polls that used to bracket this block forced the
        // whole frame's GPU work to finish mid-composition.
        // ui_stage is now the CPU submit cost of the stage
        // (upload + composite encode), which is what gate
        // 4.12 budgets; GPU completion is the present's wait,
        // not the UI stage's.
        let t0 = Instant::now();
        let mut pass = ui_share::UiPass::new(device, args.scene_format);
        if !modern_blitz {
            if let Some(ui) = &args.ui {
                pass.upload(device, queue, &ui.tight, ui.size, None);
                let view = current.create_view(&Default::default());
                pass.draw(
                    device,
                    queue,
                    &view,
                    size,
                    ui_share::ScalingMode::StretchNearest,
                );
            }
        }
        if let Some(hud) = &args.blitz_hud {
            let view = current.create_view(&Default::default());
            pass.draw_view(
                device,
                queue,
                &hud.view,
                hud.size,
                &view,
                size,
                ui_share::ScalingMode::StretchNearest,
            );
        }
        if let Some(blitz) = &args.blitz_ui {
            let view = current.create_view(&Default::default());
            pass.draw_view(
                device,
                queue,
                &blitz.view,
                blitz.size,
                &view,
                size,
                ui_share::ScalingMode::StretchNearest,
            );
        }
        stats.ui_stage = t0.elapsed();
        stats.passes.push(FramePass::Ui);
    }

    // -- First-person centre crosshair (Phase 4 item 1) ----
    // Engine-side display only, after UI so it sits over the
    // world + HUD; suppressed while a menu owns the screen
    // (a Blitz menu seated, or the Classic grid in UiInput —
    // the same states that release the pointer lock, Phase
    // 3). The centre pick runs against the wire scene's
    // block occupancy and is recorded in stats; it is never
    // sent as a PickResult (sim-only; the fork drops it).
    // Orbit frames never enter here: `args.fp` is None.
    if let Some(fp) = args.fp.filter(|_| !args.pre_world_void) {
        let menu_owns_screen = args.blitz_ui.is_some()
            || args
                .ui
                .as_ref()
                .is_some_and(|ui| ui.mode == proto::UiMode::UiInput);
        if !menu_owns_screen && !args.hdr_test_pattern {
            let view = current.create_view(&Default::default());
            crate::crosshair::CrosshairPass::new(device, args.scene_format)
                .draw(device, queue, &view, size);
            stats.crosshair = true;
            stats.crosshair_pick = args.wire.as_ref().and_then(|wire| {
                crate::crosshair::centre_pick(&fp, |x, y, row| {
                    wire.block_occupied(x, y, row)
                })
                .map(|(cell, _dist)| {
                    crate::crosshair::picked_tile(cell, wire.min_game_z)
                })
            });
        }
    }

    Ok(current)
}

/// World Y of a floor tile's top surface above its z-level
/// base, under the engine's world scale: a floor slab occupies
/// the bottom `floor_slab_blocks` blocks of the level, so the
/// surface a creature stands on sits that many world units
/// above the level base. The billboard crate anchors feet at
/// the level base (its harness floor is a plane there); in the
/// engine's world that leaves the quad's lower stretch inside
/// the slab box, whose faces depth-occlude it — in the composed
/// frame only a sliver of each creature survived (found
/// 2026-11-15 via the sample scene; gate 2h.2 asserted pixel
/// deltas, which the sliver satisfied). Fixture billboard
/// scenes therefore lift every anchor by the slab height
/// (`BillboardScene::base_lift`); wire scenes lift by the
/// slab height plus their snapshot window's z offset — their
/// ground tiles stamp slab-only under the fill rule
/// (2026-11-30), so the rendered surface is the slab top
/// there too.
fn floor_surface_lift() -> f32 {
    let s = mesher::scale::WorldScale::default();
    s.floor_slab_blocks as f32 * s.block_size
}

/// Slice 4 (plan D3=A): the frustum filter for billboard
/// entities — the plan's two-point test, as its own step in the
/// filter chain so it composes with the combat-effects lane's
/// `seen` / 60-tile game-visibility filter on rebase (that
/// predicate does not exist on this branch yet; the two must
/// never be merged — a billboard can be game-visible and
/// off-screen, or on-screen and game-hidden, and each filter
/// removes a different set). Filtering here, before
/// `build_frame`, skips the composite + pack + upload work for
/// culled entities; shadows are derived from the kept set only,
/// so a culled entity casts no shadow either. Item piles and
/// decorations are NOT filtered (out of scope for this slice —
/// small counts, no per-entity frustum test defined for them).
/// The filter is pure and public so the gate can assert on the
/// filtered list directly, not only on pixels.
pub fn filter_billboard_entities(
    scene: &BillboardScene,
    frustum: &Frustum,
    eye: Vec3,
) -> Vec<billboard::instance::FakeEntity> {
    scene
        .entities
        .iter()
        .filter(|e| billboard_entity_visible(scene, e, frustum, eye))
        .cloned()
        .collect()
}

/// One entity's frustum test, in three parts (all must fail for
/// the entity to be culled):
///
/// 1. the plan's two-point test, verbatim: kept iff its anchor
///    point (feet, after the entity lift and the scene base
///    lift) OR its top point (anchor + sprite height in world
///    Y) is inside the frustum. Anchor-only would cull a tall
///    creature whose feet are off-screen but whose head is
///    on-screen.
/// 2. the quad's world AABB against the frustum — the deviation
///    the slice-4 gate's wide-sprite probe forced (see the gate
///    header): a billboard is a camera-facing quad, not a point,
///    and the hulk's sprite is 2 tiles wide, so its anchor and
///    top can both sit just outside a side plane while up to a
///    tile of sprite is still on-screen. The literal two-point
///    form culled that hulk and would pop it at the screen edge.
///    The AABB test is a superset of the top-point test (the top
///    point lies on the AABB's top face), so part 1 stays in the
///    code as written and part 2 only ever keeps more.
fn billboard_entity_visible(
    scene: &BillboardScene,
    e: &billboard::instance::FakeEntity,
    frustum: &Frustum,
    eye: Vec3,
) -> bool {
    let mut anchor = billboard::instance::tile_feet(e.pos);
    anchor.y += e.lift + scene.base_lift;
    if frustum.contains_point(anchor) {
        return true;
    }
    let Some(geom) = billboard_sprite_geometry(&scene.atlas, e) else {
        return false;
    };
    if frustum.contains_point(anchor + Vec3::Y * geom.top) {
        return true;
    }
    // The quad's four corners: horizontal extent along the
    // camera-right axis (the quad faces the camera), vertical
    // extent [bottom, top]. The AABB over the corners is what
    // the frustum tests — a straddling quad is kept whole.
    let (right, _) = billboard::instance::billboard_axes(anchor, eye);
    let half = right * (geom.half_width + geom.center_offset.abs());
    let corners = [
        anchor + Vec3::Y * geom.bottom - half,
        anchor + Vec3::Y * geom.bottom + half,
        anchor + Vec3::Y * geom.top - half,
        anchor + Vec3::Y * geom.top + half,
    ];
    let mut min = corners[0];
    let mut max = corners[0];
    for c in &corners[1..] {
        min = min.min(*c);
        max = max.max(*c);
    }
    frustum.intersects_aabb(min, max)
}

/// A sprite's quad geometry in world units, from the atlas alone
/// (no pixel work, so this runs before `build_frame` composes
/// anything): the union of the base + overlay layer rects in
/// tile-pixel space. `None` = no layer resolves in the atlas
/// (the composite would be a 1x1 transparent image, drawing
/// nothing).
///
/// The vertical extent is conservative on both ends: the top
/// ignores the feet inset (the true top is a few transparent px
/// lower), and the bottom allows 8px of inset below the canvas
/// bottom (the documented UltiCa max is 7px) without a pixel
/// scan. A taller / lower extent can only keep an entity, never
/// cull a visible one.
struct BillboardSpriteGeometry {
    top: f32,
    bottom: f32,
    half_width: f32,
    center_offset: f32,
}

fn billboard_sprite_geometry(
    atlas: &billboard::atlas::SpriteAtlas,
    e: &billboard::instance::FakeEntity,
) -> Option<BillboardSpriteGeometry> {
    let tps = billboard::instance::TILE_PIXEL_SIZE;
    let mut min_x: Option<i32> = None;
    let mut max_x: Option<i32> = None;
    let mut min_y: Option<i32> = None;
    let mut max_y: Option<i32> = None;
    let mut ids = vec![e.sprite_id.clone()];
    ids.extend(e.overlays.iter().cloned());
    for id in &ids {
        let Some(uv) = atlas.get_resolved(id) else {
            continue;
        };
        min_x = Some(min_x.map_or(uv.offset_x, |m: i32| m.min(uv.offset_x)));
        max_x = Some(max_x.map_or(uv.offset_x + uv.width as i32, |m: i32| {
            m.max(uv.offset_x + uv.width as i32)
        }));
        min_y = Some(min_y.map_or(uv.offset_y, |m: i32| m.min(uv.offset_y)));
        max_y = Some(max_y.map_or(uv.offset_y + uv.height as i32, |m: i32| {
            m.max(uv.offset_y + uv.height as i32)
        }));
    }
    let (min_x, max_x, min_y, max_y) = (min_x?, max_x?, min_y?, max_y?);
    let width_px = (max_x - min_x) as f32;
    Some(BillboardSpriteGeometry {
        top: (tps - min_y as f32) / tps,
        bottom: (tps - max_y as f32) / tps - 8.0 / tps,
        half_width: width_px / 2.0 / tps,
        center_offset: (min_x as f32 + width_px / 2.0 - tps / 2.0) / tps,
    })
}

/// Draw one billboard scene into the composed frame: creatures
/// from their packed overlay composites first, then item piles
/// from the raw atlas — two prepares/draws of the one pass, each
/// in its own Load/Load render pass over the world color+depth.
///
/// `pack` / `atlas_cache` are the live loop's session-scoped
/// billboard state (E1, slice 4): when both are `Some`, the
/// composite cache + packed atlas + GPU texture are reused
/// across frames; when `None` (one-shot captures) the frame
/// builds and uploads fresh, as before.
fn draw_billboards(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &BillboardScene,
    camera: &CameraMode,
    frustum: &Frustum,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    size: (u32, u32),
    pack: Option<&mut billboard::scene::BillboardPack>,
    atlas_cache: Option<&mut billboard::render::AtlasTextureCache>,
    jitter: Option<[f32; 2]>,
    reactive: Option<&wgpu::TextureView>,
    held_glow_enabled: bool,
    lighting: Option<&LightingScene>,
    fog: Option<billboard::render::FogOverlay<'_>>,
    scene_format: wgpu::TextureFormat,
) -> Result<usize, CaptureError> {
    // Instance generation (sorting, bob, shadows) reads the eye
    // through billboard's camera type; the projection the pass
    // draws with is the engine's (prepare_with_view_proj).
    // Orbit seats the billboard camera from the orbit fields,
    // exactly as before Phase 0. FP has no orbit fields, and
    // the billboard camera's eye() clamps pitch to [5, 85] —
    // it cannot express an eye-level camera — so FP seats
    // target = eye at distance 0, which makes its eye() the
    // FP eye exactly (instance generation reads only the eye
    // from this type; the draw projection is the engine's).
    let bb_cam = match camera {
        CameraMode::Orbit(cam) => billboard::render::Camera {
            target: cam.target,
            yaw_deg: cam.yaw_deg,
            pitch_deg: cam.pitch_deg,
            distance: cam.distance,
        },
        CameraMode::FirstPerson(_) => billboard::render::Camera {
            target: camera.eye(),
            yaw_deg: 0.0,
            pitch_deg: 45.0,
            distance: 0.0,
        },
    };
    // Slice 4 (plan D3=A): cull entities before build_frame, so
    // culled entities pay no composite / pack / upload work. This
    // frustum filter is its own predicate, separate from the
    // seen / 60-tile filter in wire::billboard_entities that built
    // scene.entities — both run, neither replaces the other.
    let mut visible = filter_billboard_entities(scene, frustum, camera.eye());
    // Phase 2 item 1: the player's own entity leaves the
    // draw list in FP; its blob shadow goes with it
    // (shadows derive from the kept set in build_frame).
    // In --fp captures the camera is free, so the sprite
    // is gone even off the player tile — own body hidden
    // is a mode rule, not a tile rule.
    crate::fp_effects::retain_drawn_entities(&mut visible, camera.is_first_person());
    // Held-item lens glow follows the live-emitters toggle:
    // off = the item depicts dark, exactly as the spill
    // transport stops. Stripped on the cloned visible set,
    // never on the seated scene.
    if !held_glow_enabled {
        for e in &mut visible {
            e.held_glow = None;
        }
    }
    let mut built = match pack {
        Some(pack) => billboard::scene::build_frame_cached(
            pack,
            &scene.atlas,
            &visible,
            &bb_cam,
            scene.time_s,
        ),
        None => billboard::scene::build_frame(&scene.atlas, &visible, &bb_cam, scene.time_s),
    };
    // Phase 2 item 2: FP creature tint follows the tile's
    // lit factor, so a creature in a dark room stops
    // glowing. FP only — orbit keeps the white tint
    // byte-identical. No lighting scene seated = no lit
    // data = white (fail open, as the wire seen cull).
    if camera.is_first_person() {
        if let Some(lighting) = lighting {
            crate::fp_effects::apply_creature_tint(
                &mut built.instances,
                &visible,
                &lighting.grid,
            );
        }
    }
    // Stand the creatures on the surface the scene's world
    // renders, not the level base (see `BillboardScene::base_lift`).
    let lift = scene.base_lift;
    for inst in &mut built.instances {
        inst.anchor.y += lift;
    }
    for sh in &mut built.shadows {
        sh.center.y += lift;
    }
    let aspect = size.0 as f32 / size.1.max(1) as f32;
    // TAA lane: billboards jitter with the world.
    let view_proj = match jitter {
        Some(jitter) => {
            crate::taa::jittered_view_projection(camera, aspect, jitter, size)
        }
        None => camera.view_projection(aspect),
    };
    let eye = camera.eye();
    let mut pass = billboard::render::BillboardPass::new_with_reactive_and_fog(
        device,
        scene_format,
        render::DEPTH_FORMAT,
        reactive.map(|_| wgpu::TextureFormat::R8Unorm),
        fog,
    );
    let mut count = 0usize;

    match atlas_cache {
        Some(cache) => {
            // Live path: the packed atlas is already on the GPU
            // (uploaded only when the packed image changed); the
            // instances/shadows are this frame's sort.
            let texture = cache.texture_for(device, queue, &built.packed);
            pass.prepare_with_view_proj_and_texture(
                device,
                queue,
                view_proj,
                eye,
                scene.time_s,
                texture,
                &built.instances,
                &built.shadows,
            );
        }
        None => {
            pass.prepare_with_view_proj(
                device,
                queue,
                view_proj,
                eye,
                scene.time_s,
                &built.packed,
                &built.instances,
                &built.shadows,
            );
        }
    }
    draw_billboard_pass(device, queue, &pass, color_view, depth_view, reactive);
    count += built.instances.len();

    if !scene.items.is_empty() {
        // Packed pile atlas (Phase 4): the raw pack atlas is
        // taller than any texture limit, so piles sample a
        // per-frame pack of the distinct pile sprites.
        let (packed_items, mut inst) =
            billboard::scene::pack_item_instances(&scene.items, &scene.atlas, eye);
        for i in &mut inst {
            i.anchor.y += lift;
        }
        if !inst.is_empty() {
            pass.prepare_with_view_proj(
                device,
                queue,
                view_proj,
                eye,
                scene.time_s,
                &packed_items,
                &inst,
                &[],
            );
            draw_billboard_pass(device, queue, &pass, color_view, depth_view, reactive);
            count += inst.len();
        }
    }

    // Stage F part 2 (§10.2): decorations — same pass, same depth
    // test, same floor-surface lift; a third prepare/draw over the
    // decoration atlas (or the scene atlas when it carries the
    // decoration sprites). Drawing only: these instances are
    // never fed to the picker.
    if !scene.decorations.is_empty() {
        let datlas = scene.decor_atlas.as_ref().unwrap_or(&scene.atlas);
        let mut inst = billboard::decor::decoration_instances(&scene.decorations, datlas, eye);
        for i in &mut inst {
            i.anchor.y += lift;
        }
        if !inst.is_empty() {
            pass.prepare_with_view_proj(
                device,
                queue,
                view_proj,
                eye,
                scene.time_s,
                &datlas.image,
                &inst,
                &[],
            );
            draw_billboard_pass(device, queue, &pass, color_view, depth_view, reactive);
            count += inst.len();
        }
    }
    Ok(count)
}


/// FP held-item viewmodel: draw the wielded overlay
/// sprite (lookup order in `crate::viewmodel`) as a
/// static screen-space quad, whole canvas, seated
/// bottom-right UI-icon style (Joey 2026-12-30; the
/// centred plan-v1 seating was rejected pending redrawn
/// FP sprites meant to sit mid-screen).
/// Called from `composite_post_ui` after post+TAA, before
/// HDR/UI. No depth test: the item is in the player's
/// hands, in front of the world by construction; menus
/// cover it because the UI stage draws after. Tint
/// follows the player tile's lit factor when a lighting
/// scene is seated (Phase 2 item 2's rule, applied to the
/// hands); no lighting = white. A lit held item's
/// `held_glow` (flashlight lens) floors the tint channels
/// so the lens reads bright in the dark [AD]. Returns
/// whether anything drew: empty hands, a missing sprite
/// (logged once per id), or a fully transparent canvas
/// draw nothing and report `false`.
#[allow(clippy::too_many_arguments)]
fn draw_held_item(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &BillboardScene,
    lighting: Option<&LightingScene>,
    color_view: &wgpu::TextureView,
    size: (u32, u32),
    scene_format: wgpu::TextureFormat,
) -> bool {
    // Read the player from the seated scene, not the
    // FP retain-filtered draw list (plan).
    let Some(overlay_id) = crate::viewmodel::wielded_overlay_id(&scene.entities) else {
        return false;
    };
    let Some(item_id) = crate::viewmodel::wielded_item_id(overlay_id) else {
        return false;
    };
    let Some((uv, _source)) = crate::viewmodel::resolve_viewmodel(&scene.atlas, overlay_id)
    else {
        crate::viewmodel::log_missing_once(item_id);
        return false;
    };
    // Crop the canvas out of the packed atlas (the pack is
    // taller than texture limits; the canvas is not).
    let (x0, y0, w, h) = (uv.x, uv.y, uv.width, uv.height);
    let img = &scene.atlas.image;
    if x0 + w > img.width() || y0 + h > img.height() || w == 0 || h == 0 {
        return false;
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    // Opaque bbox in canvas pixels: the seating anchor
    // (the canvas itself is mostly transparent).
    let mut opaque: Option<[u32; 4]> = None;
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let px = img.get_pixel(x, y).0;
            if px[3] > 0 {
                let (cx, cy) = (x - x0, y - y0);
                opaque = Some(match opaque {
                    None => [cx, cy, cx + 1, cy + 1],
                    Some([a, b, c, d]) => [a.min(cx), b.min(cy), c.max(cx + 1), d.max(cy + 1)],
                });
            }
            rgba.extend_from_slice(&px);
        }
    }
    let Some(opaque) = opaque else {
        return false;
    };
    let player = scene
        .entities
        .iter()
        .find(|e| crate::fp_effects::is_own_entity(e));
    let mut tint = match (lighting, player) {
        (Some(lit), Some(player))
            if lit.grid.in_bounds(player.pos[0], player.pos[1], player.pos[2]) =>
        {
            crate::fp_effects::creature_tint(
                lit.grid.get(player.pos[0], player.pos[1], player.pos[2]),
            )
        }
        _ => [1.0, 1.0, 1.0],
    };
    // Held glow (flashlight lens): floor the tint so a lit
    // item reads bright even on a dark tile [AD].
    if let Some(glow) = player.and_then(|p| p.held_glow) {
        for i in 0..3 {
            tint[i] = tint[i].max(glow[i]);
        }
    }
    let over = crate::viewmodel::override_for(item_id);
    let rect = crate::viewmodel::held_item_rect(
        size,
        (w, h),
        opaque,
        crate::viewmodel::HeldItemVariant::from_env(),
        &over,
    );
    // NDC rect + tint ride a uniform; the shader is a
    // textured quad with alpha blend (premultiplied by the
    // blend state, matching the billboard pass).
    #[repr(C)]
    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    struct HeldUniform {
        // x, y (top-left px), w, h (px); frame w, h; pad.
        rect: [f32; 4],
        frame: [f32; 4],
        tint: [f32; 4],
        // flip (0/1), rotation cos, rotation sin, pad;
        // rotation anchor px (opaque centre-x, bottom).
        misc: [f32; 4],
        anchor: [f32; 4],
    }
    let rot = over.rotation_deg.to_radians();
    let uniform = HeldUniform {
        rect,
        frame: [size.0 as f32, size.1 as f32, 0.0, 0.0],
        tint: [tint[0], tint[1], tint[2], 1.0],
        misc: [if over.flip { 1.0 } else { 0.0 }, rot.cos(), rot.sin(), 0.0],
        anchor: [
            size.0 as f32 * (0.5 + over.offset[0]),
            size.1 as f32 * (1.0 + over.offset[1]),
            0.0,
            0.0,
        ],
    };
    const HELD_WGSL: &str = r#"
struct U { rect: vec4<f32>, frame: vec4<f32>, tint: vec4<f32>, misc: vec4<f32>, anchor: vec4<f32> }
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};
@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let c = corners[vi];
    var px = u.rect.xy + c * u.rect.zw;
    // Rotation about the anchor (override; 0 by default).
    let d = px - u.anchor.xy;
    px = u.anchor.xy + vec2<f32>(d.x * u.misc.y - d.y * u.misc.z, d.x * u.misc.z + d.y * u.misc.y);
    var out: VsOut;
    out.clip = vec4<f32>(px.x / u.frame.x * 2.0 - 1.0, 1.0 - px.y / u.frame.y * 2.0, 0.0, 1.0);
    // Optional per-item mirror (override; off by
    // default — the icon look is unmirrored).
    out.uv = vec2<f32>(select(c.x, 1.0 - c.x, u.misc.x > 0.5), c.y);
    return out;
}
struct FsOut {
    @location(0) color: vec4<f32>,
};
@fragment
fn fs_main(input: VsOut) -> FsOut {
    let c = textureSample(tex, samp, input.uv);
    var out: FsOut;
    out.color = vec4<f32>(c.rgb * u.tint.rgb, c.a);
    return out;
}
"#;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("fp-held-item"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let tex_view = texture.create_view(&Default::default());
    // Nearest: pixel art stays readable at 1x, no blur.
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });
    let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fp-held-item-uniform"),
        size: std::mem::size_of::<HeldUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniform));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("fp-held-item-shader"),
        source: wgpu::ShaderSource::Wgsl(HELD_WGSL.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fp-held-item-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("fp-held-item-bind"),
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&tex_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fp-held-item-pipeline-layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let blend = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    };
    // Single target: the post-UI draw feeds no FSR
    // reactive mask (sharp by construction instead).
    let targets = vec![Some(wgpu::ColorTargetState {
        format: scene_format,
        blend: Some(blend),
        write_mask: wgpu::ColorWrites::ALL,
    })];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("fp-held-item-pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let attachments = vec![Some(wgpu::RenderPassColorAttachment {
        view: color_view,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Load,
            store: wgpu::StoreOp::Store,
        },
        depth_slice: None,
    })];
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("fp-held-item-encoder"),
    });
    {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fp-held-item-pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rpass.set_pipeline(&pipeline);
        rpass.set_bind_group(0, &bind_group, &[]);
        rpass.draw(0..6, 0..1);
    }
    queue.submit([encoder.finish()]);
    true
}

/// One billboard draw inside its own render pass (color + depth
/// loaded from the world pass, never cleared).
fn draw_billboard_pass(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pass: &billboard::render::BillboardPass,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    reactive: Option<&wgpu::TextureView>,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("frame-billboard-encoder"),
    });
    let mut attachments = vec![Some(wgpu::RenderPassColorAttachment {
        view: color_view,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Load,
            store: wgpu::StoreOp::Store,
        },
        depth_slice: None,
    })];
    if let Some(view) = reactive {
        attachments.push(Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        }));
    }
    {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame-billboard-pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.draw(&mut rpass, billboard::render::AlphaMode::Blend);
    }
    queue.submit([encoder.finish()]);
}

// ---------------------------------------------------------------------
// Presentation (windowed path)
// ---------------------------------------------------------------------

const BLIT_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var out: VsOut;
    let x = f32(i32(vi & 1u) * 4 - 1);
    let y = f32(i32(vi & 2u) * 2 - 1);
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

@fragment
fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, input.uv);
}
"#;

/// HDR present variant: identity blit x white_scale.
const BLIT_SCALED_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
struct U { white_scale: f32, _p0: f32, _p1: f32, _p2: f32 }
@group(0) @binding(2) var<uniform> u: U;
@group(0) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var out: VsOut;
    let x = f32(i32(vi & 1u) * 4 - 1);
    let y = f32(i32(vi & 2u) * 2 - 1);
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

@fragment
fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, input.uv);
    return vec4<f32>(c.rgb * u.white_scale, c.a);
}
"#;

/// Fullscreen-triangle present of a composed frame texture onto a
/// surface. The composed texture is `Rgba8UnormSrgb`: sampling it
/// decodes sRGB → linear and the sRGB surface encodes on write, so
/// the plain sample is an identity round-trip (unlike the RT
/// path's pre-2h blit, whose source held raw values in an
/// unorm texture and needed the pow-2.2 compensation — that
/// compensation now lives in the RT capture convention, not here).
pub struct PresentBlit {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    scaled: std::sync::Mutex<Option<(wgpu::RenderPipeline, wgpu::BindGroupLayout)>>,
}

impl PresentBlit {
    pub fn new(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("present-blit-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("present-blit-shader"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("present-blit-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("present-blit-pipeline"),
            layout: Some(&pipeline_layout),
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
                    format: surface_format,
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("present-blit-sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
            format: surface_format,
            scaled: std::sync::Mutex::new(None),
        }
    }

    /// HDR present (phase 3): identity blit x white_scale.
    /// Only the final surface present scales.
    pub fn draw_scaled(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Texture,
        dst_view: &wgpu::TextureView,
        white_scale: f32,
    ) {
        use wgpu::util::DeviceExt;
        let (pipeline, layout) = {
            let mut slot = self.scaled.lock().expect("scaled blit lock");
            if slot.is_none() {
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("present-blit-scaled-layout"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("present-blit-scaled-shader"),
                    source: wgpu::ShaderSource::Wgsl(BLIT_SCALED_WGSL.into()),
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("present-blit-scaled-pipeline-layout"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("present-blit-scaled-pipeline"),
                    layout: Some(&pipeline_layout),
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
                            format: self.format,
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
                *slot = Some((pipeline, layout));
            }
            slot.as_ref().unwrap().clone()
        };
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("present-blit-scaled-uniforms"),
            contents: bytemuck::cast_slice(&[white_scale, 0.0, 0.0, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let src_view = src.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present-blit-scaled-bg"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniforms.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("present-blit-scaled-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present-blit-scaled-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst_view,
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
    }

    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Texture,
        dst_view: &wgpu::TextureView,
    ) {
        let src_view = src.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present-blit-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("present-blit-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present-blit-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}

/// Every WGSL module this module hands to wgpu, for the
/// naga validation gate (readback-removal Step 1).
pub fn shader_sources() -> Vec<(&'static str, String)> {
    vec![
        ("frame-blit", BLIT_WGSL.to_string()),
        ("frame-blit-scaled", BLIT_SCALED_WGSL.to_string()),
    ]
}
