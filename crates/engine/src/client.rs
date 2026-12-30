//! Live IPC client session (Phase 11 S7): `voxel-engine
//! --connect <unix-socket>` runs a session against a running
//! game server (the sim-server, or the real fork with
//! `--frontend=ipc`): connect, handshake, ingest
//! TileDefs/Snapshot/UiFrame + the UI shm store, then a live
//! loop — keyboard input becomes Input messages, Deltas and
//! Snapshots are ingested as they arrive (seq/epoch discipline
//! via `proto::sync`), Ping/Pong heartbeat per the protocol
//! (1 s interval, 3 s silence = dead), clean Shutdown at the
//! end.
//!
//! Seating (Phase 11 follow-up, Lane A): the session maintains
//! the **live wire world** — the connect-time Snapshot with
//! every accepted Delta folded in ([`LiveWorld`]) — and can
//! publish it as a [`WireScene`] (`CaptureArgs::wire`) that
//! `frame::render_frame` renders like any fixture scene. Three
//! consumers ride that one seating:
//! - the headless `--connect` session itself, which can
//!   capture frames from the live world at the first snapshot
//!   and at session end (`ConnectCaptures` — the gate's
//!   mid-session proof);
//! - the windowed app (`--connect-window`, see `main.rs`),
//!   which polls the published scene per frame and forwards
//!   key presses back as Inputs;
//! - any embedding caller of [`run_connect_with`].
//!
//! Input is stdin by default (each byte is one key press;
//! `Esc` byte = the Escape key, `Q` = end the session cleanly,
//! stdin EOF likewise) or an mpsc channel for embedders.
//!
//! Thread topology (2026-11-25, Joey's constraint: the UI
//! must not run on the world thread):
//! - **world thread** (the session loop): socket reads,
//!   handshake, Snapshot/Delta ingest and the (expensive)
//!   wire-scene build + publish, heartbeat, Shutdown.
//! - **UI lane thread**: owns the UI shm store; receives
//!   `UiFrame` notes over its own channel, validates +
//!   prepares them and publishes to [`SharedUiScene`]. A
//!   world stall (a big snapshot build) cannot delay a menu
//!   frame, and a UI stall cannot delay the world.
//! - **input lane thread**: forwards inputs from the
//!   input source to the socket as `Input` messages (and
//!   PickResults as `PickResult` messages) the moment they
//!   arrive — never queued behind world ingest. The
//!   channel payload is [`LiveInput`]: key codes, full
//!   mouse/wheel Inputs, and picks.
//!   Socket writes from the world and input lanes are
//!   serialised by one send lock so frames cannot interleave.
//! Before this split, all three jobs ran on the session
//! loop: every Delta's wire-scene build sat between a key
//! press and its forwarding, and between a `UiFrame` and
//! its publish.

use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
#[cfg(windows)]
use uds_windows::UnixStream;

use mesher::scale::WorldScale;
use proto::samples::sample_hello_ack;
use proto::sync::{DeltaDecision, HeartbeatTracker, SeqTracker};
use proto::{
    decode_message, encode_message, FrameDecoder, FrameEncoder, InputKind, InputT, MessageT,
    PickResultT, PingT, ResyncRequestT, ShutdownT, SnapshotT, TileDefsT, UiStyleRequestT,
    VideoSettingsRequestT, VideoStateT,
};

use crate::capture::{CaptureArgs, CaptureError, RendererKind};
use crate::wire::{apply_delta_to_snapshot, apply_light_update_to_snapshot, WireScene};

fn now_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

/// The session's live wire state: the TileDefs from the
/// handshake and the current Snapshot — the connect-time one
/// Cap on concurrent live transient emitters (P1, slice 4):
/// a horde turn can queue dozens of effects in one flush, and
/// the GPU overdraw is the cost — player-involved effects are
/// kept first (see [`LiveWorld::note_effects`]).
const MAX_LIVE_EMITTERS: usize = 64;

/// with every accepted Delta folded in via
/// [`apply_delta_to_snapshot`]. This is the state the frame
/// loop seats: [`LiveWorld::wire_scene`] builds the renderable
/// world from it on demand, so a capture or a windowed frame
/// always shows the delta-fed world, never a stale snapshot.
#[derive(Default)]
pub struct LiveWorld {
    defs: Option<TileDefsT>,
    snapshot: Option<SnapshotT>,
    player_pos: Option<[i32; 3]>,
    /// The voxelizer furniture model table, when the session
    /// was configured with one (Lane G): wire scenes built
    /// from the live state carry the snapshot-derived prop
    /// scene.
    props_table: Option<Arc<crate::materials::MaterialTable>>,
    /// The sprite atlas for entity billboards, when the
    /// session was configured with one: captures seat the
    /// wire world's entities (player + creatures) as
    /// billboards over it. `None` = no billboard pass in
    /// captures (the pre-billboard-seating behaviour).
    billboard_atlas: Option<billboard::atlas::SpriteAtlas>,
    /// The live transient system (slice 4): every accepted
    /// `Effects` message is ingested here, on the session
    /// clock, and published to the transient share + seated
    /// in captures. Before slice 4 the session observed the
    /// `Effects` seq and threw the events away, so no live
    /// scratch or tracer could ever render.
    transients: transient::TransientSystem,
}

impl LiveWorld {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seat (or clear) the furniture model table used for
    /// prop-scene derivation in [`LiveWorld::wire_scene`].
    pub fn set_props_table(&mut self, table: Option<Arc<crate::materials::MaterialTable>>) {
        self.props_table = table;
    }

    /// Seat (or clear) the sprite atlas captures draw entity
    /// billboards from (see the `billboard_atlas` field).
    pub fn set_billboard_atlas(&mut self, atlas: Option<billboard::atlas::SpriteAtlas>) {
        self.billboard_atlas = atlas;
    }

    pub fn player_pos(&self) -> Option<[i32; 3]> {
        self.player_pos
    }

    pub fn snapshot(&self) -> Option<&SnapshotT> {
        self.snapshot.as_ref()
    }

    pub fn defs(&self) -> Option<&TileDefsT> {
        self.defs.as_ref()
    }

    fn note_defs(&mut self, defs: &TileDefsT) {
        self.defs = Some(defs.clone());
    }

    fn note_entities(&mut self, entities: &[proto::EntityT]) {
        for e in entities {
            if matches!(
                e.sprite_id.as_deref(),
                Some("player_male") | Some("player_female")
            ) {
                if let Some(p) = &e.pos {
                    self.player_pos = Some([p.x, p.y, p.z]);
                }
            }
        }
    }

    fn note_snapshot(&mut self, snap: &SnapshotT) {
        self.snapshot = Some(snap.clone());
        if let Some(entities) = &snap.entities {
            self.note_entities(entities);
        }
    }

    fn note_delta(&mut self, delta: &proto::DeltaT) {
        if let Some(snap) = &mut self.snapshot {
            apply_delta_to_snapshot(snap, delta);
        }
        if let Some(entities) = &delta.entity_updates {
            self.note_entities(entities);
        }
    }

    /// Fold one accepted `LightUpdate` into the held
    /// snapshot (Phase 4): the next `wire_scene` build reads
    /// the new lit/seen/frac/tint, so a light-only turn
    /// relights the frame. Returns whether a stored block
    /// matched (no match = nothing to republish).
    fn note_light_update(&mut self, update: &proto::LightUpdateT) -> bool {
        match &mut self.snapshot {
            Some(snap) => apply_light_update_to_snapshot(snap, update),
            None => false,
        }
    }

    fn note_environment(&mut self, env: &proto::EnvironmentUpdateT) {
        if let Some(snap) = &mut self.snapshot {
            snap.environment = Some(Box::new(env.clone()));
        }
    }

    /// Ingest one accepted `Effects` message into the live
    /// transient system (slice 4): advance the system clock to
    /// the ingest instant first — ingest stamps emitters with
    /// the system's current time, so the clock must be right
    /// before the events land (the soak driver's recorded
    /// advance-before-ingest lesson) — then cap concurrent
    /// emitters (P1), keeping player-involved effects first.
    pub fn note_effects(&mut self, fx: &proto::EffectsT, now_ms: u64) {
        self.transients.advance(now_ms);
        self.transients.ingest(fx);
        let player = self
            .player_pos
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]);
        self.transients.cap_concurrent(MAX_LIVE_EMITTERS, |e| {
            player.map_or(false, |p| e.from == p || e.to == p)
        });
    }

    /// The transient emitters alive at the system's clock, as a
    /// frame input (no clock movement — the caller re-stamps to
    /// the frame clock with `TransientScene::at`).
    pub fn transient_scene(&self) -> crate::frame::TransientScene {
        crate::frame::TransientScene {
            emitters: self.transients.active().to_vec(),
            now_ms: self.transients.now_ms(),
        }
    }

    /// The transient emitters alive at `now_ms` (advances the
    /// system clock first): the capture path's snapshot, so a
    /// wire-fed capture shows the tracer where it is when the
    /// capture runs, not where it was at the last ingest. A
    /// delayed emitter whose start is still in the future is
    /// retained by `advance` but excluded here — the muzzle
    /// panel at +30 ms shows no hit flash yet.
    pub fn transient_scene_at(&mut self, now_ms: u64) -> crate::frame::TransientScene {
        self.transients.advance(now_ms);
        let scene = self.transient_scene();
        crate::frame::TransientScene {
            emitters: scene
                .emitters
                .into_iter()
                .filter(|e| e.alive(now_ms))
                .collect(),
            // The snapshot is alive-at-now_ms, so its timestamp
            // is the requested seat time, not the system clock.
            now_ms,
        }
    }

    /// The current wire environment sample (Lane H): the
    /// held snapshot's piggybacked `EnvironmentUpdate` — the
    /// connect-time one with every accepted Delta's
    /// environment folded over it — converted by the lighting
    /// proto adapter. `None` before the first Snapshot, or
    /// when the snapshot carries no environment.
    pub fn environment(&self) -> Option<lighting::GameEnvironment> {
        self.snapshot
            .as_ref()
            .and_then(lighting::proto_adapter::game_environment_from_snapshot)
    }

    /// The renderable wire scene for the current live state
    /// (blocks coloured by [`crate::wire::palette_resolver`]
    /// — Lane G's string-id palette, semantic CDDA colours
    /// since Lane J with the hash as fallback; before Lane G,
    /// every def rendered the same grey), or `None` before
    /// the first Snapshot.
    ///
    /// Lane H: the scene also carries the GI companions
    /// derived from the same snapshot — the environment
    /// sample and the lighting scene
    /// (`LightingScene::from_snapshot`: the game's lit/outside
    /// grids + wire-derived sky exposure) — so its consumers
    /// seat Phase 10 sky + GI from the wire data itself.
    pub fn wire_scene(&self) -> Option<WireScene> {
        let (defs, snap) = (self.defs.as_ref()?, self.snapshot.as_ref()?);
        // from_wire seats the prop/tree scenes itself when
        // the session's model table is present (2026-11-30);
        // without a table the scene stays coarse, as the
        // connect-time log already announces.
        let scene = WireScene::from_wire(
            defs,
            snap,
            &crate::wire::palette_resolver(defs),
            self.props_table.as_deref(),
        );
        let lighting =
            crate::frame::LightingScene::from_snapshot_with_defs(snap, scene.min_game_z, defs);
        Some(scene.with_companions(self.environment(), Some(lighting)))
    }

    /// Capture args rendering the live world to `out`: the
    /// wire scene seated with its GI companions (sky +
    /// lighting, Lane H), camera on the player (or the house
    /// centre before the player is known), cutaway at the
    /// player's z.
    ///
    /// Slice 4: the live transients are seated too, advanced to
    /// the capture instant — a wire-fed capture of a shot shows
    /// the tracer mid-flight, not at its spawn tile.
    pub fn capture_args(
        &mut self,
        out: &Path,
        size: (u32, u32),
        now_ms: u64,
    ) -> Option<CaptureArgs> {
        self.capture_args_with(out, size, now_ms, &ConnectCaptures::default())
    }

    /// [`Self::capture_args`] with the session's capture
    /// options seated: the voxelizer texture pack (without it
    /// the wire world renders flat palette — the Dec 24 lab
    /// capture gap) and camera distance/yaw/pitch overrides.
    pub fn capture_args_with(
        &mut self,
        out: &Path,
        size: (u32, u32),
        now_ms: u64,
        caps: &ConnectCaptures,
    ) -> Option<CaptureArgs> {
        let wire = self.wire_scene()?;
        let mut args = CaptureArgs::default();
        args.snapshot = "wire".to_string();
        if let Some(lit) = &wire.lighting {
            args.lighting = Some(lit.clone());
        }
        if let Some(env) = &wire.environment {
            args.sky = Some(crate::frame::SkyScene::new(env.clone()));
        }
        // Entity billboards: the wire world's entities (the
        // player character first, then creatures) seated over
        // the configured atlas — the same billboard pass the
        // fixture crowds take, so the player renders exactly
        // like an enemy: a sprite on a billboard.
        if let Some(atlas) = &self.billboard_atlas {
            args.billboards = wire.billboard_scene(atlas.clone());
        }
        args.transients = {
            let scene = self.transient_scene_at(now_ms);
            if scene.emitters.is_empty() {
                None
            } else {
                Some(scene)
            }
        };
        // Black-unseen: seat the live Auto policy from the
        // actual player tile; a capture override replaces
        // only the mode, keeping the player facts.
        args.live_emitters = wire.emitters.clone();
        // Default ON (Joey's explicit exception 2026-12-26);
        // explicit --live-emitters off / env off wins.
        args.live_emitters_enabled = caps
            .live_emitters
            .or_else(crate::video::live_emitters_env_override)
            .unwrap_or(true);
        args.background = wire.background_policy();
        if let Some(mode) = caps.background {
            args.background.mode = mode;
        }
        args.wire = Some(wire);
        args.out = out.to_path_buf();
        args.size = size;
        args.renderer = caps.renderer;
        args.textures = caps.textures.clone();
        if let Some(d) = caps.distance {
            args.distance = d;
        }
        if let Some(y) = caps.yaw_deg {
            args.yaw_deg = y;
        }
        if let Some(pitch) = caps.pitch_deg {
            args.pitch_deg = pitch;
        }
        args.wall_eye_dir = crate::cutaway::eye_dir_for_yaw(args.yaw_deg);
        args.wall_cutaway =
            crate::video::wall_cutaway_env_override().unwrap_or(true);
        // Wall panels: capture override, else explicit
        // env, else default OFF (connect captures have
        // no menu setting in scope; the windowed loop
        // seats the setting live).
        args.wall_panels = caps
            .wall_panels
            .or_else(crate::video::wall_panels_env_override)
            .unwrap_or(false);
        // Wall-line LOD (perf programme): connect
        // captures are one-shot, so the hysteresis
        // previous set is empty (pure radius,
        // deterministic measurement arms); the env
        // radius/AD default applies inside wall panels.
        // A bad env value fails loud, never full-fine.
        args.wall_lod = crate::scene_prep::wall_lod_seat(
            args.wall_panels,
            Default::default(),
        )
        .expect("CDDA_VOXEL_WALL_LINE_LOD");
        if let Some(p) = self.player_pos {
            args.camera_target = (p[0] as f32 + 0.5, p[1] as f32 + 0.5);
            args.cutaway_z = p[2];
        }
        // First-person capture (Phase 0): seat the FP camera
        // at the flag's tile, anchor through this wire scene's
        // billboard base lift (the same lift the player's own
        // sprite anchor takes). The orbit companions follow
        // the FP tile (camera target for background/emitter
        // selection, wall-eye quadrant opposite the heading —
        // the quadrant an orbit camera looking the same way
        // would sit in), and the cutaway top is the FP level
        // + 1, matching the live loop's HideAbove(1) seating
        // (the orbit connect capture above keeps its existing
        // player-z top, unchanged).
        if let Some(fp) = caps.fp {
            let base_lift = args
                .wire
                .as_ref()
                .map(|w| w.billboard_base_lift())
                .unwrap_or(1.0);
            args.fp = Some(fp.camera(base_lift));
            args.fp_player_tile = Some(fp.player_tile());
            args.camera_target = (fp.x, fp.y);
            args.cutaway_z = fp.z + 1;
            args.wall_eye_dir =
                crate::cutaway::eye_dir_for_yaw(fp.heading_deg + 180.0);
        }
        Some(args)
    }
}

/// The published live scene a windowed/embedder consumer
/// polls: the session replaces it after every applied flush.
pub type SharedWireScene = Arc<Mutex<Option<WireScene>>>;

/// The published live UI frame a windowed/embedder consumer
/// polls: the session replaces it after every validated
/// `UiFrame` ingest. Before this slot existed, the session
/// validated each UI frame, logged it, and DISCARDED it —
/// the windowed app only ever composited its `--ui-stub`
/// fixture, so no sim menu could ever appear in the live
/// window (symptom 4 of the 2026-11-25 Launch-Sim report).
pub type SharedUiScene = Arc<Mutex<Option<crate::frame::UiPrepared>>>;

/// The published menu/map mode (fp-review fix 1): the
/// latest `UiFrame.mode` the session ingested, extracted
/// on the world thread BEFORE pairing and the UI lane —
/// so it lands even when the shm store cannot open or
/// `prepare_ui` rejects the grid, and from the fork's
/// mode-only UiFrames (zero geometry) that are all a
/// default-config fork ever sends. `None` = no peer has
/// signalled a mode yet (the windowed app keeps its
/// MapInput default). One source of truth for key
/// routing / pointer lock; the prepared grid's mode is
/// the fallback for peers that predate the slot.
pub type SharedUiMode = Arc<Mutex<Option<proto::UiMode>>>;

/// Is this `UiFrame` the fork's mode-only signal
/// (fp-review fix 1)? Zero width or height is the
/// sentinel: a real grid frame never has zero
/// geometry. Mode-only frames pair with nothing (they
/// must not clear seated MenuView/HudView slots) and
/// never reach the UI lane (there is no shm frame to
/// prepare); only their `mode` is ingested.
pub fn ui_frame_is_mode_only(note: &proto::UiFrameT) -> bool {
    note.width == 0 || note.height == 0
}

/// The published live Blitz menu (menu redesign slice 1B
/// follow-up): the latest `MenuView` the sim paired with a
/// `UiFrame`, polled per frame by the windowed app, which
/// builds the Blitz document from it alone (no sim in the
/// live loop). `None` = no Blitz menu (Classic, menu
/// closed, or a peer that never sends one — the grid shows,
/// exactly as before).
pub type SharedMenuView = Arc<Mutex<Option<proto::MenuViewT>>>;

/// The published live Modern HUD (slice 8): the latest
/// `HudView` the sim paired with a `UiFrame`, polled per
/// frame by the windowed app, which builds the Blitz HUD
/// document from it alone. `None` = Classic (global style
/// Classic, or a peer that never sends one — the sim-drawn
/// grid sidebar stands, exactly as before).
pub type SharedHudView = Arc<Mutex<Option<proto::HudViewT>>>;

/// The pre-frame pairing rule, as a unit (slice 8
/// generalization): the sim sends `HudView` (global
/// Modern, any state) then `MenuView` (open menu Modern)
/// immediately BEFORE their `UiFrame`, and nothing for
/// whichever does not apply. Each is therefore held
/// pending and published only when its `UiFrame` arrives;
/// a `UiFrame` with no pending `HudView`/`MenuView`
/// clears that slot. Publishing on the pair (not on the
/// payload alone) keeps the Blitz HUD/menu and the grid
/// frame they accompany in step, and the clears are how
/// switching back to Classic (or closing the menu) hands
/// the screen back to the grid.
pub struct MenuViewPairing {
    pending_menu: Option<proto::MenuViewT>,
    menu_share: Option<SharedMenuView>,
    pending_hud: Option<proto::HudViewT>,
    hud_share: Option<SharedHudView>,
}

impl MenuViewPairing {
    pub fn new(menu_share: Option<SharedMenuView>, hud_share: Option<SharedHudView>) -> Self {
        Self {
            pending_menu: None,
            menu_share,
            pending_hud: None,
            hud_share,
        }
    }

    /// A `MenuView` arrived: hold it for its `UiFrame`.
    pub fn ingest_menu(&mut self, view: proto::MenuViewT) {
        self.pending_menu = Some(view);
    }

    /// A `HudView` arrived: hold it for its `UiFrame`.
    pub fn ingest_hud(&mut self, view: proto::HudViewT) {
        self.pending_hud = Some(view);
    }

    /// Session end / disconnect (F0 E4): drop any
    /// pending payload and clear both published slots,
    /// so the windowed app never holds a stale seated
    /// menu or HUD across a disconnect. The app's sync
    /// already drops its Blitz document when the share
    /// reads `None`; before this, nothing ever cleared
    /// the shares at session end.
    pub fn clear_shares(&mut self) {
        self.pending_menu = None;
        self.pending_hud = None;
        if let Some(share) = &self.menu_share {
            *share.lock().expect("menu share lock") = None;
        }
        if let Some(share) = &self.hud_share {
            *share.lock().expect("hud share lock") = None;
        }
    }

    /// A `UiFrame` arrived: publish the pending `HudView`
    /// and `MenuView` with it, clearing each slot whose
    /// payload was not paired.
    pub fn ingest_frame(&mut self) {
        if let Some(share) = &self.hud_share {
            *share.lock().expect("hud share lock") = self.pending_hud.take();
        } else {
            self.pending_hud = None;
        }
        if let Some(share) = &self.menu_share {
            *share.lock().expect("menu share lock") = self.pending_menu.take();
        } else {
            self.pending_menu = None;
        }
    }
}

/// The published live transient snapshot a windowed/embedder
/// consumer polls: the session replaces it after every
/// `Effects` ingest (slice 4). The frame loop re-stamps it to
/// the frame clock (`TransientScene::at`) and drops expired
/// emitters, so a scratch plays out across frames even though
/// publishes only happen per flush. `None` before the first
/// combat `Effects` message.
pub type SharedTransients = Arc<Mutex<Option<crate::frame::TransientScene>>>;

/// The channel value that ends the session (the embedder's
/// equivalent of the stdin `Q`): key codes are the
/// `ui_share::input` codes — printable characters as their
/// byte value, special keys (arrows, Escape) as the
/// `KEY_*` constants — so -1 can never be a real key.
pub const SESSION_END_KEY: i32 = -1;

/// One value on the embedder's input channel — what the
/// input lane forwards to the sim. The channel carried bare
/// `i32` key codes until the menu-mouse work (2026-11-30):
/// a key code was all a key-only window ever sent, but a
/// mouse click or wheel scroll is a full protocol `Input`
/// (kind + coordinates + delta), and a terrain pick is a
/// `PickResult` — neither fits in an `i32`, so live mouse
/// input had nowhere to travel. The lane's topology is
/// unchanged (its own thread, one send lock); only the
/// payload widened.
pub enum LiveInput {
    /// One key press, as a `ui_share::input` key code.
    /// [`SESSION_END_KEY`] ends the session, as before.
    Key(i32),
    /// A full protocol Input, forwarded verbatim (mouse
    /// button / wheel / any future kind).
    Input(InputT),
    /// A terrain PickResult (the LookAround click-to-inspect
    /// answer: the window ran the ray against the live wire
    /// scene and the sim moves its look cursor). Forwarded
    /// as a `PickResult` message; NOT counted in
    /// `inputs_sent` (that counter counts Input messages).
    Pick(Box<PickResultT>),
    /// The authoritative video state echo (video options
    /// slice 2): the windowed app sends it when the window
    /// opens and whenever the applied state changes; the
    /// input lane forwards it as a `VideoState` message.
    /// Queued on this channel before the handshake
    /// completes, it still lands right after it — the lane
    /// only starts once the handshake is done. NOT counted
    /// in `inputs_sent`.
    VideoState(Box<VideoStateT>),
    /// The authoritative menu-style state (fork
    /// Modern-UI publish F0, plan §2.4): the windowed
    /// app sends it after an Options-row change; the
    /// input lane forwards it as a `UiStyleRequest`
    /// message. The initial state rides
    /// `ConnectConfig::ui_style` instead, sent by the
    /// session itself immediately after HelloAck. NOT
    /// counted in `inputs_sent`.
    UiStyleRequest(Box<UiStyleRequestT>),
}

impl From<i32> for LiveInput {
    fn from(code: i32) -> Self {
        LiveInput::Key(code)
    }
}

/// Where the session's key presses come from.
pub enum ConnectInput {
    /// The process's stdin, one byte per key press (the S7
    /// `--connect` behaviour): byte 0x1b becomes KEY_ESCAPE
    /// and `Q` ends the session, as always.
    Stdin,
    /// An embedder's channel: each value is one
    /// [`LiveInput`] — a key press, a full mouse/wheel Input,
    /// or a PickResult (a byte-wide channel could not carry
    /// the arrow/Escape codes at all — the windowed app's
    /// arrows had nowhere to go — and an `i32` channel could
    /// not carry the mouse). Sending
    /// [`SESSION_END_KEY`] (as a `LiveInput::Key`) or
    /// dropping the sender ends the session (the stdin-EOF
    /// rule).
    Channel(mpsc::Receiver<LiveInput>),
}

/// Frames to capture from the live wire world during the
/// session: `first` right after the first accepted Snapshot,
/// `end` after the input ends and the wire has drained, just
/// before Shutdown. Outcomes land in the [`ConnectReport`].
#[derive(Clone)]
pub struct ConnectCaptures {
    pub first: Option<PathBuf>,
    pub end: Option<PathBuf>,
    /// Capture size (the headless default is 1280x720; gates
    /// use a smaller frame).
    pub size: (u32, u32),
    /// Voxelizer output directory for textured terrain/props
    /// (the same dir `models_dir`/`billboards_dir` point at).
    /// `None` = flat-palette terrain, as before.
    pub textures: Option<PathBuf>,
    /// Camera overrides; `None` keeps the capture defaults
    /// (distance 28, yaw/pitch 45).
    pub distance: Option<f32>,
    pub yaw_deg: Option<f32>,
    pub pitch_deg: Option<f32>,
    /// Black-unseen capture override (`--background`):
    /// `None` = the live rule (Auto from the player tile);
    /// `Some(mode)` forces that mode for the capture only.
    /// Live play has no toggle (D7).
    pub background: Option<lighting::BackgroundMode>,
    /// Capture renderer (card-reader emissive parity
    /// captures, 2026-12-25); default raster, as before.
    pub renderer: RendererKind,
    /// Live-emitters capture override (`--live-emitters`):
    /// `None` = env/default (assistant default OFF).
    pub live_emitters: Option<bool>,
    /// First-person capture (`--fp x,y,z,heading,pitch`,
    /// degrees; plan Phase 0): `Some` seats the FP camera at
    /// that tile (anchor through the wire scene's billboard
    /// base lift) instead of the orbit overrides above.
    /// `None` = the orbit capture, unchanged.
    pub fp: Option<crate::camera::FpCapture>,
    /// Wall-panels capture override (`--wall-panels`):
    /// `None` = env/default OFF.
    pub wall_panels: Option<bool>,
}

impl Default for ConnectCaptures {
    fn default() -> Self {
        Self {
            first: None,
            end: None,
            size: (1280, 720),
            textures: None,
            distance: None,
            yaw_deg: None,
            pitch_deg: None,
            background: None,
            renderer: RendererKind::Raster,
            live_emitters: None,
            fp: None,
            wall_panels: None,
        }
    }
}

/// One-line density summary of a Snapshot for the session log:
/// entities by sprite id, item-bearing tiles / item units, and
/// the lit-level histogram over live (non-memory) blocks. This
/// is the numbers half of a live capture — how crowded the
/// place actually is, independent of how the frame reads.
pub fn snapshot_density(snap: &SnapshotT) -> String {
    let entities = snap.entities.as_deref().unwrap_or(&[]);
    let mut by_sprite: std::collections::BTreeMap<&str, usize> = Default::default();
    for e in entities {
        *by_sprite.entry(e.sprite_id.as_deref().unwrap_or("?")).or_default() += 1;
    }
    let mut sprites: Vec<(&str, usize)> = by_sprite.into_iter().collect();
    sprites.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let sprite_list: Vec<String> = sprites
        .iter()
        .take(16)
        .map(|(id, n)| format!("{id}x{n}"))
        .collect();
    let (mut item_tiles, mut item_units, mut stack_entries) = (0usize, 0u64, 0usize);
    let mut lit_hist = [0usize; 7];
    for block in snap.blocks.as_deref().unwrap_or(&[]) {
        if let Some(top) = &block.top_item {
            for (i, &def) in top.iter().enumerate() {
                if def != 0 {
                    item_tiles += 1;
                    item_units += block
                        .item_count
                        .as_ref()
                        .and_then(|c| c.get(i))
                        .copied()
                        .unwrap_or(1) as u64;
                }
            }
        }
        stack_entries += block.item_stacks.as_ref().map_or(0, |v| v.len());
        if let Some(lit) = &block.lit {
            for &l in lit {
                lit_hist[(l.0 as usize).min(6)] += 1;
            }
        }
    }
    format!(
        "entities={} [{}] item_tiles={} item_units={} stack_entries={} \
         lit[DARK={},LOW={},BRIGHT_ONLY={},LIT={},BRIGHT={},MEMORIZED={},BLANK={}]",
        entities.len(),
        sprite_list.join(", "),
        item_tiles,
        item_units,
        stack_entries,
        lit_hist[0],
        lit_hist[1],
        lit_hist[2],
        lit_hist[3],
        lit_hist[4],
        lit_hist[5],
        lit_hist[6],
    )
}

/// Env-gated snapshot diagnostic (`CDDA_VOXEL_DEBUG_SNAPSHOT=1`):
/// the avatar's published sprite + overlay ids verbatim, and every
/// seen, non-BLANK tile's terrain/furniture string id with its
/// position — the evidence needed to name which defs render flat
/// or untextured in a live capture instead of guessing from pixels.
/// Off unless the env var is set; never on the capture hot path
/// beyond one env lookup per Snapshot ingest.
pub fn debug_snapshot_dump(defs: &TileDefsT, snap: &SnapshotT) -> Option<String> {
    if std::env::var_os("CDDA_VOXEL_DEBUG_SNAPSHOT").is_none() {
        return None;
    }
    let mut name: std::collections::HashMap<(u8, u32), String> = Default::default();
    for d in defs.defs.as_deref().unwrap_or(&[]) {
        if let Some(s) = &d.string_id {
            name.insert((d.kind.0, d.id), s.clone());
        }
    }
    let lookup = |kind: proto::TileKind, id: u32| -> String {
        name.get(&(kind.0, id))
            .cloned()
            .unwrap_or_else(|| format!("#{id}"))
    };
    let mut out = String::new();
    for e in snap.entities.as_deref().unwrap_or(&[]) {
        let sprite = e.sprite_id.as_deref().unwrap_or("?");
        if matches!(sprite, "player_male" | "player_female") {
            out.push_str(&format!(
                "debug-snapshot: avatar sprite={sprite} overlays={:?}\n",
                e.overlays.as_deref().unwrap_or(&[])
            ));
        }
    }
    // Seen + lit tiles only: those are the tiles a capture can show.
    let mut tiles: std::collections::BTreeMap<String, Vec<[i32; 3]>> = Default::default();
    for b in snap.blocks.as_deref().unwrap_or(&[]) {
        let o = b.origin.as_ref().map(|v| [v.x, v.y, v.z]).unwrap_or([0; 3]);
        for i in 0..144usize {
            let seen = b.seen.as_ref().and_then(|a| a.get(i)).copied().unwrap_or(0);
            let lit = b.lit.as_ref().and_then(|a| a.get(i)).map(|l| l.0).unwrap_or(6);
            if seen == 0 || lit == 6 {
                continue;
            }
            let pos = [o[0] + (i % 12) as i32, o[1] + (i / 12) as i32, o[2]];
            if let Some(&ter) = b.terrain.as_ref().and_then(|a| a.get(i)) {
                if ter != 0 {
                    tiles
                        .entry(format!("terrain {}", lookup(proto::TileKind::Terrain, ter)))
                        .or_default()
                        .push(pos);
                }
            }
            if let Some(&furn) = b.furniture.as_ref().and_then(|a| a.get(i)) {
                if furn != 0 {
                    tiles
                        .entry(format!(
                            "furniture {}",
                            lookup(proto::TileKind::Furniture, furn)
                        ))
                        .or_default()
                        .push(pos);
                }
            }
        }
    }
    for (id, positions) in &tiles {
        out.push_str(&format!(
            "debug-snapshot: {id} x{} at {:?}\n",
            positions.len(),
            positions
        ));
    }
    Some(out)
}

/// Session configuration for [`run_connect_with`].
pub struct ConnectConfig {
    pub input: ConnectInput,
    /// Publish the live wire scene after every applied flush.
    pub share: Option<SharedWireScene>,
    /// Publish the prepared UI frame after every validated
    /// `UiFrame` ingest (the windowed app's menu source).
    pub ui_share: Option<SharedUiScene>,
    /// Publish the menu/map mode after every `UiFrame`
    /// ingest, mode-only frames included (fp-review
    /// fix 1 — the windowed app's key-routing truth).
    pub ui_mode_share: Option<SharedUiMode>,
    /// Publish the paired `MenuView` after every `UiFrame`
    /// ingest (the windowed app's Blitz menu source).
    pub menu_share: Option<SharedMenuView>,
    /// Publish the paired `HudView` after every `UiFrame`
    /// ingest (slice 8 — the windowed app's Blitz HUD
    /// source).
    pub hud_share: Option<SharedHudView>,
    /// Publish the live transient snapshot after every
    /// `Effects` ingest (slice 4 — the windowed app's live
    /// scratch/tracer source).
    pub transient_share: Option<SharedTransients>,
    /// Session-clock epoch shared with the windowed app
    /// (slice 4): when set, the session's `start` is this
    /// Instant, so the app's frame clock for transients is
    /// the same epoch as the emitters' start times. `None`
    /// = the session anchors its own clock at connect time
    /// (the gate/headless posture — no window reads it).
    pub clock_start: Option<Instant>,
    pub captures: Option<ConnectCaptures>,
    /// Voxelizer output directory holding the furniture
    /// model table (Lane G): when set, the session loads it
    /// once and every published wire scene carries the
    /// snapshot-derived furniture prop scene. `None` = the
    /// coarse-only live world. A load failure is logged and
    /// the session continues without props (the protocol is
    /// the session's job; props are presentation).
    pub models_dir: Option<PathBuf>,
    /// Billboard atlas directory (`sprites.json` + `sprites.png`,
    /// the voxelizer/billboard format): when set, the session
    /// loads it once and captures seat the live world's
    /// entities — player character included — as billboards.
    /// `None` = captures carry no billboard pass. A load
    /// failure is logged and the session continues without
    /// billboards (presentation, not protocol).
    pub billboards_dir: Option<PathBuf>,
    /// Video options (slice 2): where `VideoSettingsRequest`
    /// picks from the game go — the windowed app's receiver,
    /// which validates/applies/persists and echoes the
    /// corrected `VideoState` back on the input channel.
    /// `None` (headless `--connect`: no window to apply to)
    /// logs and drops picks; the game's rows then stay at
    /// the last echo, and with no echo ever sent they render
    /// disabled ("not available in this session").
    pub video_requests: Option<mpsc::Sender<VideoSettingsRequestT>>,
    /// Fork Modern-UI publish F0 (plan §2.4): the
    /// authoritative menu-style state to send
    /// immediately after HelloAck (and the
    /// "ui-publish-v1" HelloAck capability is
    /// advertised only while its `ui_publish` is on, so
    /// a toggle-off handshake is byte-identical to
    /// before F0). A fresh session (reconnect) sends it
    /// again — there is no in-process reconnect loop,
    /// one session per process. `None` (headless gates /
    /// embedders that do not seat settings) sends
    /// nothing and advertises no publish capability:
    /// today's behaviour exactly.
    pub ui_style: Option<UiStyleRequestT>,
    /// Where game -> engine `UiStyleRequest` picks (an
    /// Options-row change) go — the windowed app's
    /// receiver, which persists and echoes the
    /// authoritative state back on the input channel.
    /// `None` logs and drops picks, like
    /// `video_requests`.
    pub ui_style_requests: Option<mpsc::Sender<UiStyleRequestT>>,
}

impl Default for ConnectConfig {
    fn default() -> Self {
        Self {
            input: ConnectInput::Stdin,
            share: None,
            ui_share: None,
            ui_mode_share: None,
            menu_share: None,
            hud_share: None,
            transient_share: None,
            clock_start: None,
            captures: None,
            models_dir: None,
            billboards_dir: None,
            video_requests: None,
            ui_style: None,
            ui_style_requests: None,
        }
    }
}

/// What a finished session did (the headless `--connect`
/// discards it; gates and embedders assert on it).
#[derive(Default)]
pub struct ConnectReport {
    pub player_pos: Option<[i32; 3]>,
    pub snapshots: usize,
    pub deltas: usize,
    pub inputs_sent: usize,
    /// Capture outcomes in order (first, then end) for the
    /// captures that were configured: `Ok(path)` = the PNG
    /// was written from the live wire world.
    pub captures: Vec<Result<PathBuf, String>>,
    /// The session's final live state (defs + delta-fed
    /// snapshot + player position) — what the last published
    /// wire scene was built from.
    pub live: LiveWorld,
}

/// Session counters, printed as the summary at the end.
#[derive(Default)]
struct Stats {
    snapshots: usize,
    deltas: usize,
    light_updates: usize,
    env_updates: usize,
    effects: usize,
    ui_frames: usize,
    menu_views: usize,
    hud_views: usize,
    craft_verdicts: usize,
    video_requests: usize,
    ui_style_requests: usize,
    pongs: usize,
    inputs_sent: usize,
}

struct Session {
    stream: UnixStream,
    dec: FrameDecoder,
    seqs: SeqTracker,
    heartbeat: HeartbeatTracker,
    start: Instant,
    defs: Option<TileDefsT>,
    player_pos: Option<[i32; 3]>,
    stats: Stats,
    live: LiveWorld,
    share: Option<SharedWireScene>,
    /// The transient snapshot's channel (slice 4): replaced
    /// after every `Effects` ingest, polled per frame by the
    /// windowed app.
    transient_share: Option<SharedTransients>,
    /// The UI lane's channel: `UiFrame` notes are handed off
    /// here (a cheap clone) and prepared + published on the
    /// UI thread — the world thread never touches the shm
    /// store (see the module's thread topology).
    ui_tx: Option<mpsc::Sender<proto::UiFrameT>>,
    /// Where ingested `UiFrame.mode` publishes
    /// (fp-review fix 1; see [`SharedUiMode`]).
    ui_mode_share: Option<SharedUiMode>,
    /// MenuView/UiFrame pairing for the Blitz menu share:
    /// fed in stream order from `ingest`, so the pair can
    /// never split across the UI lane's async publish.
    menu_pairing: MenuViewPairing,
    /// Serialises socket writes against the input lane
    /// thread, which sends `Input` messages on its own
    /// cloned stream handle.
    send_lock: Arc<Mutex<()>>,
    captures: Option<ConnectCaptures>,
    capture_outcomes: Vec<Result<PathBuf, String>>,
    first_capture_done: bool,
    /// A stream seq gap was seen and a `ResyncRequest` is in
    /// flight: further gaps do not re-request (the answering
    /// Snapshot is already coming). Cleared when a Snapshot
    /// is accepted.
    resync_pending: bool,
    /// Video options (slice 2): picks from the game are
    /// forwarded to the windowed app here (see
    /// `ConnectConfig::video_requests`).
    video_requests: Option<mpsc::Sender<VideoSettingsRequestT>>,
    /// Fork Modern-UI publish F0: picks from the game
    /// are forwarded to the windowed app here (see
    /// `ConnectConfig::ui_style_requests`).
    ui_style_requests: Option<mpsc::Sender<UiStyleRequestT>>,
}

impl Session {
    fn send(&mut self, msg: &MessageT) -> Result<(), String> {
        let framed = FrameEncoder::encode(&encode_message(msg));
        let _guard = self.send_lock.lock().expect("send lock");
        self.stream
            .write_all(&framed)
            .map_err(|e| format!("client send: {e}"))
    }

    /// Ask the server for a fresh Snapshot after a stream seq
    /// gap. One request per gap episode: the answering
    /// Snapshot is ordered after everything the server sent
    /// before it read the request, so a single request always
    /// suffices; `resync_pending` suppresses duplicates from
    /// the deltas that arrive while it is in flight.
    fn request_resync(&mut self, why: &str) {
        if self.resync_pending {
            return;
        }
        self.resync_pending = true;
        let mut req = ResyncRequestT::default();
        req.last_seq = self.seqs.last_seq();
        req.epoch = self.seqs.epoch().unwrap_or(0);
        println!(
            "connect: seq gap ({why}) — requesting a resync snapshot (last_seq={} epoch={})",
            req.last_seq, req.epoch
        );
        if let Err(e) = self.send(&MessageT::ResyncRequest(Box::new(req))) {
            println!("connect: resync request send failed: {e}");
        }
    }

    /// Feed a non-Delta seq-bearing carrier (LightUpdate,
    /// EnvironmentUpdate, Effects) to the seq tracker. The
    /// stream's seq counter spans ALL carriers, so an
    /// unobserved carrier reads as a gap on the next Delta
    /// (the 2026-11-25 smash stall). A gap observed HERE
    /// means a Delta (or carrier) was genuinely lost: ask
    /// for a resync the same way a gapped Delta does.
    fn observe_carrier(
        &mut self,
        kind: &str,
        seq: u64,
        epoch: Option<u64>,
    ) -> DeltaDecision {
        let decision = self.seqs.observe_carrier(seq, epoch);
        match decision {
            DeltaDecision::Apply => {}
            DeltaDecision::Discard => {
                println!("connect: {kind} seq={seq} discarded (duplicate/stale)");
            }
            DeltaDecision::NeedsSnapshot => {
                println!("connect: {kind} seq={seq} skips a seq — a stream message was lost");
                self.request_resync(kind);
            }
        }
        decision
    }

    /// Read one message if a complete frame is buffered or
    /// arrives within `wait`. Ok(None) = nothing complete yet.
    fn poll_message(&mut self, wait: Duration) -> Result<Option<MessageT>, String> {
        if let Some(frame) = self.dec.next_frame().map_err(|e| format!("frame: {e}"))? {
            return Ok(Some(
                decode_message(&frame).map_err(|e| format!("decode: {e}"))?,
            ));
        }
        self.stream
            .set_read_timeout(Some(wait))
            .map_err(|e| format!("set timeout: {e}"))?;
        let mut buf = [0u8; 16384];
        match self.stream.read(&mut buf) {
            Ok(0) => Err("server closed the connection".to_string()),
            Ok(n) => {
                self.dec.push(&buf[..n]);
                match self.dec.next_frame().map_err(|e| format!("frame: {e}"))? {
                    Some(frame) => Ok(Some(
                        decode_message(&frame).map_err(|e| format!("decode: {e}"))?,
                    )),
                    None => Ok(None),
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                Ok(None)
            }
            Err(e) => Err(format!("client read: {e}")),
        }
    }

    fn expect(&mut self, what: &str) -> Result<MessageT, String> {
        self.expect_within(what, Duration::from_secs(30))
    }

    /// [`Self::expect`] with a caller-chosen deadline. Pings
    /// once a second while waiting: the fork drops a silent
    /// handshaken peer after 3 s, and a Snapshot can be a
    /// whole chargen away when the client connects first.
    fn expect_within(&mut self, what: &str, within: Duration) -> Result<MessageT, String> {
        let deadline = Instant::now() + within;
        let mut last_ping = Instant::now();
        loop {
            if let Some(msg) = self.poll_message(Duration::from_millis(100))? {
                return Ok(msg);
            }
            if Instant::now() >= deadline {
                return Err(format!("timed out waiting for {what}"));
            }
            if last_ping.elapsed() > Duration::from_secs(1) {
                last_ping = Instant::now();
                let mut ping = PingT::default();
                ping.sent_ms = now_ms(self.start);
                let _ = self.send(&MessageT::Ping(Box::new(ping)));
            }
        }
    }

    fn note_player(&mut self, entities: &[proto::EntityT]) {
        for e in entities {
            if matches!(
                e.sprite_id.as_deref(),
                Some("player_male") | Some("player_female")
            ) {
                if let Some(p) = &e.pos {
                    let pos = [p.x, p.y, p.z];
                    if self.player_pos != Some(pos) {
                        self.player_pos = Some(pos);
                        println!("connect: player at {pos:?}");
                    }
                }
            }
        }
    }

    /// Publish the live wire scene to the shared slot a
    /// windowed consumer polls (no-op when not sharing).
    fn publish(&self) {
        if let Some(share) = &self.share {
            *share.lock().expect("wire share lock") = self.live.wire_scene();
        }
    }

    /// Publish the live transient snapshot to the shared slot
    /// a windowed consumer polls (no-op when not sharing).
    /// Called after every `Effects` ingest — the wire scene
    /// itself is untouched (a transient publish must not pay
    /// for a world rebuild).
    fn publish_transients(&self) {
        if let Some(share) = &self.transient_share {
            *share.lock().expect("transient share lock") = Some(self.live.transient_scene());
        }
    }

    /// Capture one frame from the live wire world to `out`
    /// and record the outcome. A missing adapter is an
    /// outcome, not a session failure — the session's job is
    /// the protocol; the capture is evidence about it.
    fn capture_live(&mut self, out: &Path, caps: &ConnectCaptures) {
        // A capture blocks this loop for tens of seconds on a
        // software adapter (texture load + llvmpipe raster);
        // the fork drops a silent handshaken peer after 3 s,
        // which killed the session right after the first lab
        // capture (broken pipe on the next ping). Ping from a
        // side thread for the duration — writes serialise on
        // the same send lock the input lane uses.
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ping_thread = self.stream.try_clone().ok().map(|mut stream| {
            let stop = stop.clone();
            let send_lock = self.send_lock.clone();
            let start = self.start;
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                    let mut ping = PingT::default();
                    ping.sent_ms = now_ms(start);
                    let framed =
                        FrameEncoder::encode(&encode_message(&MessageT::Ping(Box::new(ping))));
                    let _guard = send_lock.lock().expect("send lock");
                    if stream.write_all(&framed).is_err() {
                        break;
                    }
                }
            })
        });
        let outcome = match self
            .live
            .capture_args_with(out, caps.size, now_ms(self.start), caps)
        {
            Some(args) => crate::capture::run_capture(&args)
                .map(|o| {
                    println!(
                        "connect: captured live wire world -> {} ({} distinct colors)",
                        o.out.display(),
                        o.distinct_colors
                    );
                    o.out
                })
                .map_err(|e: CaptureError| e.to_string()),
            None => Err("no live world to capture yet".to_string()),
        };
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = ping_thread {
            let _ = t.join();
        }
        self.capture_outcomes.push(outcome);
    }

    fn ingest(&mut self, msg: &MessageT) -> Result<(), String> {
        self.heartbeat.note_seen(now_ms(self.start));
        match msg {
            MessageT::Snapshot(s) => {
                self.stats.snapshots += 1;
                if !self.seqs.accept_snapshot(s.seq, s.epoch) {
                    println!(
                        "connect: snapshot seq={} epoch={} rejected by the seq tracker (stale)",
                        s.seq, s.epoch
                    );
                    return Ok(());
                }
                // A live base state again: any resync episode
                // is over (this may be the answering Snapshot).
                self.resync_pending = false;
                if let Some(defs) = &self.defs {
                    let map = crate::snapshot_world::build_snapshot_world(
                        defs,
                        s,
                        WorldScale::default(),
                        &crate::wire::palette_resolver(defs),
                    );
                    println!(
                        "connect: snapshot seq={} epoch={} -> world ({} chunks)",
                        s.seq,
                        s.epoch,
                        map.chunks.len()
                    );
                }
                println!("connect: snapshot density: {}", snapshot_density(s));
                if let Some(defs) = &self.defs {
                    if let Some(dump) = debug_snapshot_dump(defs, s) {
                        print!("{dump}");
                    }
                }
                self.live.note_snapshot(s);
                self.publish();
                if !self.first_capture_done {
                    self.first_capture_done = true;
                    if let Some(caps) = &self.captures {
                        if let Some(first) = caps.first.clone() {
                            let caps = caps.clone();
                            self.capture_live(&first, &caps);
                        }
                    }
                }
                if let Some(entities) = &s.entities {
                    self.note_player(entities);
                }
                if let Some(env) = &s.environment {
                    println!(
                        "connect: environment turn={} weather={:?}",
                        env.turn,
                        env.weather_id.as_deref().unwrap_or("?")
                    );
                }
            }
            MessageT::Delta(d) => {
                self.stats.deltas += 1;
                match self.seqs.observe_delta(d.seq, d.epoch) {
                    DeltaDecision::Apply => {}
                    DeltaDecision::Discard => {
                        println!("connect: delta seq={} discarded (duplicate/stale)", d.seq);
                        return Ok(());
                    }
                    DeltaDecision::NeedsSnapshot => {
                        // Gap: this Delta's base state is not
                        // ours, so it cannot apply. Ask the
                        // server for a fresh Snapshot (the
                        // additive ResyncRequest) and discard
                        // until it lands — deltas after the gap
                        // keep failing the seq check, and the
                        // answering Snapshot resets the tracker.
                        // (Pre-ResyncRequest the client just
                        // waited for a map shift, which wedged
                        // the world for the whole session.)
                        println!(
                            "connect: delta seq={} epoch={} skips a seq — awaiting a fresh snapshot",
                            d.seq, d.epoch
                        );
                        self.request_resync("delta");
                        return Ok(());
                    }
                }
                self.live.note_delta(d);
                self.publish();
                if let Some(entities) = &d.entity_updates {
                    self.note_player(entities);
                }
            }
            MessageT::LightUpdate(lu) => {
                self.stats.light_updates += 1;
                // The seq MUST be observed (it consumed a
                // stream seq), and — Phase 4 — the CONTENT
                // folds into the held snapshot when the seq
                // applies, then republishes: a light-only
                // turn relights the live frame instead of
                // waiting for the next structural flush.
                // A discarded (stale) or gapped update never
                // applies: its base state is not ours.
                if self.observe_carrier("light update", lu.seq, Some(lu.epoch))
                    == DeltaDecision::Apply
                    && self.live.note_light_update(lu)
                {
                    self.publish();
                }
            }
            MessageT::EnvironmentUpdate(e) => {
                self.stats.env_updates += 1;
                self.observe_carrier("environment update", e.seq, Some(e.epoch));
                self.live.note_environment(e);
                println!(
                    "connect: environment turn={} weather={:?} sun_alt={:.1}",
                    e.turn,
                    e.weather_id.as_deref().unwrap_or("?"),
                    e.sun_altitude_deg
                );
            }
            MessageT::Effects(fx) => {
                self.stats.effects += fx.events.as_ref().map_or(0, |v| v.len());
                // Effects has a seq but no epoch field. This
                // observation is the smash-stall fix proper: a
                // landed smash's Effects used to consume a seq
                // the tracker never saw, and the next Delta
                // read as a gap.
                self.observe_carrier("effects", fx.seq, None);
                // Slice 4: ingest AFTER the seq observation
                // (the ordering above is load-bearing — the
                // seq tracker decides what is stale), then
                // publish the transient snapshot for the
                // windowed frame loop.
                self.live.note_effects(fx, now_ms(self.start));
                self.publish_transients();
            }
            MessageT::HudView(view) => {
                self.stats.hud_views += 1;
                // Held pending until its UiFrame pairs it
                // (see MenuViewPairing): stream order here
                // is the pairing guarantee. Slice 8 order:
                // HudView -> MenuView -> verdict -> UiFrame.
                self.menu_pairing.ingest_hud((**view).clone());
            }
            MessageT::MenuView(view) => {
                self.stats.menu_views += 1;
                // Held pending until its UiFrame pairs it
                // (see MenuViewPairing): stream order here
                // is the pairing guarantee.
                self.menu_pairing.ingest_menu((**view).clone());
            }
            MessageT::CraftRequirementsView(_view) => {
                // Requirements verdict (slice 3): paired with
                // the UiFrame that follows, like MenuView.
                // Ingested and counted; the same verdict
                // rides inside the Crafting MenuView payload
                // (slice 8), which is what the live document
                // renders its Craft button/overlay from.
                self.stats.craft_verdicts += 1;
            }
            MessageT::UiFrame(note) => {
                self.stats.ui_frames += 1;
                // Mode first, on this thread (fp-review
                // fix 1): the UI lane may drop the grid
                // (shm unopenable, prepare failure) and a
                // mode-only frame has no grid at all —
                // neither may lose the menu/map fact key
                // routing depends on.
                if let Some(share) = &self.ui_mode_share {
                    *share.lock().expect("ui mode share lock") = Some(note.mode);
                }
                if ui_frame_is_mode_only(note) {
                    // Pairs with nothing: seated MenuView /
                    // HudView slots stand, no shm prepare.
                    return Ok(());
                }
                self.menu_pairing.ingest_frame();
                // Hand off to the UI lane: validation +
                // prepare + publish happen on the UI thread,
                // so a menu frame never waits behind a world
                // build on this thread (and a UI stall never
                // blocks the world). The note is the whole
                // cost here — one clone.
                if let Some(tx) = &self.ui_tx {
                    let _ = tx.send((**note).clone());
                }
            }
            MessageT::VideoSettingsRequest(req) => {
                // Video options (slice 2): a pick from the
                // Options rows. The windowed app validates
                // against the real monitor, applies,
                // persists, and echoes the corrected
                // VideoState on the input channel. No app
                // linked (headless --connect): log and drop
                // — there is no window to apply to, and the
                // rows keep showing the last echo.
                self.stats.video_requests += 1;
                println!(
                    "connect: video settings request mode={:?} resolution={:?}",
                    req.mode,
                    req.resolution.as_ref().map(|r| (r.width, r.height))
                );
                match &self.video_requests {
                    Some(tx) => {
                        if tx.send((**req).clone()).is_err() {
                            println!("connect: video request dropped (window app gone)");
                        }
                    }
                    None => {
                        println!("connect: video request dropped (no window linked)");
                    }
                }
            }
            MessageT::UiStyleRequest(req) => {
                // Fork Modern-UI publish F0 (plan §2.4
                // [AD] same shape both ways): an
                // Options-row pick from the game. The
                // windowed app persists it and echoes the
                // authoritative state back on the input
                // channel. No app linked: log and drop —
                // the rows keep showing the last echo.
                self.stats.ui_style_requests += 1;
                println!(
                    "connect: ui style request ui_publish={} global_style={:?} overrides={}",
                    req.ui_publish,
                    req.global_style,
                    req.overrides.as_ref().map_or(0, |v| v.len())
                );
                match &self.ui_style_requests {
                    Some(tx) => {
                        if tx.send((**req).clone()).is_err() {
                            println!("connect: ui style request dropped (window app gone)");
                        }
                    }
                    None => {
                        println!("connect: ui style request dropped (no window linked)");
                    }
                }
            }
            MessageT::Ping(p) => {
                let mut pong = proto::PongT::default();
                pong.nonce = p.nonce;
                pong.sent_ms = p.sent_ms;
                self.send(&MessageT::Pong(Box::new(pong)))?;
            }
            MessageT::Pong(_) => {
                self.stats.pongs += 1;
            }
            MessageT::Shutdown(_) => {
                return Err("server sent Shutdown".to_string());
            }
            other => {
                println!("connect: ignoring {other:?}");
            }
        }
        Ok(())
    }
}

/// The UI lane: a dedicated thread owning the UI shm store
/// and the [`SharedUiScene`] publish (see the module's
/// thread topology). It receives `UiFrame` notes, validates
/// + prepares each against the store, and publishes the
/// prepared frame for the windowed consumer. It exits when
/// its channel closes (session end).
fn spawn_ui_lane(
    shm_path: PathBuf,
    ui_share: Option<SharedUiScene>,
) -> (mpsc::Sender<proto::UiFrameT>, std::thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<proto::UiFrameT>();
    let handle = std::thread::spawn(move || {
        let mut store: Option<ui_share::UiShmStore> = None;
        let mut store_tried = false;
        while let Ok(note) = rx.recv() {
            if !store_tried {
                store_tried = true;
                // The shm path is agreed alongside the
                // handshake by convention (docs/phase4-ui.md):
                // the server's store sits beside its socket
                // at `<socket>.ui-shm` unless configured
                // otherwise; the UiFrame carries the rest.
                match ui_share::UiShmStore::open_file(&shm_path) {
                    Ok(s) => {
                        println!("connect: ui shm attached ({})", shm_path.to_string_lossy());
                        store = Some(s);
                    }
                    Err(e) => {
                        println!(
                            "connect: ui shm open failed ({}): {e}",
                            shm_path.to_string_lossy()
                        );
                    }
                }
            }
            let Some(store) = &store else { continue };
            match crate::frame::prepare_ui(store, &note) {
                Ok(prepared) => {
                    println!(
                        "connect: ui frame seq={} mode={:?} ({} tight pixels)",
                        note.seq,
                        note.mode,
                        prepared.tight.len()
                    );
                    if let Some(share) = &ui_share {
                        *share.lock().expect("ui share lock") = Some(prepared);
                    }
                }
                Err(e) => {
                    println!("connect: ui frame seq={} failed validation: {e}", note.seq)
                }
            }
        }
    });
    (tx, handle)
}

/// The input lane: a dedicated thread forwarding inputs
/// from the input source to the socket as `Input` messages
/// (and PickResults as `PickResult` messages) the moment
/// they arrive — never queued behind world ingest on the
/// session thread. `SESSION_END_KEY` or a closed source
/// sets `end_flag` (the session loop then drains + shuts
/// down as before); `stop_flag` ends the lane when the
/// session is over. Returns the lane handle and the shared
/// inputs-sent counter (Input messages only — a PickResult
/// is a query answer, not an input).
#[allow(clippy::too_many_arguments)]
fn spawn_input_lane(
    rx: mpsc::Receiver<LiveInput>,
    mut stream: UnixStream,
    send_lock: Arc<Mutex<()>>,
    end_flag: Arc<std::sync::atomic::AtomicBool>,
    stop_flag: Arc<std::sync::atomic::AtomicBool>,
) -> (
    std::thread::JoinHandle<()>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    use std::sync::atomic::Ordering;
    let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let sent_thread = sent.clone();
    let handle = std::thread::spawn(move || {
        loop {
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(LiveInput::Key(SESSION_END_KEY)) => {
                    end_flag.store(true, Ordering::Relaxed);
                    break;
                }
                Ok(value) => {
                    let (msg, is_input) = match value {
                        LiveInput::Key(code) => {
                            let mut input = InputT::default();
                            input.kind = InputKind::Key;
                            input.key_code = code;
                            input.pressed = true;
                            (MessageT::Input(Box::new(input)), true)
                        }
                        LiveInput::Input(input) => (MessageT::Input(Box::new(input)), true),
                        LiveInput::Pick(pick) => (MessageT::PickResult(pick), false),
                        LiveInput::VideoState(state) => (MessageT::VideoState(state), false),
                        LiveInput::UiStyleRequest(req) => {
                            (MessageT::UiStyleRequest(req), false)
                        }
                    };
                    let framed = FrameEncoder::encode(&encode_message(&msg));
                    let _guard = send_lock.lock().expect("send lock");
                    if stream.write_all(&framed).is_err() {
                        end_flag.store(true, Ordering::Relaxed);
                        break;
                    }
                    if is_input {
                        sent_thread.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    // Input closed: end the session cleanly too.
                    end_flag.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
    });
    (handle, sent)
}

/// The HelloAck this engine sends (F0, plan §2.4):
/// the sample ack — whose capabilities already carry
/// the pre-existing "ui-shm-v1" (the engine opens the
/// shm store for the sim today, publish toggle or
/// not) — plus "ui-mode-v1" ALWAYS (fp-review fix 1:
/// the fork signals menu/map mode on change even with
/// grid publish off, so FP/WASD keys route raw in
/// real-game menus by default) and "ui-publish-v1"
/// ONLY while ui-publish is effectively on. Gating the
/// publish tag on the toggle [AD] means turning
/// publish on mid-session cannot add the capability
/// until the next session (reconnect re-advertises),
/// while turning it off mid-session works at once via
/// `UiStyleRequest.ui_publish`. The fork must gate
/// grid publish on BOTH the capability and the live
/// `ui_publish` value, and must reset both on a new
/// handshake that lacks the tag. The mode tag is not
/// toggle-gated: mode is input-routing truth, not a
/// publish feature, and its default-on flip question
/// (F14) is about the grid, not this.
pub fn hello_ack(ui_publish: bool) -> proto::HelloAckT {
    let mut ack = sample_hello_ack();
    let caps = ack.capabilities.get_or_insert_with(Vec::new);
    caps.push("ui-mode-v1".to_string());
    if ui_publish {
        caps.push("ui-publish-v1".to_string());
    }
    ack
}

/// F0 E4 backstop: clears the published UI slots when
/// a session ends by ANY path (clean teardown clears
/// them explicitly after joining the lanes; an early
/// `?` return — handshake failure, dead heartbeat,
/// Shutdown from the peer — drops this guard instead).
/// Without it the windowed app would hold the dead
/// peer's seated menu/HUD/grid indefinitely.
struct ClearUiSharesOnDrop {
    menu_share: Option<SharedMenuView>,
    hud_share: Option<SharedHudView>,
    ui_share: Option<SharedUiScene>,
    ui_mode_share: Option<SharedUiMode>,
}

impl Drop for ClearUiSharesOnDrop {
    fn drop(&mut self) {
        if let Some(share) = &self.menu_share {
            *share.lock().expect("menu share lock") = None;
        }
        if let Some(share) = &self.hud_share {
            *share.lock().expect("hud share lock") = None;
        }
        if let Some(share) = &self.ui_share {
            *share.lock().expect("ui share lock") = None;
        }
        if let Some(share) = &self.ui_mode_share {
            *share.lock().expect("ui mode share lock") = None;
        }
    }
}

/// Run the `--connect` session until `Q`, stdin EOF, a dead
/// heartbeat, or a protocol failure. Returns Ok on a clean
/// session end (Shutdown sent and acknowledged by exit).
pub fn run_connect(socket_path: &Path) -> Result<(), String> {
    run_connect_with(socket_path, ConnectConfig::default()).map(|_| ())
}

/// [`run_connect`] with a full configuration: input source,
/// live-scene sharing, and live-world captures. Returns the
/// session report on a clean end.
pub fn run_connect_with(
    socket_path: &Path,
    config: ConnectConfig,
) -> Result<ConnectReport, String> {
    // Slice 4: when the windowed app passes its own clock epoch,
    // the session anchors to it, so the app's frame clock and the
    // emitters' start times share an epoch (a skew here would
    // freeze or stretch every live effect by the spawn-to-window
    // delay). Otherwise the session anchors its own clock.
    let start = config.clock_start.unwrap_or_else(Instant::now);
    // F0 E4: declared first so it drops last — every
    // exit path clears the seated UI slots.
    let _clear_ui_on_drop = ClearUiSharesOnDrop {
        menu_share: config.menu_share.clone(),
        hud_share: config.hud_share.clone(),
        ui_share: config.ui_share.clone(),
        ui_mode_share: config.ui_mode_share.clone(),
    };
    // Poll-connect: the server may still be starting.
    let stream = {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match UnixStream::connect(socket_path) {
                Ok(s) => break s,
                Err(e) => {
                    if Instant::now() >= deadline {
                        return Err(format!("cannot connect to {}: {e}", socket_path.display()));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    };
    // Thread lanes (see the module topology): the UI lane
    // starts now so even the handshake's UiFrame is prepared
    // off the world thread; the input lane starts after the
    // handshake (its stream handle is cloned below).
    let send_lock = Arc::new(Mutex::new(()));
    let mut shm_path = socket_path.as_os_str().to_os_string();
    shm_path.push(".ui-shm");
    let (ui_tx, ui_lane) = spawn_ui_lane(PathBuf::from(shm_path), config.ui_share.clone());
    let mut session = Session {
        stream,
        dec: FrameDecoder::new(),
        seqs: SeqTracker::new(),
        heartbeat: HeartbeatTracker::new(0),
        start,
        defs: None,
        player_pos: None,
        stats: Stats::default(),
        live: LiveWorld::new(),
        share: config.share,
        transient_share: config.transient_share,
        ui_tx: Some(ui_tx),
        ui_mode_share: config.ui_mode_share.clone(),
        menu_pairing: MenuViewPairing::new(config.menu_share.clone(), config.hud_share.clone()),
        send_lock: send_lock.clone(),
        captures: config.captures,
        capture_outcomes: Vec::new(),
        first_capture_done: false,
        resync_pending: false,
        video_requests: config.video_requests,
        ui_style_requests: config.ui_style_requests,
    };
    // Entity billboards: load the sprite atlas once, up front;
    // a failure leaves captures billboard-less (logged).
    if let Some(dir) = &config.billboards_dir {
        match billboard::atlas::SpriteAtlas::load(dir) {
            Ok(atlas) => {
                println!(
                    "connect: billboard atlas loaded from {} (entity billboards on)",
                    dir.display()
                );
                session.live.set_billboard_atlas(Some(atlas));
            }
            Err(e) => {
                println!(
                    "connect: billboard atlas at {} failed to load ({e}); entity billboards off",
                    dir.display()
                );
            }
        }
    }

    // Lane G: load the furniture model table once, up front;
    // a failure leaves the session coarse-only (logged).
    if let Some(dir) = &config.models_dir {
        match crate::materials::MaterialTable::load_cached(dir) {
            Ok(table) => {
                println!(
                    "connect: furniture model table loaded from {} (live props on)",
                    dir.display()
                );
                session.live.set_props_table(Some(table));
            }
            Err(e) => {
                println!(
                    "connect: furniture model table at {} failed to load ({e}); live props off",
                    dir.display()
                );
            }
        }
    }

    // Handshake: Hello, HelloAck, TileDefs, Snapshot, UiFrame.
    match session.expect("Hello")? {
        MessageT::Hello(h) => {
            if h.protocol_version != proto::PROTOCOL_VERSION {
                return Err(format!(
                    "server speaks protocol {}, engine speaks {}",
                    h.protocol_version,
                    proto::PROTOCOL_VERSION
                ));
            }
            println!(
                "connect: hello from game {:?} tileset {:?} (protocol {})",
                h.game_version.as_deref().unwrap_or("?"),
                h.tileset_id.as_deref().unwrap_or("?"),
                h.protocol_version
            );
        }
        other => return Err(format!("expected Hello, got {other:?}")),
    }
    // F0 (plan §2.4): HelloAck capabilities gate on the
    // effective ui-publish toggle (see `hello_ack`),
    // then the authoritative UiStyleRequest rides
    // immediately after the ack — before TileDefs, so a
    // fork still sitting in its main menu (no defs yet)
    // learns the style/toggle from its H6 poll drain,
    // and the sim applies it when its server loop reads
    // it after the handshake publish. Old peers ignore
    // the unknown union member.
    let ui_publish = config.ui_style.as_ref().is_some_and(|r| r.ui_publish);
    session.send(&MessageT::HelloAck(Box::new(hello_ack(ui_publish))))?;
    if let Some(req) = &config.ui_style {
        session.send(&MessageT::UiStyleRequest(Box::new(req.clone())))?;
    }
    // F1 E3 pre-world phase: the input lane starts NOW, before
    // TileDefs -- a fork peer sits at its main menu (then
    // chargen) publishing MenuView/UiFrame pairs and consuming
    // clicks for as long as the player takes, and TileDefs only
    // exist after g->setup() loads mods. The old handshake
    // blocked on expect("TileDefs") (30 s deadline, any other
    // message an error), so a pre-world MenuView killed the
    // session and no click could ever drive the menu that
    // produces TileDefs. Now: ingest everything (UI pairs seat
    // through the pairing + UI lane as usual) until TileDefs
    // then Snapshot land, pinging once a second; silence is
    // NOT fatal in this phase (worldgen/setup loading blocks
    // the fork's poll for stretches) [AD] -- socket close
    // still errors, and the input source ending (window close
    // / stdin Q) breaks to the drain+shutdown below. A sim
    // peer sends TileDefs+Snapshot immediately, so its path is
    // the same messages in the same order.
    // fp-review fix 1: mode-only UiFrame sentinels (publish
    // off) arrive in this same phase and ingest like any
    // other message -- the mode slot seats before pairing,
    // so pre-world menu mode is known from the first frame.
    let source_rx = match config.input {
        ConnectInput::Channel(rx) => rx,
        ConnectInput::Stdin => {
            let (tx, rx) = mpsc::channel::<LiveInput>();
            std::thread::spawn(move || {
                let stdin = std::io::stdin();
                let mut lock = stdin.lock();
                let mut buf = [0u8; 1];
                loop {
                    match lock.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let code = match buf[0] {
                                b'Q' => SESSION_END_KEY,
                                0x1b => ui_share::input::KEY_ESCAPE,
                                b => b as i32,
                            };
                            if tx.send(LiveInput::Key(code)).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
            rx
        }
    };
    let input_stream = session
        .stream
        .try_clone()
        .map_err(|e| format!("client input stream clone: {e}"))?;
    let end_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (input_lane, inputs_sent_counter) = spawn_input_lane(
        source_rx,
        input_stream,
        send_lock.clone(),
        end_flag.clone(),
        stop_flag.clone(),
    );
    let mut have_snapshot = false;
    {
        let mut last_ping = Instant::now();
        while !have_snapshot {
            if end_flag.load(std::sync::atomic::Ordering::Relaxed) {
                println!("connect: input ended before TileDefs/Snapshot (pre-world)");
                break;
            }
            match session.poll_message(Duration::from_millis(100))? {
                Some(MessageT::TileDefs(td)) => {
                    println!(
                        "connect: tiledefs ({} defs)",
                        td.defs.as_ref().map_or(0, |d| d.len())
                    );
                    session.live.note_defs(&td);
                    session.defs = Some((*td).clone());
                }
                Some(MessageT::Snapshot(snap)) => {
                    if session.defs.is_none() {
                        return Err("expected TileDefs before Snapshot".to_string());
                    }
                    session.ingest(&MessageT::Snapshot(snap))?;
                    have_snapshot = true;
                }
                Some(other) => {
                    session.ingest(&other)?;
                }
                None => {}
            }
            if last_ping.elapsed() > Duration::from_secs(1) {
                last_ping = Instant::now();
                let mut ping = PingT::default();
                ping.sent_ms = now_ms(session.start);
                let _ = session.send(&MessageT::Ping(Box::new(ping)));
            }
        }
    }
    if have_snapshot {
        // Pre-UiFrame pairing messages may precede the handshake
        // UiFrame, in slice-8 order: a HudView when the global
        // style is Modern, a MenuView when the opening menu is
        // Modern, a CraftRequirementsView when the scene starts
        // in Crafting. Accept the sequence (ingest holds each
        // pending, the UiFrame publishes them); a bare UiFrame
        // is the Classic/fork shape.
        // The UiFrame is optional: the sim pairs one with the
        // handshake Snapshot, the real fork sends mode-only
        // frames on change (fp-review fix 1) and a grid frame
        // only with publish on. Wait a short grace for the
        // sim's pairing sequence, ingest anything else that
        // arrives meanwhile (a Delta from a turn taken during
        // the grace), and proceed either way — requiring the
        // UiFrame wedged every fork session at this point for
        // the full 30 s expect deadline, then errored it.
        let ui_deadline = Instant::now() + Duration::from_millis(2500);
        loop {
            let remaining = ui_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                println!("connect: no handshake UiFrame (fork peer) — proceeding");
                break;
            }
            match session.expect_within("UiFrame", remaining) {
                Ok(MessageT::UiFrame(note)) => {
                    // Hand off to the UI lane (it opens the shm
                    // store and publishes) — the world thread
                    // never prepares UI frames, handshake included.
                    session.ingest(&MessageT::UiFrame(note))?;
                    break;
                }
                Ok(other) => {
                    session.ingest(&other)?;
                }
                Err(_) => {
                    println!("connect: no handshake UiFrame (fork peer) — proceeding");
                    break;
                }
            }
        }
    }

    let mut ping_nonce: u64 = 0;
    // When the user ends the session (Q / input close), the
    // client first drains: turn replies to the inputs already
    // sent are still in flight, and a Shutdown that overtakes
    // them would cut the server's flush off mid-write. Drain
    // until the wire has been quiet for 300 ms (5 s cap), then
    // shut down.
    let mut draining_since: Option<Instant> = None;
    let mut last_msg_at = Instant::now();
    loop {
        // Socket first: ingest everything that has arrived.
        while let Some(msg) = session.poll_message(Duration::from_millis(2))? {
            last_msg_at = Instant::now();
            session.ingest(&msg)?;
        }
        if let Some(since) = draining_since {
            let quiet_since = last_msg_at.max(since);
            if quiet_since.elapsed() > Duration::from_millis(400)
                || since.elapsed() > Duration::from_secs(5)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        // Key presses are forwarded by the input lane the
        // moment they arrive; this loop only watches for the
        // lane's end flag (SESSION_END_KEY / source closed).
        if end_flag.load(std::sync::atomic::Ordering::Relaxed) && draining_since.is_none() {
            draining_since = Some(Instant::now());
        }
        // Heartbeat: ping on the protocol's cadence; silence
        // past the timeout means a dead server.
        let now = now_ms(session.start);
        if session.heartbeat.is_timed_out(now) {
            return Err(format!(
                "server silent for over {} ms — treating the session as dead",
                3000
            ));
        }
        if session.heartbeat.should_ping(now) {
            ping_nonce += 1;
            let mut ping = PingT::default();
            ping.nonce = ping_nonce;
            ping.sent_ms = now;
            session.send(&MessageT::Ping(Box::new(ping)))?;
            session.heartbeat.note_ping_sent(now);
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    // The end-of-session capture: the wire has drained, so the
    // live world is the final state — capture it before
    // Shutdown, from the same live state the windowed app
    // would be showing.
    if let Some(caps) = &session.captures {
        // F1: a session that ended pre-world has no world to
        // capture; skip rather than record a fixture outcome.
        if let Some(end) = caps.end.clone().filter(|_| session.stats.snapshots > 0) {
            let caps = caps.clone();
            session.capture_live(&end, &caps);
        }
    }

    // Clean shutdown: tell the server, give its final messages
    // a moment, and report the session.
    let mut shutdown = ShutdownT::default();
    shutdown.reason = Some("engine --connect session ended".to_string());
    session.send(&MessageT::Shutdown(Box::new(shutdown)))?;
    // Lane teardown: stop the input lane and join both lanes
    // so their final publishes are in before the report.
    // (The UI lane exits when the session's sender drops,
    // just below.)
    stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = input_lane.join();
    session.stats.inputs_sent = inputs_sent_counter.load(std::sync::atomic::Ordering::Relaxed);
    session.ui_tx = None;
    let _ = ui_lane.join();
    // F0 E4: never hold a stale seated menu/HUD/grid
    // across disconnect — clear the published UI slots
    // now that both lanes are joined (no late publish
    // can re-seat them). The wire-scene share is left
    // alone: the last world stays up, only the UI the
    // dead peer owned comes down.
    session.menu_pairing.clear_shares();
    if let Some(share) = &config.ui_share {
        *share.lock().expect("ui share lock") = None;
    }
    if let Some(share) = &config.ui_mode_share {
        *share.lock().expect("ui mode share lock") = None;
    }
    println!(
        "connect: session ended — {} snapshots, {} deltas, {} light updates, {} env updates, \
         {} effects, {} ui frames, {} hud views, {} menu views, {} video requests, {} ui style requests, {} pongs, {} inputs sent; player at {:?}",
        session.stats.snapshots,
        session.stats.deltas,
        session.stats.light_updates,
        session.stats.env_updates,
        session.stats.effects,
        session.stats.ui_frames,
        session.stats.hud_views,
        session.stats.menu_views,
        session.stats.video_requests,
        session.stats.ui_style_requests,
        session.stats.pongs,
        session.stats.inputs_sent,
        session.player_pos
    );
    Ok(ConnectReport {
        player_pos: session.player_pos,
        snapshots: session.stats.snapshots,
        deltas: session.stats.deltas,
        inputs_sent: session.stats.inputs_sent,
        captures: std::mem::take(&mut session.capture_outcomes),
        live: std::mem::take(&mut session.live),
    })
}

/// Spawn a session on its own thread (the windowed app's
/// shape: the session owns the socket; the app owns the key
/// channel's sender and polls the shared wire scene).
pub fn spawn_connect(
    socket_path: &Path,
    config: ConnectConfig,
) -> std::thread::JoinHandle<Result<ConnectReport, String>> {
    let path = socket_path.to_path_buf();
    std::thread::spawn(move || run_connect_with(&path, config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_ack_capabilities_gate_on_ui_publish() {
        // Toggle off (the default): no grid-publish
        // capability — publish stays off until F14 —
        // but mode signalling is always advertised
        // (fp-review fix 1), over the sample's shm tag.
        let caps = hello_ack(false).capabilities.expect("capabilities");
        assert!(caps.iter().any(|c| c == "ui-shm-v1"), "{caps:?}");
        assert!(caps.iter().any(|c| c == "ui-mode-v1"), "{caps:?}");
        assert!(!caps.iter().any(|c| c == "ui-publish-v1"), "{caps:?}");
        // Toggle on: the publish capability is added.
        let caps = hello_ack(true).capabilities.expect("capabilities");
        assert!(caps.iter().any(|c| c == "ui-shm-v1"), "{caps:?}");
        assert!(caps.iter().any(|c| c == "ui-mode-v1"), "{caps:?}");
        assert!(caps.iter().any(|c| c == "ui-publish-v1"), "{caps:?}");
    }

    fn test_session(
        menu_share: SharedMenuView,
        hud_share: SharedHudView,
        ui_mode_share: SharedUiMode,
    ) -> Session {
        let (stream, _peer) = UnixStream::pair().expect("socket pair");
        // Leak the peer end: the session under test only
        // ingests, and a dropped peer would make any
        // incidental send fail.
        std::mem::forget(_peer);
        Session {
            stream,
            dec: FrameDecoder::new(),
            seqs: SeqTracker::new(),
            heartbeat: HeartbeatTracker::new(0),
            start: Instant::now(),
            defs: None,
            player_pos: None,
            stats: Stats::default(),
            live: LiveWorld::new(),
            share: None,
            transient_share: None,
            ui_tx: None,
            ui_mode_share: Some(ui_mode_share),
            menu_pairing: MenuViewPairing::new(Some(menu_share), Some(hud_share)),
            send_lock: Arc::new(Mutex::new(())),
            captures: None,
            capture_outcomes: Vec::new(),
            first_capture_done: false,
            resync_pending: false,
            video_requests: None,
            ui_style_requests: None,
        }
    }

    fn mode_only_frame(mode: proto::UiMode) -> MessageT {
        // The fork's exact mode-only shape
        // (frame_ui_mode_only): zero geometry/seq.
        let mut note = proto::UiFrameT::default();
        note.width = 0;
        note.height = 0;
        note.stride = 0;
        note.seq = 0;
        note.mode = mode;
        MessageT::UiFrame(Box::new(note))
    }

    #[test]
    fn mode_only_frame_signals_mode_without_clearing_pairing() {
        // fp-review fix 1: a fork mode-only frame (grid
        // publish off) must publish the mode AND leave
        // seated MenuView/HudView slots standing — it
        // pairs with nothing.
        let menu_share: SharedMenuView = Arc::new(Mutex::new(None));
        let hud_share: SharedHudView = Arc::new(Mutex::new(None));
        let mode_share: SharedUiMode = Arc::new(Mutex::new(None));
        let mut session = test_session(
            menu_share.clone(),
            hud_share.clone(),
            mode_share.clone(),
        );
        // Seat a paired menu+HUD first (grid frame).
        session
            .ingest(&MessageT::MenuView(Box::default()))
            .expect("menu ingest");
        session
            .ingest(&MessageT::HudView(Box::default()))
            .expect("hud ingest");
        let mut grid = proto::UiFrameT::default();
        grid.width = 640;
        grid.height = 360;
        grid.mode = proto::UiMode::UiInput;
        session
            .ingest(&MessageT::UiFrame(Box::new(grid)))
            .expect("grid ingest");
        assert!(menu_share.lock().unwrap().is_some());
        assert!(hud_share.lock().unwrap().is_some());
        assert_eq!(*mode_share.lock().unwrap(), Some(proto::UiMode::UiInput));
        // Mode-only MapInput: mode flips, seats stand.
        session
            .ingest(&mode_only_frame(proto::UiMode::MapInput))
            .expect("mode-only ingest");
        assert_eq!(*mode_share.lock().unwrap(), Some(proto::UiMode::MapInput));
        assert!(
            menu_share.lock().unwrap().is_some(),
            "mode-only frame cleared the seated menu"
        );
        assert!(
            hud_share.lock().unwrap().is_some(),
            "mode-only frame cleared the seated HUD"
        );
        // And back to UiInput the same way.
        session
            .ingest(&mode_only_frame(proto::UiMode::UiInput))
            .expect("mode-only ingest");
        assert_eq!(*mode_share.lock().unwrap(), Some(proto::UiMode::UiInput));
    }

    #[test]
    fn grid_frame_mode_lands_even_with_no_ui_lane() {
        // The shm-drop hole: with no UI lane (store
        // unopenable / prepare failing downstream), a
        // grid frame's mode still publishes — extraction
        // is on the world thread, before the lane.
        let menu_share: SharedMenuView = Arc::new(Mutex::new(None));
        let hud_share: SharedHudView = Arc::new(Mutex::new(None));
        let mode_share: SharedUiMode = Arc::new(Mutex::new(None));
        let mut session = test_session(menu_share, hud_share, mode_share.clone());
        assert!(session.ui_tx.is_none());
        let mut grid = proto::UiFrameT::default();
        grid.width = 800;
        grid.height = 600;
        grid.mode = proto::UiMode::UiInput;
        assert!(!ui_frame_is_mode_only(&grid));
        session
            .ingest(&MessageT::UiFrame(Box::new(grid)))
            .expect("grid ingest");
        assert_eq!(*mode_share.lock().unwrap(), Some(proto::UiMode::UiInput));
    }

    #[test]
    fn pairing_clear_shares_drops_seated_menu_and_hud() {
        // F0 E4: a paired MenuView/HudView seats both
        // slots; clear_shares (session end) empties
        // both and drops anything still pending.
        let menu_share: SharedMenuView = Arc::new(Mutex::new(None));
        let hud_share: SharedHudView = Arc::new(Mutex::new(None));
        let mut pairing =
            MenuViewPairing::new(Some(menu_share.clone()), Some(hud_share.clone()));
        pairing.ingest_menu(proto::MenuViewT::default());
        pairing.ingest_hud(proto::HudViewT::default());
        pairing.ingest_frame();
        assert!(menu_share.lock().unwrap().is_some());
        assert!(hud_share.lock().unwrap().is_some());
        pairing.ingest_menu(proto::MenuViewT::default());
        pairing.clear_shares();
        assert!(menu_share.lock().unwrap().is_none());
        assert!(hud_share.lock().unwrap().is_none());
        // The pending payload went with it: a late frame
        // cannot re-seat the dead peer's menu.
        pairing.ingest_frame();
        assert!(menu_share.lock().unwrap().is_none());
    }

    #[test]
    fn pairing_replaces_or_clears_launch_shell() {
        // F1 E3: the launch shell sits in the share before any
        // peer publish. A paired real MenuView replaces it; a
        // bare UiFrame (Classic grid fallback) clears it.
        let shell = crate::blitz_menu::main_menu_shell_view();
        let menu_share: SharedMenuView = Arc::new(Mutex::new(Some(shell)));
        let mut pairing = MenuViewPairing::new(Some(menu_share.clone()), None);
        let mut real = proto::MenuViewT::default();
        real.menu_id = Some("main-menu".to_string());
        real.list_note = Some("real".to_string());
        pairing.ingest_menu(real);
        pairing.ingest_frame();
        let seated = menu_share.lock().unwrap().clone().expect("seated");
        assert_eq!(seated.list_note.as_deref(), Some("real"));
        pairing.ingest_frame();
        assert!(menu_share.lock().unwrap().is_none(), "bare frame clears");
    }
}
