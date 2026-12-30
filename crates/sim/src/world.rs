//! World state + Snapshot builder (slices S1-S5).
//!
//! The `World` holds tile state per submap block in *registry*
//! wire ids (per-kind, from [`crate::defs::DefRegistry`]), the
//! entity/vehicle lists, and a dirty-submap set — the shape the
//! S2 turn loop needs: mutate world -> mark submap dirty -> diff
//! -> Delta.
//!
//! S3 state: a game clock (calendar turn, 1 s/turn — see
//! [`crate::environment`]), the current weather preset, the
//! scene's weather script and light sources, a visibility cache
//! (per-block lit/seen/frac/tint/outside, recomputed by
//! [`crate::visibility`] after any world/player/time change),
//! and the tile memory (terrain/furniture of every tile ever
//! visible, exported as MEMORIZED memory blocks once a tile
//! leaves visibility — the fork exporter's shape).
//!
//! The S1 placeholder rules are gone: lit/seen are no longer a
//! z-level rule, `outside` is always computed and always
//! emitted (the scene `emit_outside` key is vestigial — the real
//! exporter always writes the array), and the Snapshot's
//! environment is the computed EnvironmentUpdate, not
//! `sample_environment()`.
//!
//! `displayed_field` follows the sample rule (§3.2): fire is
//! displayed over other fields; otherwise the highest intensity
//! wins; ties keep the first entry.
//!
//! S5 state: sim HP per entity behind the wire `hp_frac`, a
//! seeded xorshift RNG, per-field age/fuel bookkeeping
//! (parallel to the wire field list, never sent), a burned-out
//! tile set, and the turn's pending Effects — the creature /
//! field machinery itself lives in [`crate::rules`].
//!
//! S6 state: vehicles live in a sim-side store
//! ([`VehicleState`]: origin + continuous `face_deg` + parts
//! keyed by mount) — the wire `VehicleT` is *derived* from it,
//! with each part's absolute position recomputed by the
//! ported `precalc_mounts`/`coord_translate` math
//! ([`vehicle_precalc`]). Damage / removal / translation /
//! rotation mutate the store through the `World` vehicle
//! APIs; the flush differ diffs the derived wire form against
//! the last-sent baseline exactly like entities.
//!
//! S9 state (driving, T13): the store also carries the
//! motion state upstream keeps on `vehicle` — `velocity` /
//! `cruise_velocity` (vmiph ints), `turn_dir` (here
//! `turn_dir_deg`, the steering direction the hull follows
//! only on displacement), `engine_on`, and the fractional
//! per-second displacement carry (`of_turn_carry`). None of
//! it is on the wire: upstream's exporter likewise sends only
//! parts + face. The World additionally tracks which vehicle
//! the player has boarded (`player_vehicle`, upstream's
//! `avatar::in_vehicle` + the mounted vehicle) and which
//! they control (`controlling_vehicle`, upstream's
//! `vehicle::player_in_control`, vehicle.cpp:279). The rules
//! themselves (boarding, '^' control, pldrive, per-second
//! motion) live in [`crate::rules`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use proto::{
    DeltaT, DisplayedFieldT, EffectEventT, EffectsT, EntityT, EnvironmentUpdateT, Facing,
    FieldOnTileT, LightUpdateT, LitLevel, MessageT, MsgCategory, MsgSegKind, PickResultT,
    SnapshotT, SubmapBlockT, TileChangeT, UiFrameT, Vec3iT, VehiclePartStateT, VehicleT,
};
use ui_share::store::UiShmStore;

use crate::defs::{DefRegistry, Kind};
use crate::environment::{self, WeatherState};
use crate::rules::PendingAction;
use crate::scenes::{LightSpec, Scene, WeatherStep, SUBMAP};
use crate::ui::{
    CellGrid, LogSegment, LookLine, MsgClass, Ui, UiDescTabs, UiMessage, UiState, UiView,
    DEFAULT_UI_SIZE,
};
use crate::visibility::{self, BlockVis};

pub const TILES: usize = SUBMAP * SUBMAP;

/// An item def's LIGHT_n level (flashlight_on = 300), if it
/// carries one — the held-light emission marker.
pub fn item_light_level(reg: &DefRegistry, item: u32) -> Option<f32> {
    let d = reg.def_by_id(Kind::Item, item)?;
    let info = d.item.as_ref()?;
    info.flags.iter().find_map(|f| {
        f.strip_prefix("LIGHT_")
            .and_then(|n| n.parse::<f32>().ok())
    })
}

#[derive(Debug, Clone, Default)]
pub struct TileState {
    pub terrain: u32,
    pub furniture: u32,
    pub trap: u32,
    /// (field def id, intensity) in wire order.
    pub fields: Vec<(u32, u8)>,
    /// Sim-internal per-field bookkeeping (S5), parallel to
    /// `fields`: (age in turns since the entry appeared or
    /// last changed intensity, fuel turns remaining for fire;
    /// fuel -1 = not yet initialised / not applicable). Never
    /// on the wire — the wire shape is `fields` alone.
    pub field_meta: Vec<(i32, i32)>,
    /// The tile's ground pile (Parity P3, decision D4=A): a
    /// LIST of item stacks — (item def id, unit count) — in
    /// insertion order, mirroring `map::i_at` (map.h:1424).
    /// Identical items merge into one stack; the LAST stack is
    /// the pile's top (the most recently added kind — what
    /// `maptile::get_uppermost_item`, submap.h:439, reports,
    /// and what the wire's `top_item`/`item_count` pair carries
    /// for older consumers).
    pub items: Vec<(u32, u16)>,
    pub graffiti: bool,
}

impl TileState {
    /// The pile's uppermost stack (the LAST stack — the most
    /// recently added kind), or None when the tile holds
    /// nothing.
    pub fn top_stack(&self) -> Option<(u32, u16)> {
        self.items.last().copied()
    }

    /// Add `count` units of `item` to the pile: merges into
    /// the existing stack of that kind when present (CDDA
    /// piles merge identical items), else appends a new stack
    /// — which becomes the pile's top.
    pub fn add_item(&mut self, item: u32, count: u16) {
        if item == 0 || count == 0 {
            return;
        }
        match self.items.iter_mut().find(|(id, _)| *id == item) {
            Some(stack) => stack.1 = stack.1.saturating_add(count),
            None => self.items.push((item, count)),
        }
    }

    /// Remove `count` units of `item` from the pile (at most
    /// what the stack holds); the stack leaves the list when
    /// it empties. Returns the units actually removed.
    pub fn remove_item(&mut self, item: u32, count: u16) -> u16 {
        let Some(i) = self.items.iter().position(|(id, _)| *id == item) else {
            return 0;
        };
        let taken = count.min(self.items[i].1);
        self.items[i].1 -= taken;
        if self.items[i].1 == 0 {
            self.items.remove(i);
        }
        taken
    }

    /// Index of the field entry of type `type_`, if present.
    pub fn field_index(&self, type_: u32) -> Option<usize> {
        self.fields.iter().position(|&(t, _)| t == type_)
    }

    /// Intensity of the field of type `type_`, if present.
    pub fn field_intensity(&self, type_: u32) -> Option<u8> {
        self.field_index(type_).map(|i| self.fields[i].1)
    }

    /// Add a field entry (or refresh an existing one of the
    /// same type: intensity keeps the max, age restarts — the
    /// shape of the game's add_field on an existing entry).
    /// `fuel` < 0 leaves the fuel counter uninitialised (the
    /// field tick initialises fire fuel from the tile).
    pub fn add_field(&mut self, type_: u32, intensity: u8, fuel: i32) {
        match self.field_index(type_) {
            Some(i) => {
                self.fields[i].1 = self.fields[i].1.max(intensity);
                self.field_meta[i].0 = 0;
            }
            None => {
                self.fields.push((type_, intensity));
                self.field_meta.push((0, fuel));
            }
        }
    }

    /// Set an entry's intensity (+ optionally its fuel),
    /// restarting its age. Removing at intensity 0 is the
    /// caller's job (`remove_field_at`).
    pub fn set_field_at(&mut self, i: usize, intensity: u8, fuel: Option<i32>) {
        self.fields[i].1 = intensity;
        self.field_meta[i].0 = 0;
        if let Some(f) = fuel {
            self.field_meta[i].1 = f;
        }
    }

    pub fn remove_field_at(&mut self, i: usize) {
        self.fields.remove(i);
        self.field_meta.remove(i);
    }
}

#[derive(Debug, Clone)]
pub struct BlockState {
    pub origin: Vec3iT,
    pub tiles: Vec<TileState>,
}

/// Vehicle part flag bit: the part is open (vehicle door /
/// trunk). The fork adapter's bits (`part.open`,
/// voxel_real_adapter.cpp), mirrored by `vehicles::model`.
pub const VPART_FLAG_OPEN: u32 = 1 << 0;
/// Vehicle part flag bit: the part is broken
/// (`vehicle_part::is_broken()`).
pub const VPART_FLAG_BROKEN: u32 = 1 << 1;
/// Vehicle part flag bit: the part is a roof part
/// (`vpart_info` ROOF flag) — roof parts stamp on the top
/// block of their tile, body parts below.
pub const VPART_FLAG_ROOF: u32 = 1 << 2;

/// One vehicle part in the sim store (S6): identity is
/// (vpart def, mount) — the mount is the part's fixed slot in
/// the vehicle frame and never changes as the vehicle moves
/// or turns (the engine's `PartKey` notion). The wire
/// absolute position is derived, never stored.
///
/// Vehicle editing slice 1 (D5=A): real HP against the
/// def's imported `durability`; the wire `hp_frac` is
/// derived (`veh_edit::hp_frac_from_hp`, nearest rounding),
/// so the wire meaning is unchanged. Contents and label
/// are sim-internal (no `VehicleT` slot — slice 5's
/// payload problem, declared).
#[derive(Debug, Clone, PartialEq)]
pub struct VehiclePartState {
    /// VehiclePart wire id (per-kind, registry).
    pub vpart: u32,
    /// Mount in the vehicle frame: x forward, y across,
    /// z up — CDDA's vehicle JSON part locations.
    pub mount: [i32; 3],
    /// Real hit points, 0..=durability. 0 = broken.
    pub hp: i32,
    /// Full HP from the def at load (fallback 255 when the
    /// def carries no durability — `veh_edit::durability_of`).
    pub durability: i32,
    pub flags: u32,
    /// Bounded contents (fuel/cargo/ammo), empty by default.
    pub contents: crate::veh_edit::PartContents,
    /// Player label (upstream relabel `a`), when set.
    pub label: Option<String>,
    /// Cosmetic variant id (upstream vehicle_part.variant,
    /// shape verb `p`); "" is a real variant id on parts
    /// whose JSON variant has no id. Default at install /
    /// scene load is the def's variant_default.
    pub variant: String,
}

impl VehiclePartState {
    /// The derived wire fraction (see struct docs).
    pub fn hp_frac(&self) -> u8 {
        crate::veh_edit::hp_frac_from_hp(self.hp, self.durability)
    }
    pub fn is_broken(&self) -> bool {
        self.hp <= 0
    }
}

/// One vehicle in the sim store (S6). The wire form
/// ([`VehicleT`]) is derived by [`VehicleState::to_wire`]:
/// every part's absolute position is
/// `origin + vehicle_precalc(face_deg, mount)` — the game's
/// own arrangement, where `vehicle::bub_part_pos` is the
/// vehicle position plus the mount pre-rotated by
/// `precalc_mounts` (0.I-1 src/vehicle.cpp:3757-3765).
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleState {
    pub id: u64,
    pub name: String,
    /// The pivot tile: where mount (0, 0, 0) sits. Upstream's
    /// `precalc_mounts` runs with pivot (0,0) for a placed
    /// vehicle (vehicle.cpp:2185), so the origin is the
    /// vehicle's position and the precalc is mount-relative.
    pub origin: [i32; 3],
    /// Continuous facing in degrees, stored and sent as the
    /// exact f32 — never quantised (§2.4).
    pub face_deg: f32,
    pub parts: Vec<VehiclePartState>,
    /// Current speed in vmiph (S9; upstream `vehicle::
    /// velocity`). Sim-internal — never on the wire.
    pub velocity: i32,
    /// The cruise target in vmiph (S9; upstream `vehicle::
    /// cruise_velocity`): pldrive's throttle steps move this,
    /// and `velocity` chases it while the vehicle is driven.
    pub cruise_velocity: i32,
    /// Steering direction in degrees (S9; upstream `vehicle::
    /// turn_dir`): pldrive steering rotates THIS; `face_deg`
    /// follows only when the vehicle actually displaces.
    pub turn_dir_deg: f32,
    /// Engine running (S9; upstream `vehicle::engine_on`).
    pub engine_on: bool,
    /// Vehicle lights on (live emitters): every light-class
    /// part (CONE_LIGHT / WIDE_CONE_LIGHT / CIRCLE_LIGHT /
    /// HALF_CIRCLE_LIGHT / DOME_LIGHT / AISLE_LIGHT /
    /// ATOMIC_LIGHT) that is unbroken declares an emitter.
    /// Upstream toggles per class from the electronics menu
    /// (vehicle_use.cpp add_toggle); the sim's bounded state
    /// is one switch for all classes (declared simplification).
    pub lights_on: bool,
    /// Fractional displacement carry (S9; upstream's
    /// `of_turn_carry` in `vehicle::move`): the part of a
    /// second's travel budget not yet spent on whole tiles.
    pub of_turn_carry: f32,
}

impl VehicleState {
    /// The part's absolute tile position at the vehicle's
    /// current origin/facing.
    pub fn part_abs(&self, part: &VehiclePartState) -> [i32; 3] {
        let rel = vehicle_precalc(self.face_deg, part.mount);
        [
            self.origin[0] + rel[0],
            self.origin[1] + rel[1],
            self.origin[2] + rel[2],
        ]
    }

    /// Derive the wire form: parts in store order, absolute
    /// positions recomputed, `face_deg` verbatim.
    pub fn to_wire(&self) -> VehicleT {
        let parts: Vec<VehiclePartStateT> = self
            .parts
            .iter()
            .map(|p| {
                let abs = self.part_abs(p);
                let mut w = VehiclePartStateT::default();
                w.vpart = p.vpart;
                w.abs_pos = Some(v3(abs[0], abs[1], abs[2]));
                w.mount = Some(v3(p.mount[0], p.mount[1], p.mount[2]));
                w.hp_frac = p.hp_frac();
                w.flags = p.flags;
                w.variant = Some(p.variant.clone());
                w
            })
            .collect();
        let mut v = VehicleT::default();
        v.id = self.id;
        v.name = if self.name.is_empty() {
            None
        } else {
            Some(self.name.clone())
        };
        v.face_deg = self.face_deg;
        v.parts = if parts.is_empty() { None } else { Some(parts) };
        v
    }
}

/// The mount rotation at the heart of the vehicle store: a
/// faithful port of 0.I-1's `vehicle::coord_translate`
/// (src/vehicle.cpp:3598-3616) over a `tileray`
/// (src/tileray.cpp) — the exact math `precalc_mounts`
/// (vehicle.cpp:3643-3663) applies to every mount with pivot
/// (0, 0). Given the facing and a mount, returns the mount's
/// tile offset from the vehicle origin:
///
/// - the tileray's direction delta is `(100·cos θ, 100·sin θ)`
///   truncated to ints (tileray::init from an angle);
/// - `advance(mount.x)` walks the ray Bresenham-style: along
///   the major axis one tile per step, the minor axis
///   accumulating `leftover` until it crosses the major delta;
/// - the across component `mount.y` enters through the
///   orthogonal offset, which lands entirely on the minor
///   axis (ortho_dx when mostly vertical, ortho_dy when
///   mostly horizontal), signed by quadrant
///   (sx = [1,-1,-1,1], sy = [1,1,-1,-1]).
///
/// Consequences the gates pin: face 0 is the identity; face
/// 90 maps (x, y) -> (-y, x) exactly; intermediate angles
/// quantise the way the game's own ray does (at 23 degrees
/// this scene car's mounts — all within one tile of the
/// pivot — map to themselves).
pub fn vehicle_precalc(face_deg: f32, mount: [i32; 3]) -> [i32; 3] {
    // tileray::init(angle): normalise to [0, 360), delta =
    // (cos, sin) * 100 truncated toward zero (vec2d->point).
    let dir = face_deg.rem_euclid(360.0);
    let rad = dir.to_radians();
    let delta = [
        (rad.cos() * 100.0) as i32,
        (rad.sin() * 100.0) as i32,
    ];
    let abs_d = [delta[0].abs(), delta[1].abs()];
    let quadrant = ((dir / 90.0).floor() as usize) % 4;
    const SX: [i32; 4] = [1, -1, -1, 1];
    const SY: [i32; 4] = [1, 1, -1, -1];
    let mostly_vertical = abs_d[0] <= abs_d[1];

    // tileray::advance(num) from a cleared state.
    let advance = |num: i32| -> [i32; 2] {
        if num == 0 {
            return [0, 0];
        }
        let anum = num.abs();
        let mut last = [0i32; 2];
        let mut leftover = 0i32;
        if abs_d[0] != 0 && abs_d[1] != 0 {
            for _ in 0..anum {
                if mostly_vertical {
                    leftover += abs_d[0];
                    if leftover >= abs_d[1] {
                        last[0] += 1;
                        leftover -= abs_d[1];
                    }
                } else {
                    leftover += abs_d[1];
                    if leftover >= abs_d[0] {
                        last[1] += 1;
                        leftover -= abs_d[0];
                    }
                }
            }
        }
        if mostly_vertical {
            last[1] = anum;
        } else {
            last[0] = anum;
        }
        last[0] *= SX[quadrant];
        last[1] *= SY[quadrant];
        if num < 0 {
            last = [-last[0], -last[1]];
        }
        last
    };

    // coord_translate: q = advance(p.x - pivot.x) + ortho(p.y
    // - pivot.y), pivot (0,0); z passes through untouched.
    let fwd = advance(mount[0]);
    let od = mount[1];
    let ortho = if mostly_vertical {
        [od * -SY[quadrant], 0]
    } else {
        [0, od * SX[quadrant]]
    };
    [fwd[0] + ortho[0], fwd[1] + ortho[1], mount[2]]
}

/// One message-log record (Lane P6): CDDA's `game_message`
/// shape — the bare text, the game turn it was logged at
/// (calendar turns, 1 s each), its class, and the repeat
/// count from CDDA's coalescing (a repeat of the last
/// message within 3 turns bumps the count instead of
/// appending). Plain-text consumers (the sidebar tail,
/// gates) read `text` / `with_count()`; the timestamp is
/// rendered by the log dialog from `turn`.
#[derive(Debug, Clone)]
pub struct LogMessage {
    pub turn: i64,
    pub class: MsgClass,
    pub text: String,
    pub count: u32,
    /// HUD redesign (mockup 03): the structured form —
    /// category, COMBAT-tab membership, and coloured
    /// segments concatenating to `text`. Plain `log()`
    /// lines are System/Plain; combat and item call
    /// sites log structured entries via `log_entry`.
    pub category: MsgCategory,
    pub combat: bool,
    pub segments: Vec<LogSegment>,
}

impl LogMessage {
    /// The displayed text: bare text plus CDDA's repeat
    /// suffix when count > 1 (`get_with_count`: "%s x %d").
    pub fn with_count(&self) -> String {
        if self.count <= 1 {
            self.text.clone()
        } else {
            format!("{} x {}", self.text, self.count)
        }
    }
}

#[derive(Debug)]
/// The shared repair evaluation (slice 2b): component
/// need/have, material difficulty, and CDDA's chances.
struct RepairEval {
    component_id: u32,
    component_name: String,
    have: i64,
    need: i64,
    difficulty: i32,
    success: f32,
    damage_chance: f32,
    skill_id: String,
    skill_level: i32,
}

pub struct World {
    pub name: String,
    /// Authored place name for the sidebar header (Lane
    /// P2): the scene's `place` key, if it declared one.
    pub place_name: Option<String>,
    pub blocks: Vec<BlockState>,
    /// (origin x, y, z) of submaps changed since the last send.
    dirty: HashSet<(i32, i32, i32)>,
    pub entities: Vec<EntityT>,
    /// The vehicle store (S6): mutated through the World
    /// vehicle APIs; the wire form is derived per snapshot /
    /// diff (`vehicles_wire`).
    pub vehicles: Vec<VehicleState>,
    pub player_pos: Option<[i32; 3]>,
    pub view_origin: Vec3iT,
    pub view_radius: u32,
    pub environment: bool,
    /// Game clock: calendar turns since turn_zero (1 s/turn).
    pub game_turn: i64,
    /// The player's move-point balance (movecost time
    /// scaling, Phase 11 follow-up; model in rules.rs module
    /// docs): upstream, a creature's moves replenish by its
    /// speed each calendar second (`moves += get_speed()`,
    /// 0.I-1 src/creature.cpp:388) and 100 points = 1 second
    /// (src/calendar.h:216-222), so the balance carries the
    /// fractional cost of expensive steps across actions.
    /// The balance starts at a full 100 and refills by the
    /// player's derived speed (`player_speed`, Lane P2 —
    /// 100 for the unmodified baseline). Only successful
    /// movement steps spend from it (`spend_move_points`);
    /// every other action leaves it untouched.
    pub move_balance: i32,
    /// Calendar seconds the action currently being flushed
    /// spans: set by `spend_move_points` when a movement
    /// step's cost drives the balance to <= 0 (one refill
    /// per elapsed second), 1 for every other action.
    /// Consumed (and reset to 1) by `flush_turn`, which runs
    /// its per-second processing once per elapsed second.
    turn_seconds: i32,
    /// Current weather preset (resolved numerics).
    pub weather: WeatherState,
    /// Scene weather script, in file order.
    weather_script: Vec<WeatherStep>,
    /// Scene-declared light sources.
    lights: Vec<LightSpec>,
    /// Visibility cache, parallel to `blocks` (S3 recompute).
    vis: Vec<BlockVis>,
    /// Tiles visible at the last recompute.
    visible: HashSet<[i32; 3]>,
    /// Tile memory: pos -> (terrain, furniture) as last seen.
    memory: HashMap<[i32; 3], (u32, u32)>,
    /// Calendar turn at which an EnvironmentUpdate was last
    /// sent (piggybacked or standalone).
    last_env_turn: i64,
    /// Weather changed since the last EnvironmentUpdate send.
    env_dirty: bool,
    /// Entity id of the player spawn (`type = "player"`), if the
    /// scene has one. The player entity is the movement actor.
    pub player_id: Option<u64>,
    /// The vehicle the player has boarded (S9), if any: set
    /// when the player steps onto a BOARDABLE part's tile,
    /// cleared when they step off the vehicle (rules.rs).
    /// Upstream's equivalent is `avatar::in_vehicle` plus the
    /// vehicle at the avatar's mount.
    pub player_vehicle: Option<u64>,
    /// The vehicle the player is driving (S9), if any: set by
    /// the '^' control action from a CONTROLS part at the
    /// player's tile, cleared by '^' again or by stepping off.
    /// Upstream: `vehicle::player_in_control` (vehicle.cpp:279)
    /// reads the avatar's `controlling_vehicle` pointer.
    pub controlling_vehicle: Option<u64>,
    /// Seq of the last message sent (0 = nothing sent yet). Every
    /// Snapshot/Delta send advances it by exactly 1 (proto::sync).
    pub seq: u64,
    /// Current epoch. Starts at 1; a map shift (the player crosses
    /// into a different submap than the one they were in at the
    /// last Snapshot) bumps it and forces a fresh Snapshot.
    pub epoch: u64,
    /// Wire form of the blocks as last sent — the diff baseline,
    /// exactly like the fork exporter diffing dirty submaps
    /// against the client's known state.
    last_blocks: Vec<SubmapBlockT>,
    /// Entities as last sent — the entity-diff baseline.
    last_entities: Vec<EntityT>,
    /// Vehicle wire forms as last sent — the vehicle-diff
    /// baseline (S6).
    last_vehicles: Vec<VehicleT>,
    /// Declared emitters as last sent — the emitter-diff
    /// baseline (live emitters).
    last_emitters: Vec<proto::LightEmitterT>,
    /// Player's last move direction (dx, dy), the flashlight
    /// cone axis. CDDA facing is flip-only on the wire; the
    /// sim tracks the compass step as real state for held
    /// lights. Default east.
    pub player_dir: (i32, i32),
    /// Submap index (x/12, y/12, z) the player was in at the last
    /// Snapshot; `None` until the first Snapshot is sent.
    last_snapshot_player_submap: Option<(i32, i32, i32)>,
    /// A pending Open/Close awaiting its direction key (S2 rules).
    pub pending: Option<PendingAction>,
    /// Item stacks chosen in the DropAdjacent selector
    /// (Lane M1), awaiting the direction prompt's key: the
    /// carried item wire ids to drop, one unit each, when
    /// `pending` is `PendingAction::DropAdjacent`.
    pub pending_drop: Vec<u32>,
    /// Slice 5: turn cost of the pending DropAdjacent
    /// (max chosen quantity; 1 = the one-unit rule).
    pub pending_drop_turns: usize,
    /// The UI state machine + shm store (S4). Owns its store
    /// (in-memory in-process; the server attaches a file store
    /// after the handshake).
    pub ui: Ui,
    /// Items the player carries: (item wire id, count), in
    /// inventory-list order. Seeded from the scene's
    /// `[[carried]]` tables; pickup/drop (S6) will mutate it.
    carried: Vec<(u32, u16)>,
    /// The wielded stack (Lane M2b): a DESIGNATION over
    /// `carried`, not separate storage — the item wire id of
    /// the carried stack in the player's hands, or None for
    /// empty hands. Designations are by stack identity (the
    /// carried list holds at most one stack per item id), so
    /// P2's weight/capacity accounting — which sums `carried`
    /// — keeps counting the wielded item, as CDDA's does.
    /// The designation lives exactly as long as its stack
    /// stays in `carried`: dropping / consuming / throwing
    /// the stack's LAST unit unwields (see
    /// `prune_designations`, called after every carried
    /// mutation in rules.rs); a partial drop leaves the
    /// designation on the remaining units.
    wielded: Option<u32>,
    /// Slice 6 (TAR-07): selected ammo stack (item id)
    /// for the wielded gun — `o` in targeting cycles the
    /// compatible carried stacks; fire consumes this
    /// stack first. None = first compatible (pre-slice-6
    /// behaviour). Session state, like the designations.
    pub selected_ammo: Option<u32>,
    /// Slice 6 (TAR-07): firing mode — false = Single
    /// (one round), true = Burst (up to 3 rounds, each
    /// applying the fire rule's hit). Gun defs carry NO
    /// firing-mode data (named data gap), so every gun
    /// offers both modes; `s`/`F` in targeting toggles.
    pub fire_burst: bool,
    /// Aim session state (Classic-menus slice 9,
    /// aim.rs): recoil/dispersion, aim turns, tracked
    /// creature, snap-to-target / shift-view toggles.
    pub aim: crate::aim::AimState,
    /// The worn set (Lane M2b): item wire ids of carried
    /// stacks currently worn. Same designation model as
    /// `wielded` — a worn stack is still carried (its weight
    /// still counts), and the designation prunes when the
    /// stack leaves `carried` entirely.
    worn: Vec<u32>,
    /// Sort-armor bounded state (Classic-menus slice 6),
    /// keyed by item wire id like `item_damage`:
    /// TOGGLE_CLOTH hidden set, CHANGE_SIDE flipped set
    /// (sided pieces only — see `execute_sort_armor_action`),
    /// and ASSIGN_INVLETS letters. Retained keyed by kind
    /// when a piece is removed (the item_damage shape).
    worn_hidden: HashSet<u32>,
    worn_side_flipped: HashSet<u32>,
    item_invlets: HashMap<u32, char>,
    /// Item condition (Classic-menus slice 2b): raw CDDA
    /// damage (0..=4000, itype.h `damage_max_`) per carried
    /// stack, keyed by item wire id — the same designation
    /// identity as `wielded`/`worn`, because the carried
    /// list holds at most one stack per kind. DECLARED
    /// bounded model: condition is per-STACK, not
    /// per-instance (CDDA's is per item instance), so a
    /// stack of 3 shares one condition, a fresh unit
    /// joining a damaged stack inherits it, and ground
    /// stacks carry no condition (the entry is retained
    /// keyed by kind, so re-picking the kind up restores
    /// it). Absent = undamaged. Degradation (CDDA's
    /// irreparable floor) and reinforced (negative damage)
    /// are not modelled — repair can reach fully intact.
    item_damage: HashMap<u32, i32>,
    /// Container contents (Classic-menus slice 3, INV-17):
    /// container item wire id -> contents stacks
    /// (item wire id, count), in insertion order.
    /// DECLARED bounded model, the slice-2b per-stack
    /// shape: contents are keyed by container KIND (the
    /// carried list holds at most one stack per kind), so
    /// a stack of 2 backpacks shares one contents pool
    /// whose capacity scales with the stack count, and
    /// contents stay keyed to the kind when the container
    /// is dropped / re-picked (like `item_damage`).
    /// Nesting: a container inside a container keeps its
    /// own contents entry (depth is bounded by the cycle
    /// refusal in `execute_adv_move` — a container can
    /// never enter itself or its own contents subtree).
    /// Pocket assignment inside the container (which
    /// pocket, holster/restriction rules, liquid phase)
    /// is not modelled: the pool checks total CONTAINER
    /// volume + weight capacity and the largest pocket's
    /// `max_item_length`.
    container_contents: HashMap<u32, Vec<(u32, u16)>>,
    /// Manager states (Classic-menus slice 8,
    /// managers.rs): auto-pickup rules (replacing the
    /// slice-3 toggle set — advinv `p` now creates /
    /// removes the exact-name character rule, one state
    /// with the manager), safemode rules + stop state,
    /// auto-notes categories, distraction toggles.
    /// Colors state is Ui-owned global config.
    pub autopickup: crate::managers::AutoPickupState,
    pub safemode: crate::managers::SafemodeState,
    pub autonotes: crate::managers::AutoNotesState,
    pub distractions: crate::managers::DistractionState,
    /// Manager snapshot taken when a manager opens
    /// (CDDA's temp rules): "no" to Save changes reverts
    /// to it. Option toggles are outside the snapshot
    /// (CDDA saves them immediately).
    pub manager_snapshot: Option<ManagerSnapshot>,
    /// The most recent PickResult the engine sent (S4): a pick
    /// is a query answer, recorded for the gates — it never
    /// mutates the world.
    last_pick: Option<PickResultT>,
    /// Message-log records for the gameplay sidebar and
    /// the log dialog (oldest first). Fed by the turn rules
    /// through `log` / `log_class` (Lane P6).
    pub messages: Vec<LogMessage>,
    /// Sim hit points per entity id (S5): the player and every
    /// monster. The wire carries only the derived `hp_frac`
    /// (0-255 of the entity's max, kept in sync by
    /// `sync_hp_frac`); max HP comes from the monster def's
    /// `hp` (the player's is `PLAYER_MAX_HP`).
    pub hp: HashMap<u64, i32>,
    /// Per-body-part HP for the player only (Lane P2):
    /// `[head, torso, l_arm, r_arm, l_leg, r_leg]`, each
    /// 0..=`PLAYER_PART_MAX_HP`. Damage to the player lands
    /// on one part (`HIT_PART_WEIGHTS`); the player's entry
    /// in `hp` is the parts' mean, refreshed by
    /// `refresh_player_aggregate` after every change, so the
    /// wire `hp_frac` keeps its pre-P2 meaning (overall %).
    pub player_parts: [i32; 6],
    /// The player's stat block (Lane P2): scene-set or the
    /// chargen baseline. Feeds the sidebar stat lines and the
    /// derived speed / weight capacity.
    pub player_stats: PlayerStats,
    /// Slice 10 created-character identity: name +
    /// profession/scenario ids. Empty for scene-started
    /// games (their rendering is unchanged).
    pub player_name: String,
    pub player_profession: String,
    pub player_scenario: String,
    /// Slice 10 world state: the created world's options
    /// (None until a world is created / a game starts),
    /// the in-flight worldgen/chargen session, in-memory
    /// character templates (save excluded), and the
    /// MONSTER_SPEED creature-tick cadence accumulator.
    pub world_options: Option<crate::chargen::WorldOptions>,
    pub new_game: Option<crate::chargen::NewGameSession>,
    pub templates: Vec<crate::chargen::CharTemplate>,
    pub monster_speed_pct: i32,
    pub monster_move_credit: i32,
    /// Scene seed (slice 10: the default world seed).
    pub scene_seed: i64,
    /// The player's skill levels (the skill model, Joey
    /// 2026-12-08): skill id -> level, seeded from the
    /// scene's `skills` key at world creation. Absent id =
    /// level 0, the baseline every skill starts at (at
    /// baseline, the 1,192 of 5,629 corpus recipes with no
    /// difficulty are skill-met; the rest gate on their
    /// difficulty). No XP gain or learning yet — named
    /// follow-ups; `set_player_skill` is the fixture /
    /// future-progression write path.
    pub player_skills: HashMap<String, i32>,
    /// Character systems (slice 4, Joey 2026-12-08:
    /// "Anything the sim does not have should be added").
    /// Bounded state models, like the skill model: real
    /// seeded state the Character screen reads; deep
    /// mechanics (mutation progression, bionic activation /
    /// power economy, effect ticking/modifiers, proficiency
    /// learning, metabolism) are named follow-ups.
    pub player_vitals: PlayerVitals,
    pub player_traits: Vec<CharacterEntry>,
    pub player_bionics: Vec<BionicEntry>,
    pub player_effects: Vec<EffectEntry>,
    pub player_proficiencies: Vec<ProficiencyEntry>,
    /// Bionic power pool (current, max).
    pub player_power: (i64, i64),
    /// Next entity id to allocate (runtime spawns, S5). Ids
    /// are never reused: a removed id stays removed, exactly
    /// like the game's creature tracker.
    next_entity_id: u64,
    /// Seeded RNG (xorshift64 — plan §3.1: the fork harness
    /// mock's family). Draws happen in a fixed order (fields
    /// in tile order, then creatures in id order), so seed +
    /// input log determines the whole run.
    pub rng: Rng,
    /// Effects produced since the last flush (S5): combat
    /// HitFlash/Sound from the rules. Drained into an Effects
    /// message by the flush, after the Delta/Snapshot.
    pub effects: Vec<EffectEventT>,
    /// Tiles whose fuel has burned out (S5): a burned tile no
    /// longer feeds a fire and cannot be re-lit by spread —
    /// the sim's stand-in for the game consuming the
    /// terrain/furniture itself (bash chains are S6).
    pub burned: HashSet<[i32; 3]>,
    /// Overmap state (Classic-menus slice 4): notes /
    /// danger marks / destination / explored overrides,
    /// keyed by omt cell. The derived cells themselves
    /// are computed per publish (`overmap_view`), never
    /// stored — the scene tiles are the truth.
    pub overmap: crate::overmap::OvermapState,
    /// Slice 12 debug-mode state (debug.rs).
    pub debug: crate::debug::DebugState,
    /// Slice 12 per-tile radiation (editmap EDIT_RADS):
    /// real stored state, published in the editmap view;
    /// no gameplay effect yet (declared).
    pub radiation: HashMap<[i32; 3], i32>,
    /// Missions (Classic-menus slice 5): bounded mission
    /// records + current objective (missions.rs). Empty
    /// by default; scene `[[missions]]` seeds, the public
    /// `add_mission` API adds at runtime.
    pub missions: crate::missions::MissionState,
    /// Factions (slice 5): the real 0.I-1 faction set,
    /// seeded (factions.rs); opinion is live state.
    pub factions: crate::factions::FactionState,
    /// Diary + scores counters (slice 5, diary.rs):
    /// pages, recorded events, kill/craft/mission
    /// counters. Fed centrally (see `record_diary_event`).
    pub diary: crate::diary::DiaryState,
    /// Diary export directory (slice 5): CDDA writes
    /// "<owner>s_diary.txt" into the world save dir; the
    /// sim has no save dir, so the export target is this
    /// field, defaulting to `./diary_exports` when None
    /// (declared). Gates set it to a temp dir.
    pub diary_export_dir: Option<std::path::PathBuf>,
    /// Zones (Classic-menus slice 7): real zone state
    /// (zones.rs). Empty by default — a fresh survivor
    /// has no zones defined.
    pub zones: crate::zones::ZoneState,
    /// Zones snapshot taken when the manager opens
    /// (CDDA's zmgr-temp save): answering "no" to
    /// "Save changes?" reverts to it.
    pub zones_snapshot: Option<crate::zones::ZoneState>,
    /// NPCs (Classic-menus slice 11, npc.rs): bounded NPC
    /// records keyed by entity id. Empty by default; scene
    /// `[[npc]]` seeds.
    pub npcs: crate::npc::NpcState,
    /// Live dialogue session (slice 11), while Dialogue /
    /// Trade is up.
    pub dialogue: Option<crate::npc::DialogueSession>,
    /// Whether ending the dialogue/trade session costs the
    /// chat turn (game::chat's mod_moves; examine-initiated
    /// talk does not).
    pub dialogue_chat_turn: bool,
    /// "Talk to whom?" candidate entity ids, in order.
    pub chat_select: Vec<u64>,
    /// Examine-NPC menu target entity id.
    pub npc_menu_target: Option<u64>,
    /// Trade partner entity id, while Trade is up.
    pub trade_npc: Option<u64>,
}

/// The avatar's max HP (S5 sim constant). CDDA tracks HP per
/// body part; the wire collapses it to one hp_frac. Since
/// Lane P2 the sim tracks the six parts for real (below) and
/// this pool is their mean — still 100, the game's nominal
/// per-part scale — so 1 HP of damage is ~2.5 frac points.
pub const PLAYER_MAX_HP: i32 = 100;

/// Body-part indices (Lane P2, parity map S1 / decision
/// D1=A): CDDA's six-part set, in `panels.cpp` reading order
/// pairs — the sidebar draws (HEAD, TORSO) centre column with
/// arms and legs flanking; the index order here is the HP
/// bar grid's: head, torso, left arm, right arm, left leg,
/// right leg.
pub const BP_HEAD: usize = 0;
pub const BP_TORSO: usize = 1;
pub const BP_L_ARM: usize = 2;
pub const BP_R_ARM: usize = 3;
pub const BP_L_LEG: usize = 4;
pub const BP_R_LEG: usize = 5;
/// Sidebar labels per part, indexed as above.
pub const BODY_PART_NAMES: [&str; 6] = ["HEAD", "TORSO", "L ARM", "R ARM", "L LEG", "R LEG"];
/// Per-part max HP: CDDA's nominal part scale (the same 100
/// the single pool used pre-P2).
pub const PLAYER_PART_MAX_HP: i32 = 100;
/// Hit-location weights for damage dealt TO the player
/// (Lane P2): the sim's distribution table, drawn from the
/// seeded RNG per hit — torso takes the bulk, head is rare,
/// limbs split the rest (weights sum to 100). Documented
/// sim rule, not a transcription: upstream picks the part
/// inside `Creature::deal_damage` from the attack's own
/// distribution, which the sim's flat damage numbers don't
/// carry; a fixed table keeps one draw per hit so the RNG
/// stream stays deterministic per input log.
pub const HIT_PART_WEIGHTS: [i32; 6] = [10, 40, 10, 10, 15, 15];

/// The player's stat block (Lane P2, parity map S2 /
/// decision D1=A): real sim state, scene-settable via the
/// `stats` key, defaulting to CDDA's chargen baseline
/// (8/8/8/8 — the unmodified avatar every sim constant so
/// far has assumed: speed 100, move balance 100).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerStats {
    pub strength: i32,
    pub dexterity: i32,
    pub intelligence: i32,
    pub perception: i32,
}

impl Default for PlayerStats {
    fn default() -> Self {
        PlayerStats {
            strength: 8,
            dexterity: 8,
            intelligence: 8,
            perception: 8,
        }
    }
}

/// Player vitals (slice 4): the header/sidebar facts
/// CDDA shows. Defaults are a fresh, unhurt survivor;
/// no metabolism/ticking simulation yet (follow-up).
/// Manager save-changes snapshot (slice 8): the
/// revertible part of the open manager's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagerSnapshot {
    AutoPickup {
        global: Vec<crate::managers::AutoPickupRule>,
        character: Vec<crate::managers::AutoPickupRule>,
    },
    Safemode {
        global: Vec<crate::managers::SafemodeRule>,
        character: Vec<crate::managers::SafemodeRule>,
    },
    AutoNotes {
        character_enabled: std::collections::HashSet<&'static str>,
        global_disabled: std::collections::HashSet<&'static str>,
        character_custom:
            std::collections::HashMap<&'static str, (String, String)>,
        global_custom:
            std::collections::HashMap<&'static str, (String, String)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerVitals {
    pub focus: i64,
    pub mood: i64,
    pub weariness: i64,
    pub pain: i64,
    pub thirst: i64,
    pub hunger: i64,
    pub rest: i64,
    pub stamina_percent: i64,
    pub safe_mode: bool,
}
impl Default for PlayerVitals {
    fn default() -> Self {
        PlayerVitals { focus: 100, mood: 0, weariness: 0, pain: 0, thirst: 0, hunger: 0, rest: 0, stamina_percent: 100, safe_mode: true }
    }
}
impl PlayerVitals {
    pub fn set(&mut self, key: &str, value: i64) {
        match key {
            "focus" => self.focus = value,
            "mood" | "morale" => self.mood = value,
            "weariness" => self.weariness = value,
            "pain" => self.pain = value,
            "thirst" => self.thirst = value,
            "hunger" => self.hunger = value,
            "rest" => self.rest = value,
            "stamina" | "stamina_percent" => self.stamina_percent = value,
            "safe_mode" => self.safe_mode = value != 0,
            _ => {}
        }
    }
}

/// One trait/mutation entry. CDDA traits ARE mutation
/// defs (slice 6 import); name/description resolve from
/// the def table at view time, so `name` here is only
/// the pre-import fallback (the id). `powered` is the
/// activatable-mutation on state, `invlet` its MUTATIONS
/// screen letter, `show_sprite` the TOGGLE_SPRITE state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub powered: bool,
    pub invlet: char,
    pub show_sprite: bool,
}
impl CharacterEntry {
    pub fn from_id(id: &str) -> Self {
        CharacterEntry {
            id: id.to_string(),
            name: id.to_string(),
            description: String::new(),
            powered: false,
            invlet: '\0',
            show_sprite: true,
        }
    }
}
/// One installed bionic (slice 6): `activated` is the
/// powered state, `invlet` its BIONICS screen letter,
/// `show_sprite`/`safe_fuel`/`auto_start` the bounded
/// toggle states (TOGGLE_SPRITE / TOGGLE_SAFE_FUEL /
/// TOGGLE_AUTO_START). Name/description resolve from
/// the def table at view time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BionicEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub activated: bool,
    pub invlet: char,
    pub show_sprite: bool,
    pub safe_fuel: bool,
    pub auto_start: bool,
}
impl BionicEntry {
    pub fn from_id(id: &str) -> Self {
        BionicEntry {
            id: id.to_string(),
            name: id.to_string(),
            description: String::new(),
            activated: false,
            invlet: '\0',
            show_sprite: true,
            safe_fuel: false,
            auto_start: false,
        }
    }
}

/// CDDA's invlet alphabet for bionics/mutations
/// (bionics_ui.cpp / mutation_ui.cpp `inv_chars`; `!`,
/// `-`, `=` are reserved and never assigned).
pub const INVLET_CHARS: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ\"#&()*+./:;@[\\]^_{|}";

/// First unassigned invlet from `INVLET_CHARS` given the
/// taken set; '\0' when the alphabet is exhausted
/// (CDDA leaves such entries letterless too).
pub fn next_invlet(taken: &[char]) -> char {
    INVLET_CHARS
        .chars()
        .find(|c| !taken.contains(c))
        .unwrap_or('\0')
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectEntry {
    pub id: String,
    pub name: String,
    pub intensity: i64,
    pub duration_seconds: Option<i64>,
}
impl EffectEntry {
    pub fn from_id(id: &str) -> Self {
        EffectEntry { id: id.to_string(), name: id.to_string(), intensity: 1, duration_seconds: None }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProficiencyEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub known: bool,
}
impl ProficiencyEntry {
    pub fn from_id(id: &str) -> Self {
        ProficiencyEntry { id: id.to_string(), name: id.to_string(), description: String::new(), known: true }
    }
}

/// Sidebar minimap window size in tiles (Lane P2): the
/// block CDDA's sidebar reserves beside the Place/Lighting/
/// Weather/Moon lines, at the sim's 47-column sidebar.
pub const MINIMAP_W: usize = 15;
pub const MINIMAP_H: usize = 7;

/// CDDA's sidebar wording for a computed lit level
/// (`panels.cpp`'s Lighting line: "very dark" in the
/// capture). The sim's levels are the wire's `LitLevel`;
/// the wording map is the sim's presentation choice.
pub fn lighting_word(lit: Option<LitLevel>) -> &'static str {
    match lit {
        Some(LitLevel::BRIGHT) | Some(LitLevel::BRIGHT_ONLY) => "brightly lit",
        Some(LitLevel::LIT) => "shaded",
        Some(LitLevel::LOW) => "dark",
        _ => "very dark",
    }
}

/// Lane P5 look helpers: display names, coverage, feature
/// words and HP bars for the look panel and the extended
/// description, all from CDDA 0.I-1's shapes (game.cpp's
/// print_*_info, map.cpp's features, output.cpp's bars).

/// A def's display name: its `name`, else its string id,
/// else a placeholder for an unresolved id.
fn def_display_name(def: Option<&crate::defs::Def>, id: u32) -> String {
    match def {
        Some(d) if !d.name.is_empty() => d.name.clone(),
        Some(d) => d.string_id.clone(),
        None => format!("<def {id}>"),
    }
}

/// CDDA capitalises the first letter of the area / tile
/// names it prints (print_terrain_info).
fn uppercase_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A def's concealment contribution (map::coverage): the
/// def's `coverage`, 0 when the data carries none.
fn coverage_of(def: &crate::defs::Def) -> i32 {
    def.coverage.unwrap_or(0)
}

/// Whether a def carries a flag (mapdata flag lookup).
fn has_flag(def: Option<&crate::defs::Def>, flag: &str) -> bool {
    def.is_some_and(|d| d.flags.iter().any(|f| f == flag))
}

/// Whether a def can be bashed (map::is_bashable): the
/// P1 import records a bash spec as `bash_result` and/or
/// resolved `bash_items`, so either marks it.
fn def_is_bashable(def: &crate::defs::Def) -> bool {
    def.bash_result.is_some() || !def.bash_items.is_empty()
}

/// The feature words for a tile / def (map::features, in
/// its order): "Smashable." (only when `include_smashable`
/// — the look panel's tile version; the extended
/// description's per-def version omits it), then Diggable,
/// Plowable, Rough, Unstable, Sharp, Flat, Simple
/// (EASY_DECONSTRUCT), Mountable, Flammable — space-joined,
/// empty when none apply. The panel version reads both
/// defs (terrain + furniture), the description version
/// passes the one def as `ter`.
fn features_string(
    ter: Option<&crate::defs::Def>,
    furn: Option<&crate::defs::Def>,
    include_smashable: bool,
) -> String {
    let any = |flag: &str| has_flag(ter, flag) || has_flag(furn, flag);
    let mut words: Vec<&str> = Vec::new();
    if include_smashable
        && (ter.is_some_and(def_is_bashable) || furn.is_some_and(def_is_bashable))
    {
        words.push("Smashable.");
    }
    if any("DIGGABLE") {
        words.push("Diggable.");
    }
    if any("PLOWABLE") {
        words.push("Plowable.");
    }
    if any("ROUGH") {
        words.push("Rough.");
    }
    if any("UNSTABLE") {
        words.push("Unstable.");
    }
    if any("SHARP") {
        words.push("Sharp.");
    }
    if any("FLAT") {
        words.push("Flat.");
    }
    if any("EASY_DECONSTRUCT") {
        words.push("Simple.");
    }
    if any("MOUNTABLE") {
        words.push("Mountable.");
    }
    if any("FLAMMABLE") || any("FLAMMABLE_ASH") || any("FLAMMABLE_HARD") {
        words.push("Flammable.");
    }
    words.join(" ")
}

/// CDDA's 5-cell HP bar (output.cpp get_bar / get_hp_bar),
/// padded with '.' to width 5 as the info printers do:
/// `-----` at zero, '|' per fifth of health, a ':' when
/// alive but under a fifth, and — for non-monsters only —
/// a '\' when the remainder past the last pipe reaches
/// half a cell.
fn hp_bar_5(cur: i32, max: i32, is_monster: bool) -> String {
    if cur <= 0 || max <= 0 {
        return "-----".to_string();
    }
    let frac = (cur as f32 / max as f32).clamp(0.0, 1.0);
    let sw = frac * 5.0;
    let pipes = sw.floor() as usize;
    let mut bar = String::new();
    if pipes > 0 {
        bar.push_str(&"|".repeat(pipes));
        if !is_monster && sw - pipes as f32 >= 0.5 {
            bar.push('\\');
        }
    } else {
        bar.push(':');
    }
    while bar.chars().count() < 5 {
        bar.push('.');
    }
    bar
}

/// A monster entity's display name (its def name, else
/// the def's string id, else the entity's sprite id).
fn monster_name(reg: &DefRegistry, e: &EntityT) -> String {
    reg.def_by_id(Kind::Monster, e.type_def)
        .map(|d| {
            if d.name.is_empty() {
                d.string_id.clone()
            } else {
                d.name.clone()
            }
        })
        .unwrap_or_else(|| e.sprite_id.clone().unwrap_or_default())
}

/// CDDA's monster injury sentence (monster::hp_
/// description), from the entity's health fraction.
fn monster_hp_description(hp_frac: u8) -> &'static str {
    let r = hp_frac as f32 / 255.0;
    if r >= 1.0 {
        "It is uninjured."
    } else if r >= 0.8 {
        "It is lightly injured."
    } else if r >= 0.6 {
        "It is moderately injured."
    } else if r >= 0.3 {
        "It is heavily injured."
    } else if r >= 0.1 {
        "It is severely injured."
    } else {
        "It is nearly dead!"
    }
}

/// One def's extended-description text (map_data_common_t
/// ::extended_description, shared by the terrain and
/// furniture tabs): origin, "That is a %s.", the prose,
/// concealment, the tree line, the feature words, then
/// the deconstruct / bash yield blocks from the P1 data.
/// Yield entries name the item only — the import carries
/// item ids, not CDDA's count ranges (declared).
fn def_extended_description(reg: &DefRegistry, d: &crate::defs::Def) -> Vec<String> {
    let name = def_display_name(Some(d), d.id);
    let mut v = vec![
        "Origin: 'Dark Days Ahead'".to_string(),
        "--".to_string(),
        format!("That is a {name}."),
    ];
    if let Some(desc) = &d.description {
        v.push(desc.clone());
    }
    v.push("--".to_string());
    v.push(format!("Concealment: {}%", coverage_of(d)));
    if has_flag(Some(d), "TREE") {
        v.push("Can be cut down with the right tools.".to_string());
    }
    let features = features_string(Some(d), None, false);
    if !features.is_empty() {
        v.push(features);
    }
    if !d.deconstruct_items.is_empty() {
        v.push("--".to_string());
        v.push(format!("Deconstructing the {name} would yield:"));
        for sid in &d.deconstruct_items {
            v.push(format!("- {}", item_name_by_string(reg, sid)));
        }
    }
    if def_is_bashable(d) {
        v.push("--".to_string());
        v.push(format!("Bashing the {name} would yield:"));
        for sid in &d.bash_items {
            v.push(format!("- {}", item_name_by_string(reg, sid)));
        }
    }
    v
}

/// An item def's display name from its string id (the
/// yield lists' entries).
fn item_name_by_string(reg: &DefRegistry, sid: &str) -> String {
    reg.def_by_string(Kind::Item, sid)
        .map(|d| {
            if d.name.is_empty() {
                d.string_id.clone()
            } else {
                d.name.clone()
            }
        })
        .unwrap_or_else(|| sid.to_string())
}

/// Minimap glyph + colour for a terrain def (Lane P2):
/// CDDA minimap style — one terrain-class glyph per tile,
/// classified by the def's string id (the registry is the
/// authority; an unknown id falls back to the generic
/// ground dot). Colours echo the overmap palette family
/// (green forest/grass, blue water, grey structures).
fn minimap_glyph(reg: &DefRegistry, terrain: u32) -> (char, [u8; 4]) {
    use crate::ui::{COL_DIM, COL_FG};
    let id = reg
        .def_by_id(Kind::Terrain, terrain)
        .map(|d| d.string_id.as_str())
        .unwrap_or("");
    const GREEN: [u8; 4] = [110, 190, 90, 255];
    const BLUE: [u8; 4] = [90, 140, 230, 255];
    const TAN: [u8; 4] = [170, 140, 95, 255];
    const BROWN: [u8; 4] = [150, 105, 65, 255];
    if id.contains("tree") || id.contains("forest") {
        ('F', GREEN)
    } else if id.contains("water") || id.contains("swamp") {
        ('~', BLUE)
    } else if id.contains("wall") {
        ('#', COL_FG)
    } else if id.contains("door") {
        ('+', BROWN)
    } else if id.contains("window") {
        ('|', COL_FG)
    } else if id.contains("dirt") || id.contains("sand") {
        ('.', TAN)
    } else if id.contains("grass") || id.contains("field") {
        ('.', GREEN)
    } else {
        ('.', COL_DIM)
    }
}
/// Player HP floor (S5): the sim has no death/game-over
/// state, so damage floors the avatar at 1 HP. Monster
/// attacks and field burns still land (effects fire, frac
/// falls to the floor value); a game-over state is future
/// scope, named here rather than silently immortal — the
/// floor is the only lie, and it is this constant.
pub const PLAYER_HP_FLOOR: i32 = 1;
/// Fallback max HP for a monster def with no `hp` in the
/// table (the 0.I-1 table has none — all 1,123 carry `hp` —
/// but a hand-built registry must not panic the sim).
pub const DEFAULT_MONSTER_HP: i32 = 50;

/// xorshift64 (the fork harness mock's PRNG family, plan
/// §3.1; the same shifts as proto's gate Rng). Seed 0 maps to
/// a fixed nonzero constant — xorshift's zero state is a
/// fixed point.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: i64) -> Rng {
        let s = seed as u64;
        Rng(if s == 0 { 0x9E37_79B9_7F4A_7C15 } else { s })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform in 0..n (n > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    /// The game's `rng(1, 100) < chance` shape: a 1..=100 roll
    /// strictly below `chance` (so chance 25 succeeds on
    /// 1..=24 — upstream's literal comparison).
    pub fn roll_under(&mut self, chance: i32) -> bool {
        (self.below(100) as i32 + 1) < chance
    }
}

fn v3(x: i32, y: i32, z: i32) -> Vec3iT {
    Vec3iT { x, y, z }
}

fn idx(x: usize, y: usize) -> usize {
    y * SUBMAP + x
}

impl World {
    pub fn from_scene(reg: &DefRegistry, scene: &Scene) -> Result<World, String> {
        // One BlockState per submap: a z-section may span several
        // submaps (S2), split here into 12x12 blocks with absolute
        // origins, row-major over the section.
        let mut blocks: Vec<BlockState> = Vec::new();
        for zs in &scene.zsections {
            let layer = |rows: &[String], x: usize, y: usize| -> char {
                rows[y]
                    .chars()
                    .nth(x)
                    .expect("layer rows are width-checked")
            };
            for by in 0..zs.height / SUBMAP {
                for bx in 0..zs.width / SUBMAP {
                    let mut tiles = vec![TileState::default(); TILES];
                    for ly in 0..SUBMAP {
                        for lx in 0..SUBMAP {
                            let (gx, gy) = (bx * SUBMAP + lx, by * SUBMAP + ly);
                            let t = &mut tiles[idx(lx, ly)];
                            let c = layer(&zs.map, gx, gy);
                            let sid = zs.legend.get(&c).expect("map chars are legend-checked");
                            t.terrain = reg.id_of(Kind::Terrain, sid);
                            if t.terrain == 0 {
                                return Err(format!(
                                    "scene '{}': legend char '{c}' -> '{sid}' is not a Terrain def",
                                    scene.name
                                ));
                            }
                            if let Some(furn) = &zs.furn {
                                let fc = layer(furn, gx, gy);
                                if fc != '.' {
                                    let fsid =
                                        zs.legend.get(&fc).expect("furn chars are legend-checked");
                                    t.furniture = reg.id_of(Kind::Furniture, fsid);
                                    if t.furniture == 0 {
                                        return Err(format!(
                                            "scene '{}': furn char '{fc}' -> '{fsid}' is not a Furniture def",
                                            scene.name
                                        ));
                                    }
                                }
                            }
                            if let Some(trap) = &zs.trap {
                                let tc = layer(trap, gx, gy);
                                if tc != '.' {
                                    let tsid =
                                        zs.legend.get(&tc).expect("trap chars are legend-checked");
                                    t.trap = reg.id_of(Kind::Trap, tsid);
                                    if t.trap == 0 {
                                        return Err(format!(
                                            "scene '{}': trap char '{tc}' -> '{tsid}' is not a Trap def",
                                            scene.name
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    blocks.push(BlockState {
                        origin: v3((bx * SUBMAP) as i32, (by * SUBMAP) as i32, zs.z),
                        tiles,
                    });
                }
            }
        }

        // Sparse per-tile extras, addressed by absolute pos: the
        // block whose 12x12 footprint contains the pos.
        fn place(
            blocks: &[BlockState],
            scene_name: &str,
            pos: [i32; 3],
            what: &str,
        ) -> Result<(usize, usize), String> {
            let b = blocks
                .iter()
                .position(|b| {
                    b.origin.z == pos[2]
                        && (b.origin.x..b.origin.x + SUBMAP as i32).contains(&pos[0])
                        && (b.origin.y..b.origin.y + SUBMAP as i32).contains(&pos[1])
                })
                .ok_or_else(|| {
                    format!(
                        "scene '{scene_name}': {what} at {pos:?} is outside the scene's submaps"
                    )
                })?;
            let o = &blocks[b].origin;
            Ok((b, idx((pos[0] - o.x) as usize, (pos[1] - o.y) as usize)))
        }
        for f in &scene.fields {
            let (b, i) = place(&blocks, &scene.name, f.pos, "field")?;
            let id = reg.id_of(Kind::Field, &f.type_id);
            if id == 0 {
                return Err(format!(
                    "scene '{}': field type '{}' is not a Field def",
                    scene.name, f.type_id
                ));
            }
            blocks[b].tiles[i].add_field(id, f.intensity, -1);
        }
        for it in &scene.items {
            let (b, i) = place(&blocks, &scene.name, it.pos, "items")?;
            let id = reg.id_of(Kind::Item, &it.top);
            if id == 0 {
                return Err(format!(
                    "scene '{}': item '{}' is not an Item def",
                    scene.name, it.top
                ));
            }
            // Parity P3 (D4=A): scene entries append to the
            // tile's stack list (merging with an earlier entry
            // of the same kind), so several [[items]] entries
            // may share a tile — the pre-P3 load overwrote.
            blocks[b].tiles[i].add_item(id, it.count);
        }
        for g in &scene.graffiti {
            let (b, i) = place(&blocks, &scene.name, *g, "graffiti")?;
            blocks[b].tiles[i].graffiti = true;
        }

        // Entities in file order, ids 1.. — author the player
        // first (the real adapter emits the avatar first).
        let mut entities = Vec::new();
        let mut entity_hp: HashMap<u64, i32> = HashMap::new();
        let mut player_id: Option<u64> = None;
        let mut player_frac: u8 = 255;
        for (n, s) in scene.spawns.iter().enumerate() {
            let (type_def, sprite) = if s.type_id == "player" {
                // The avatar's sprite is the tile-entry id the
                // game itself draws (`cata_tiles::
                // draw_entity_with_overlays`): `player_male` /
                // `player_female`. The sim's test avatar is male;
                // a scene can override with `sprite = ...`.
                (0, s.sprite.clone().unwrap_or_else(|| "player_male".to_string()))
            } else {
                let id = reg.id_of(Kind::Monster, &s.type_id);
                if id == 0 {
                    return Err(format!(
                        "scene '{}': spawn type '{}' is not a Monster def",
                        scene.name, s.type_id
                    ));
                }
                (id, s.sprite.clone().unwrap_or_else(|| s.type_id.clone()))
            };
            let facing = match s.facing.as_str() {
                "NONE" => Facing::NONE,
                "LEFT" => Facing::LEFT,
                "RIGHT" => Facing::RIGHT,
                other => {
                    return Err(format!(
                        "scene '{}': spawn facing '{other}' is not NONE/LEFT/RIGHT",
                        scene.name
                    ))
                }
            };
            if s.type_id == "player" {
                player_id = Some((n + 1) as u64);
                player_frac = s.hp_frac;
            }
            // Generated table types are #[non_exhaustive] outside
            // the proto crate: Default + field assignment.
            let mut e = EntityT::default();
            e.id = (n + 1) as u64;
            e.type_def = type_def;
            e.sprite_id = Some(sprite);
            e.pos = Some(v3(s.pos[0], s.pos[1], s.pos[2]));
            e.facing = facing;
            e.overlays = if s.overlays.is_empty() {
                None
            } else {
                Some(s.overlays.clone())
            };
            e.hp_frac = s.hp_frac;
            e.flags = s.flags;
            // S5: sim HP behind the wire frac — the def's max
            // scaled by the scene-authored frac.
            let max_hp = if s.type_id == "player" {
                PLAYER_MAX_HP
            } else {
                reg.def_by_id(Kind::Monster, type_def)
                    .and_then(|d| d.hp)
                    .unwrap_or(DEFAULT_MONSTER_HP)
            };
            entity_hp.insert(e.id, (max_hp * s.hp_frac as i32 + 127) / 255);
            entities.push(e);
        }
        // NPCs (slice 11): entities after the spawns, in
        // file order — type_def 0 with a character sprite
        // (the billboard/glyph path every creature uses);
        // the bounded record lives in NpcState.
        let mut npc_state = crate::npc::NpcState::default();
        {
            let factions = crate::factions::FactionState::seeded();
            for spec in &scene.npcs {
                if factions.get(&spec.faction).is_none() {
                    return Err(format!(
                        "scene '{}': npc '{}' faction '{}' is not a seeded faction",
                        scene.name, spec.name, spec.faction
                    ));
                }
                let mut items: Vec<(u32, u16)> = Vec::new();
                for item in &spec.items {
                    let id = reg.id_of(Kind::Item, item);
                    if id == 0 {
                        return Err(format!(
                            "scene '{}': npc '{}' item '{item}' is not an Item def",
                            scene.name, spec.name
                        ));
                    }
                    if let Some(stack) = items.iter_mut().find(|(i, _)| *i == id) {
                        stack.1 += 1;
                    } else {
                        items.push((id, 1));
                    }
                }
                if let Some(offer) = &spec.mission {
                    for item in [&offer.item, &offer.reward_item] {
                        if !item.is_empty() && reg.id_of(Kind::Item, item) == 0 {
                            return Err(format!(
                                "scene '{}': npc '{}' mission item '{item}' is not an Item def",
                                scene.name, spec.name
                            ));
                        }
                    }
                }
                let id = entities.len() as u64 + 1;
                let mut e = EntityT::default();
                e.id = id;
                e.type_def = 0;
                e.sprite_id = Some(
                    spec.sprite
                        .clone()
                        .unwrap_or_else(|| "player_male".to_string()),
                );
                e.pos = Some(v3(spec.pos[0], spec.pos[1], spec.pos[2]));
                e.facing = Facing::NONE;
                e.hp_frac = 255;
                entity_hp.insert(id, PLAYER_MAX_HP);
                entities.push(e);
                npc_state.npcs.push(crate::npc::Npc {
                    entity_id: id,
                    name: spec.name.clone(),
                    faction: spec.faction.clone(),
                    original_faction: spec.faction.clone(),
                    opinion: spec.opinion,
                    bravery: spec.bravery,
                    altruism: spec.altruism,
                    aggression: spec.aggression,
                    intelligence: spec.intelligence,
                    perception: spec.perception,
                    speech: spec.speech,
                    attitude: spec.attitude,
                    items,
                    mission_offer: spec.mission.clone(),
                    assigned_mission: None,
                    asked_to_follow_until: 0,
                    home_pos: spec.pos,
                });
            }
        }
        let next_entity_id = entities.len() as u64 + 1;

        // Vehicles as store entries (S6). The origin comes
        // from the scene declaration; a scene that declares
        // none (the S1-era fixtures) seeds it from the first
        // part's declared absolute position — origin = pos -
        // precalc(face, mount) inverts the store derivation
        // exactly, so legacy scenes produce the identical
        // wire vehicles.
        let mut vehicles = Vec::new();
        for v in &scene.vehicles {
            let parts: Vec<VehiclePartState> = scene
                .vparts
                .iter()
                .filter(|p| p.vehicle == v.id)
                .map(|p| -> Result<VehiclePartState, String> {
                    let id = reg.id_of(Kind::VehiclePart, &p.type_id);
                    if id == 0 {
                        return Err(format!(
                            "scene '{}': vpart type '{}' is not a VehiclePart def",
                            scene.name, p.type_id
                        ));
                    }
                    // Slice 1: real HP. An explicit scene
                    // `hp` wins; else the `hp_frac` seed
                    // converts against durability (nearest
                    // rounding, veh_edit::hp_from_frac), so
                    // existing scenes (all seeds 255) produce
                    // the identical wire vehicles.
                    let durability = crate::veh_edit::durability_of(
                        reg.def_by_id(Kind::VehiclePart, id),
                    );
                    let hp = p
                        .hp
                        .unwrap_or_else(|| crate::veh_edit::hp_from_frac(p.hp_frac, durability))
                        .clamp(0, durability);
                    let mut flags = p.flags;
                    if hp <= 0 {
                        flags |= VPART_FLAG_BROKEN;
                    }
                    // Contents seeding validates its item ids
                    // (scene honesty: no silent dangling ids).
                    let check_item = |item: &str| -> Result<(), String> {
                        if reg.id_of(Kind::Item, item) == 0 {
                            Err(format!(
                                "scene '{}': vpart '{}' contents item '{}' is not an Item def",
                                scene.name, p.type_id, item
                            ))
                        } else {
                            Ok(())
                        }
                    };
                    if let Some(f) = &p.contents.fuel {
                        check_item(&f.item)?;
                    }
                    if let Some(a) = &p.contents.ammo {
                        check_item(&a.item)?;
                    }
                    for (item, _) in &p.contents.cargo {
                        check_item(item)?;
                    }
                    // Shape slice: variant seed validated
                    // against the def's variant set (scene
                    // honesty); absent = variant_default.
                    let def = reg.def_by_id(Kind::VehiclePart, id);
                    let variant = match &p.variant {
                        Some(v) => {
                            let known = def
                                .and_then(|d| d.vpart.as_ref())
                                .is_some_and(|info| info.variant(v).is_some());
                            if !known {
                                return Err(format!(
                                    "scene '{}': vpart '{}' variant '{}' is not a variant of the part",
                                    scene.name, p.type_id, v
                                ));
                            }
                            v.clone()
                        }
                        None => def
                            .and_then(|d| d.vpart.as_ref())
                            .map(|info| info.variant_default.clone())
                            .unwrap_or_default(),
                    };
                    Ok(VehiclePartState {
                        vpart: id,
                        mount: p.mount,
                        hp,
                        durability,
                        flags,
                        contents: p.contents.clone(),
                        label: p.label.clone(),
                        variant,
                    })
                })
                .collect::<Result<_, _>>()?;
            let origin = v.origin.or_else(|| {
                scene
                    .vparts
                    .iter()
                    .find(|p| p.vehicle == v.id)
                    .and_then(|first| {
                        first.pos.map(|pos| {
                            let rel = vehicle_precalc(v.face_deg, first.mount);
                            [pos[0] - rel[0], pos[1] - rel[1], pos[2] - rel[2]]
                        })
                    })
            });
            vehicles.push(VehicleState {
                id: v.id,
                name: v.name.clone(),
                origin: origin.unwrap_or([0, 0, 0]),
                face_deg: v.face_deg,
                parts,
                // S9: every scene vehicle starts parked —
                // engine off, no speed, steering aligned with
                // the hull (upstream's turn_dir initialises to
                // the vehicle's facing).
                velocity: 0,
                cruise_velocity: 0,
                turn_dir_deg: v.face_deg,
                engine_on: false,
                lights_on: v.lights_on,
                of_turn_carry: 0.0,
            });
        }

        // S3 clock: the scene's `turn` key wins; else the
        // `time` preset (time-of-day on day 0); an empty time
        // means noon, matching the old placeholder's assumption.
        let game_turn = if let Some(t) = scene.turn {
            t
        } else if scene.time.is_empty() {
            environment::time_preset_turn("noon").expect("noon preset exists")
        } else {
            environment::time_preset_turn(&scene.time).ok_or_else(|| {
                format!(
                    "scene '{}': unknown time preset '{}' (use midnight/dawn/noon/dusk or turn = <int>)",
                    scene.name, scene.time
                )
            })?
        };
        let weather_name = if scene.weather.is_empty() {
            "clear"
        } else {
            scene.weather.as_str()
        };
        let weather = environment::weather_preset(weather_name).ok_or_else(|| {
            format!(
                "scene '{}': unknown weather preset '{weather_name}'",
                scene.name
            )
        })?;
        for step in &scene.weather_script {
            if environment::weather_preset(&step.weather).is_none() {
                return Err(format!(
                    "scene '{}': weather_script names unknown preset '{}'",
                    scene.name, step.weather
                ));
            }
        }

        // S4: the carried list (inventory contents), resolved
        // through the registry like every other scene extra.
        let mut carried = Vec::new();
        for c in &scene.carried {
            let id = reg.id_of(Kind::Item, &c.type_id);
            if id == 0 {
                return Err(format!(
                    "scene '{}': carried item '{}' is not an Item def",
                    scene.name, c.type_id
                ));
            }
            carried.push((id, c.count));
        }
        let wielded_seed = match &scene.wielded {
            Some(sid) => {
                let id = reg.id_of(Kind::Item, sid);
                if id == 0 || !carried.iter().any(|(c, _)| *c == id) {
                    return Err(format!(
                        "scene '{}': wielded item '{sid}' is not carried",
                        scene.name
                    ));
                }
                Some(id)
            }
            None => None,
        };
        // S4: the UI, in-process form (memory store at the
        // default size; the server attaches a file store at the
        // HelloAck screen size after the handshake).
        let mut ui = Ui::new_memory(DEFAULT_UI_SIZE.0, DEFAULT_UI_SIZE.1)
            .map_err(|e| format!("scene '{}': ui store: {e}", scene.name))?;
        if let Some(start) = &scene.ui_start {
            let state = UiState::parse(start).ok_or_else(|| {
                format!(
                    "scene '{}': unknown ui_start '{start}' (use gameplay/inventory/crafting/look/main-menu/options/messages/extended_desc/pickup/drop/drop_adjacent)",
                    scene.name
                )
            })?;
            ui.set_state(state, scene.player);
        }

        let dirty = blocks
            .iter()
            .map(|b| (b.origin.x, b.origin.y, b.origin.z))
            .collect();
        let mut world = World {
            name: scene.name.clone(),
            place_name: scene.place.clone(),
            blocks,
            dirty,
            entities,
            vehicles,
            player_pos: scene.player,
            view_origin: v3(
                scene.view_origin[0],
                scene.view_origin[1],
                scene.view_origin[2],
            ),
            view_radius: scene.view_radius,
            environment: scene.environment,
            game_turn,
            move_balance: 100,
            turn_seconds: 1,
            weather,
            weather_script: scene.weather_script.clone(),
            lights: scene.lights.clone(),
            vis: Vec::new(),
            visible: HashSet::new(),
            memory: HashMap::new(),
            last_env_turn: game_turn,
            env_dirty: false,
            player_id,
            player_vehicle: None,
            controlling_vehicle: None,
            seq: 0,
            epoch: 1,
            last_blocks: Vec::new(),
            last_entities: Vec::new(),
            last_vehicles: Vec::new(),
            last_emitters: Vec::new(),
            player_dir: (1, 0),
            last_snapshot_player_submap: None,
            pending: None,
            pending_drop: Vec::new(),
            pending_drop_turns: 1,
            ui,
            carried,
            wielded: wielded_seed,
            selected_ammo: None,
            fire_burst: false,
            aim: crate::aim::AimState::default(),
            worn: Vec::new(),
            worn_hidden: HashSet::new(),
            worn_side_flipped: HashSet::new(),
            item_invlets: HashMap::new(),
            item_damage: HashMap::new(),
            container_contents: HashMap::new(),
            autopickup: crate::managers::AutoPickupState::default(),
            safemode: crate::managers::SafemodeState::default(),
            autonotes: crate::managers::AutoNotesState::default(),
            distractions: crate::managers::DistractionState::default(),
            manager_snapshot: None,
            last_pick: None,
            messages: Vec::new(),
            hp: entity_hp,
            // Lane P2: every part starts at the spawn's
            // authored fraction of the part scale (the same
            // rounding the aggregate pool used pre-P2), so a
            // scene spawning a hurt avatar hurts all parts
            // evenly; the aggregate in `hp` is their mean,
            // which equals that same value.
            player_parts: [(PLAYER_PART_MAX_HP * player_frac as i32 + 127) / 255; 6],
            player_stats: scene.stats.map_or_else(PlayerStats::default, |s| PlayerStats {
                strength: s[0],
                dexterity: s[1],
                intelligence: s[2],
                perception: s[3],
            }),
            player_skills: scene.skills.iter().cloned().collect(),
            player_name: String::new(),
            player_profession: String::new(),
            player_scenario: String::new(),
            world_options: None,
            new_game: None,
            templates: Vec::new(),
            monster_speed_pct: 100,
            monster_move_credit: 0,
            scene_seed: scene.seed,
            player_vitals: {
                let mut v = PlayerVitals::default();
                for (k, value) in &scene.vitals { v.set(k, *value); }
                v
            },
            // Slice 6: scene-seeded traits/bionics get
            // invlets in seed order; starts_active
            // mutations and activated_on_install bionics
            // start powered (their defs' install state).
            player_traits: {
                let mut out: Vec<CharacterEntry> = Vec::new();
                for id in &scene.traits {
                    let taken: Vec<char> = out.iter().map(|t| t.invlet).collect();
                    let mut entry = CharacterEntry::from_id(id);
                    entry.invlet = next_invlet(&taken);
                    entry.powered = reg
                        .mutation(id)
                        .map(|m| m.starts_active)
                        .unwrap_or(false);
                    out.push(entry);
                }
                out
            },
            player_bionics: {
                let mut out: Vec<BionicEntry> = Vec::new();
                for id in &scene.bionics {
                    let taken: Vec<char> = out.iter().map(|b| b.invlet).collect();
                    let mut entry = BionicEntry::from_id(id);
                    entry.invlet = next_invlet(&taken);
                    entry.activated = reg
                        .bionic(id)
                        .map(|b| b.activated_on_install)
                        .unwrap_or(false);
                    out.push(entry);
                }
                out
            },
            player_effects: scene.effects.iter().map(|id| EffectEntry::from_id(id)).collect(),
            player_proficiencies: scene.proficiencies.iter().map(|id| ProficiencyEntry::from_id(id)).collect(),
            player_power: scene.power.map(|p| (p[0], p[1])).unwrap_or((0, 0)),
            next_entity_id,
            rng: Rng::new(scene.seed),
            effects: Vec::new(),
            burned: HashSet::new(),
            overmap: crate::overmap::OvermapState::default(),
            debug: crate::debug::DebugState::default(),
            radiation: HashMap::new(),
            missions: {
                let mut state = crate::missions::MissionState::default();
                for spec in &scene.missions {
                    state.add(spec.clone());
                }
                state
            },
            factions: crate::factions::FactionState::seeded(),
            diary: {
                // Scene-seeded finished missions count in
                // the scores counters too (the missions
                // tabs and scores must agree).
                let mut diary = crate::diary::DiaryState::default();
                for spec in &scene.missions {
                    match spec.status {
                        Some(crate::missions::MissionStatus::Completed) => {
                            diary.missions_completed += 1;
                        }
                        Some(crate::missions::MissionStatus::Failed) => {
                            diary.missions_failed += 1;
                        }
                        _ => {}
                    }
                }
                diary
            },
            diary_export_dir: None,
            zones: crate::zones::ZoneState::default(),
            zones_snapshot: None,
            npcs: npc_state,
            dialogue: None,
            dialogue_chat_turn: false,
            chat_select: Vec::new(),
            npc_menu_target: None,
            trade_npc: None,
        };
        world.recompute_visibility(reg);
        // Publish the initial UI frame into the store (the
        // server sends its notification after the Snapshot,
        // once the file store is attached; in-process readers
        // see it via `ui_store()`).
        world.refresh_ui(reg);
        Ok(world)
    }

    /// Recompute the visibility cache (lit/seen/frac/tint/
    /// outside for every block) and fold newly-visible tiles
    /// into tile memory. Called after any world, player, clock
    /// or weather change.
    /// Tiles visible at the last recompute (D6 gating reads
    /// this in rules.rs — the set is the recompute's output,
    /// not a live query).
    pub(crate) fn visible_tiles(&self) -> &HashSet<[i32; 3]> {
        &self.visible
    }

    pub fn recompute_visibility(&mut self, reg: &DefRegistry) {
        let viewpoint = self.player_pos();
        let spectator = [self.view_origin.x, self.view_origin.y, self.view_origin.z];
        let mut lights = self.lights.clone();
        lights.extend(self.emitter_light_specs(reg));
        let result = visibility::compute(
            reg,
            &self.blocks,
            &lights,
            viewpoint,
            spectator,
            self.game_turn,
            &self.weather,
        );
        self.vis = result.blocks;
        self.visible = result.visible;
        for pos in &self.visible {
            if let Some((b, i)) = self.tile_at(*pos) {
                let t = &self.blocks[b].tiles[i];
                self.memory.insert(*pos, (t.terrain, t.furniture));
            }
        }
    }

    // -----------------------------------------------------------------
    // UI support (S4): view assembly, publish, resize, picks.
    // -----------------------------------------------------------------

    /// An item def's display name: the def's `name` when the
    /// table carries one, else its string id.
    pub fn item_display_name(reg: &DefRegistry, id: u32) -> String {
        match reg.def_by_id(Kind::Item, id) {
            Some(d) if !d.name.is_empty() => d.name.clone(),
            Some(d) => d.string_id.clone(),
            None => format!("<item {id}>"),
        }
    }

    /// One rich item row for the inventory/selector screens
    /// (Parity P3): display data for one (id, count) stack,
    /// all from the def's P1 item summary — per-unit weight /
    /// volume / longest length, and the CDDA category id
    /// (`Def::item_category_id`). A def without a summary
    /// yields zeros and the `other` category.
    pub fn item_row(reg: &DefRegistry, id: u32, count: u16) -> crate::ui::UiItemRow {
        let def = reg.def_by_id(Kind::Item, id);
        let info = def.and_then(|d| d.item.as_ref());
        crate::ui::UiItemRow {
            name: Self::item_display_name(reg, id),
            count,
            weight_g: info.and_then(|i| i.weight_g).unwrap_or(0),
            volume_ml: info.and_then(|i| i.volume_ml).unwrap_or(0),
            length_mm: info.and_then(|i| i.length_mm).unwrap_or(0),
            category: def
                .and_then(|d| d.item_category_id())
                .unwrap_or_else(|| "other".to_string()),
            // Slice 2: the def's prose description for the
            // Modern detail pane (same P1 field crafting
            // and look already read). Empty when absent.
            description: def
                .and_then(|d| d.description.clone())
                .unwrap_or_default(),
            // Filled by ui_view on carried rows (designations
            // are world state, not def data).
            worn: false,
            wielded: false,
            // Slice 2: favorite identity + compare fields.
            item_id: def.map(|d| d.string_id.clone()).unwrap_or_default(),
            materials: info.map(|i| i.materials.clone()).unwrap_or_default(),
            price_cents: info.and_then(|i| i.price_cents),
            // Slice 2b: condition + property lines. Ground
            // rows are undamaged (per-stack carried model);
            // ui_view refills carried rows with the real
            // damage and damage-scaled protection.
            damage: 0,
            props: def
                .map(|d| reg.item_property_lines(d, 0))
                .unwrap_or_default(),
            container_capacity_ml: info.map_or(0, |i| i.container_capacity_ml()),
            contents_units: 0,
            auto_pickup: false,
        }
    }

    /// The items the player carries: (item wire id, count).
    pub fn carried_items(&self) -> &[(u32, u16)] {
        &self.carried
    }

    // -----------------------------------------------------------------
    // Lane M2: verb eligibility, the item-action menu's
    // entries, disassembly resolution, the wait picker.
    // Eligibility is computed HERE, from the def data, once
    // — the view build (selector rows) and the confirm path
    // (rules.rs) both call these, so what the menu shows is
    // exactly what the confirm can execute.
    // -----------------------------------------------------------------

    /// The recipe a disassembly of `item_id` resolves
    /// through (Lane M2b), or None when the item cannot be
    /// disassembled. CDDA's disassembly is its own recipe
    /// class (the uncraft corpus), which the P1 importer did
    /// NOT import; the imported corpus supports disassembly
    /// only as the reverse of a crafting recipe, so this is
    /// a reverse lookup by result (`recipes_for_result`)
    /// over the crafting corpus, taking the first recipe in
    /// corpus order with a non-empty component list. The
    /// named simplification is pinned in docs/test-sim-
    /// engine.md §3.2 and in the m2 gate.
    pub fn disassemble_recipe(&self, reg: &DefRegistry, item_id: u32) -> Option<crate::defs::Recipe> {
        let sid = reg.string_of(crate::defs::Kind::Item, item_id)?;
        reg.recipes_for_result(sid)
            .into_iter()
            .find(|r| !r.components.is_empty())
            .cloned()
    }

    /// The carried SOURCE indices eligible for `verb`
    /// (Lane M2a), in carried order — the verb selector's
    /// row set. The Wield selector's list leads with the
    /// pseudo-index -1: CDDA's "Nothing" entry (wielding
    /// nothing unwields). Eligibility sources, all from the
    /// P1 item summaries on `Def.item`:
    ///  - Wield: every carried stack (CDDA can wield any
    ///    item).
    ///  - Wear: the def carries armor portions and the
    ///    stack is not already worn.
    ///  - TakeOff: the stack is in the worn set.
    ///  - Consume: the def carries a comestible summary.
    ///  - Apply: the def's `use_actions` list is non-empty
    ///    (CDDA's use menu is exactly the item's use
    ///    actions).
    ///  - Read: the def carries a book summary.
    ///  - Disassemble: `disassemble_recipe` resolves.
    ///  - Throw: every carried stack.
    pub fn verb_eligible(&self, reg: &DefRegistry, verb: crate::ui::ItemVerb) -> Vec<i32> {
        use crate::ui::ItemVerb as V;
        let mut out: Vec<i32> = Vec::new();
        if verb == V::Wield {
            out.push(-1);
        }
        for (i, &(id, _)) in self.carried.iter().enumerate() {
            let info = reg
                .def_by_id(crate::defs::Kind::Item, id)
                .and_then(|d| d.item.as_ref());
            let ok = match verb {
                V::Wield | V::Throw | V::Drop => true,
                V::Wear => {
                    info.is_some_and(|it| !it.armor.is_empty()) && !self.is_worn(id)
                }
                V::TakeOff => self.is_worn(id),
                V::Consume => info.is_some_and(|it| it.comestible.is_some()),
                V::Apply => info.is_some_and(|it| !it.use_actions.is_empty()),
                V::Read => info.is_some_and(|it| it.book.is_some()),
                V::Disassemble => self.disassemble_recipe(reg, id).is_some(),
            };
            if ok {
                out.push(i as i32);
            }
        }
        out
    }

    /// The item-action menu's entries for the carried stack
    /// with SOURCE index `source` (Lane M2a): exactly the
    /// verbs the item's def supports, in CDDA's
    /// `inventory_item_menu` addentry order (activate, read,
    /// eat, wear, wield, throw, take off, drop,
    /// disassemble), each gated on the same def data as
    /// `verb_eligible` — plus state gates CDDA applies in
    /// the menu itself (no Wear for an already-worn item, no
    /// Wield for the wielded item, Take off only for a worn
    /// one). Verbs the sim does not model (change ammo,
    /// unload, reload, favorite, container and repair
    /// entries) never appear.
    pub fn item_action_entries(
        &self,
        reg: &DefRegistry,
        source: usize,
    ) -> Vec<crate::ui::ActionEntry> {
        use crate::ui::ItemVerb as V;
        let Some(&(id, _)) = self.carried.get(source) else {
            return Vec::new();
        };
        let info = reg
            .def_by_id(crate::defs::Kind::Item, id)
            .and_then(|d| d.item.as_ref());
        let wearable = info.is_some_and(|it| !it.armor.is_empty());
        let worn = self.is_worn(id);
        let mut out = Vec::new();
        let mut push = |verb: V, ok: bool| {
            if ok {
                out.push(crate::ui::ActionEntry {
                    verb,
                    key: verb.menu_key(),
                });
            }
        };
        push(V::Apply, info.is_some_and(|it| !it.use_actions.is_empty()));
        push(V::Read, info.is_some_and(|it| it.book.is_some()));
        push(V::Consume, info.is_some_and(|it| it.comestible.is_some()));
        push(V::Wear, wearable && !worn);
        push(V::Wield, self.wielded_item() != Some(id));
        push(V::Throw, true);
        push(V::TakeOff, worn);
        push(V::Drop, true);
        push(V::Disassemble, self.disassemble_recipe(reg, id).is_some());
        out
    }


    // -----------------------------------------------------------------
    // Classic-menus slice 2b: repair (CDDA repair_item).
    //
    // CDDA's flow (0.I-1): Apply (`a`) a tool carrying the
    // `repair_item` use action (sewing kit / welder / ...)
    // opens the repair selector (`game_menus::inv::repair`,
    // game_inventory.cpp — "Repair what?", columns MATERIALS
    // AVAILABLE / SUCCESS CHANCE / DAMAGE CHANCE /
    // DIFFICULTY), then the activity attempts repair at the
    // tool's `move_cost` per attempt until the chosen repeat
    // mode stops (activity_handlers.cpp repair_item_finish).
    // There is NO repair entry in the item-action menu
    // (game.cpp inventory_item_menu: `m` mend is faults) —
    // Apply-the-tool is the verb, cited here so the menu
    // does not grow an invented one.
    //
    // Bounded model, declared: confirm runs CDDA's FULL
    // repeat mode (attempt until fully repaired, a damaging
    // failure, components exhausted, or an attempt cap) —
    // the repeat-choice menu, refit/practice actions, skill
    // training, degradation floor, and tool charge/ammo
    // consumption (thread/battery; the sim has no charge
    // state) are not modelled. Chances, difficulty,
    // component need, and the -1000-per-success step are
    // CDDA's formulas verbatim (iuse_actor.cpp
    // repair_chance / handle_components / repair).
    // -----------------------------------------------------------------

    /// One repair-selector row: a damaged carried stack the
    /// tool's materials can address, with CDDA's preset
    /// columns precomputed.
    pub fn repair_candidates(
        &self,
        reg: &DefRegistry,
        tool_id: u32,
    ) -> Vec<crate::ui::RepairRow> {
        let mut out = Vec::new();
        for (source, &(id, _)) in self.carried.iter().enumerate() {
            if id == tool_id || self.item_damage(id) <= 0 {
                continue;
            }
            if !self.repair_material_match(reg, tool_id, id) {
                continue;
            }
            if !Self::repairable_type(reg, id) {
                continue;
            }
            let eval = self.repair_eval(reg, tool_id, id);
            out.push(crate::ui::RepairRow {
                source,
                name: Self::item_display_name(reg, id),
                damage: self.item_damage(id),
                indicator: DefRegistry::damage_indicator(self.item_damage(id))
                    .to_string(),
                condition: reg
                    .def_by_id(Kind::Item, id)
                    .map(|d| reg.condition_adjective(d, self.item_damage(id)))
                    .unwrap_or_default(),
                component_name: eval.component_name,
                have: eval.have,
                need: eval.need,
                success_pct: eval.success * 100.0,
                damage_pct: eval.damage_chance * 100.0,
                difficulty: eval.difficulty,
            });
        }
        out
    }

    /// CDDA `can_repair_target`'s type gate, bounded:
    /// count-by-charges (ammo summary) and NO_REPAIR items
    /// cannot be repaired; firearms need gunsmithing (gun
    /// summary). Comestibles are count-by-charges in CDDA
    /// terms here (no per-instance condition applies).
    fn repairable_type(reg: &DefRegistry, id: u32) -> bool {
        let Some(info) = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
        else {
            return false;
        };
        info.ammo.is_none()
            && info.comestible.is_none()
            && info.gun.is_none()
            && !info.flags.iter().any(|f| f == "NO_REPAIR")
    }

    /// Whether any of the tool's repair materials is one of
    /// the target's materials (`can_repair_with` bounded to
    /// the item's material list; portion materials count
    /// too).
    fn repair_material_match(&self, reg: &DefRegistry, tool_id: u32, id: u32) -> bool {
        let Some(repair) = reg
            .def_by_id(Kind::Item, tool_id)
            .and_then(|d| d.item.as_ref())
            .and_then(|it| it.repair.as_ref())
        else {
            return false;
        };
        let Some(info) = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
        else {
            return false;
        };
        let mut mats: Vec<&str> = info.materials.iter().map(String::as_str).collect();
        for portion in &info.armor {
            for (mat, _, _) in &portion.materials {
                mats.push(mat.as_str());
            }
        }
        repair
            .materials
            .iter()
            .any(|m| mats.contains(&m.as_str()))
    }

    /// The shared repair evaluation: component, need/have,
    /// difficulty, and CDDA's success/damage chances.
    fn repair_eval(&self, reg: &DefRegistry, tool_id: u32, id: u32) -> RepairEval {
        let tool_info = reg
            .def_by_id(Kind::Item, tool_id)
            .and_then(|d| d.item.as_ref());
        let repair = tool_info.and_then(|it| it.repair.as_ref());
        let info = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref());
        // Valid component: the first tool material the
        // target is made of whose material def names a
        // repaired_with item (get_valid_repair_materials;
        // CDDA consumes any one valid component — bounded
        // to the first, in tool-material order).
        let mut component_id = 0u32;
        let mut component_name = String::new();
        if let (Some(repair), Some(info)) = (repair, info) {
            for mat in &repair.materials {
                if info.materials.contains(mat) {
                    if let Some(comp) = reg
                        .material(mat)
                        .and_then(|m| m.repaired_with.as_deref())
                    {
                        component_id = reg.id_of(Kind::Item, comp);
                        component_name = Self::item_display_name(reg, component_id);
                        break;
                    }
                }
            }
        }
        // handle_components: need = max(1, ceil(volume_ml *
        // cost_scaling / 250)).
        let volume_ml = info.and_then(|it| it.volume_ml).unwrap_or(0) as f32;
        let cost_scaling = repair.and_then(|r| r.cost_scaling).unwrap_or(0.1);
        let need = ((volume_ml * cost_scaling / 250.0).ceil() as i64).max(1);
        let have = if component_id == 0 {
            0
        } else {
            self.carried
                .iter()
                .filter(|(s, _)| *s == component_id)
                .map(|(_, n)| *n as i64)
                .sum()
        };
        // repair_recipe_difficulty: hardest material's
        // repair_difficulty; 10 when none is defined.
        let difficulty = info
            .map(|it| {
                it.materials
                    .iter()
                    .filter_map(|m| {
                        reg.material(m).and_then(|md| md.repair_difficulty)
                    })
                    .max()
                    .unwrap_or(10)
            })
            .unwrap_or(10);
        // repair_chance (RT_REPAIR): action difficulty is
        // the damage level.
        let skill_id = repair.and_then(|r| r.skill.as_deref()).unwrap_or("");
        let skill = self.player_skill(skill_id) as f32;
        let tool_quality = repair.and_then(|r| r.tool_quality).unwrap_or(0) as f32;
        let total_difficulty = difficulty + DefRegistry::damage_level(self.item_damage(id));
        let mut damage_chance = (total_difficulty as f32
            - skill
            - (tool_quality + self.player_stats.dexterity as f32) / 5.0)
            / 100.0;
        damage_chance = damage_chance.clamp(0.0, 1.0);
        let mut success =
            (10.0 + 2.0 * skill - 2.0 * total_difficulty as f32 + tool_quality / 5.0)
                / 100.0;
        success = success.clamp(0.0, 1.0 - damage_chance);
        RepairEval {
            component_id,
            component_name,
            have,
            need,
            difficulty,
            success,
            damage_chance,
            skill_id: skill_id.to_string(),
            skill_level: skill as i32,
        }
    }

    /// Why `tool_id` cannot repair `id`, in CDDA's
    /// `can_repair_target` order with its messages, or
    /// None when an attempt may proceed. The one addition
    /// is the zero-success-chance refusal: CDDA lets the
    /// attempt roll and fail damagingly ("beyond your
    /// current level of expertise"); the bounded FULL loop
    /// refuses up front with that line plus the numbers,
    /// so a hopeless repair never silently eats time.
    pub fn repair_refusal(
        &self,
        reg: &DefRegistry,
        tool_id: u32,
        id: u32,
    ) -> Option<String> {
        let tool_name = Self::item_display_name(reg, tool_id);
        let name = Self::item_display_name(reg, id);
        let repair = reg
            .def_by_id(Kind::Item, tool_id)
            .and_then(|d| d.item.as_ref())
            .and_then(|it| it.repair.as_ref());
        let Some(repair) = repair else {
            return Some(format!("You cannot repair items with the {tool_name}."));
        };
        if !self.carried.iter().any(|(s, _)| *s == tool_id) {
            return Some(format!("You do not have the {tool_name}."));
        }
        if !self.carried.iter().any(|(s, _)| *s == id) {
            return Some("You do not have that item!".to_string());
        }
        let info = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref());
        if info.is_some_and(|it| it.gun.is_some()) {
            return Some("That requires gunsmithing tools.".to_string());
        }
        if !Self::repairable_type(reg, id) {
            return Some("You cannot repair this type of item.".to_string());
        }
        // The component item itself cannot be repaired by
        // the tool that consumes it (can_repair_target).
        let sid = reg.string_of(Kind::Item, id).unwrap_or("");
        if repair.materials.iter().any(|m| {
            reg.material(m)
                .and_then(|md| md.repaired_with.as_deref())
                == Some(sid)
        }) {
            return Some(
                "This can be used to repair other items, not itself.".to_string(),
            );
        }
        if !self.repair_material_match(reg, tool_id, id) {
            let mats: Vec<String> = repair
                .materials
                .iter()
                .map(|m| {
                    let mat_name = reg
                        .material(m)
                        .and_then(|md| md.name.clone())
                        .unwrap_or_else(|| m.clone());
                    match reg.material(m).and_then(|md| md.repaired_with.as_deref()) {
                        Some(comp) => format!(
                            "{mat_name} (repaired using {})",
                            Self::item_display_name(reg, reg.id_of(Kind::Item, comp))
                        ),
                        None => mat_name,
                    }
                })
                .collect();
            return Some(format!(
                "Your {name} is not made of any of: {}",
                mats.join(", ")
            ));
        }
        if self.item_damage(id) <= 0 {
            return Some(format!(
                "You cannot improve your {name} any more this way."
            ));
        }
        let eval = self.repair_eval(reg, tool_id, id);
        if eval.component_id == 0 || eval.have < eval.need {
            return Some(format!(
                "You don't have enough clean {} to do that.  Have: {}, need: {}",
                eval.component_name, eval.have, eval.need
            ));
        }
        if eval.success <= 0.0 {
            return Some(format!(
                "It seems working on your {name} is just beyond your current level of expertise. ({} {}, difficulty {})",
                eval.skill_id, eval.skill_level, eval.difficulty
            ));
        }
        None
    }

    /// Execute a repair (the centralized dispatcher behind
    /// the selector confirm and any future Modern entry):
    /// CDDA's FULL repeat loop, bounded. Returns the
    /// elapsed seconds the caller spends as the turn, or
    /// None when refused (the refusal is logged; no time
    /// passes). Each attempt costs the tool's move_cost
    /// (100 moves = 1 second); each success consumes the
    /// component need and removes one damage step (1000);
    /// a damaging failure adds one step (destroying at the
    /// ceiling) and stops.
    /// M2 unified inventory: the repair offer for a
    /// carried item — the same evaluation the Classic
    /// selector runs, presented in the detail pane.
    /// None = undamaged or not repairable (no button).
    /// A refusal offer names the missing tool/material/
    /// skill honestly instead of a dead button.
    /// Repair method word from the tool's
    /// `item_action_type` (M2b button label).
    fn repair_method(reg: &DefRegistry, tool_id: u32) -> String {
        match reg
            .def_by_id(Kind::Item, tool_id)
            .and_then(|d| d.item.as_ref())
            .and_then(|it| it.repair.as_ref())
            .and_then(|r| r.item_action_type.as_deref())
        {
            Some("repair_fabric") => "sew".to_string(),
            Some("repair_metal") => "weld".to_string(),
            _ => "repair".to_string(),
        }
    }

    pub fn repair_offer_for(
        &self,
        reg: &DefRegistry,
        target_id: u32,
    ) -> Option<crate::ui::RepairOffer> {
        if self.item_damage(target_id) <= 0
            || !Self::repairable_type(reg, target_id)
        {
            return None;
        }
        let mut best: Option<crate::ui::RepairOffer> = None;
        for &(tool_id, _) in &self.carried {
            if reg
                .def_by_id(Kind::Item, tool_id)
                .and_then(|d| d.item.as_ref())
                .and_then(|it| it.repair.as_ref())
                .is_none()
                || !self.repair_material_match(reg, tool_id, target_id)
            {
                continue;
            }
            let eval = self.repair_eval(reg, tool_id, target_id);
            let offer = crate::ui::RepairOffer {
                method: Self::repair_method(reg, tool_id),
                tool_id,
                tool_name: Self::item_display_name(reg, tool_id),
                skill: eval.skill_id.clone(),
                component_name: Self::item_display_name(reg, eval.component_id),
                have: eval.have,
                need: eval.need,
                refusal: self.repair_refusal(reg, tool_id, target_id),
            };
            if offer.refusal.is_none() {
                return Some(offer);
            }
            if best.is_none() {
                best = Some(offer);
            }
        }
        if best.is_some() {
            return best;
        }
        // No matching tool carried: name one from the defs
        // that could repair this item (requirement line).
        for def in reg.defs() {
            if def.kind != Kind::Item as i64
                || def.item.as_ref().and_then(|it| it.repair.as_ref()).is_none()
                || !self.repair_material_match(reg, def.id, target_id)
            {
                continue;
            }
            let eval = self.repair_eval(reg, def.id, target_id);
            return Some(crate::ui::RepairOffer {
                method: Self::repair_method(reg, def.id),
                tool_id: def.id,
                tool_name: Self::item_display_name(reg, def.id),
                skill: eval.skill_id.clone(),
                component_name: Self::item_display_name(reg, eval.component_id),
                have: eval.have,
                need: eval.need,
                refusal: Some(format!(
                    "You need a {} to repair this.",
                    Self::item_display_name(reg, def.id)
                )),
            });
        }
        None
    }

    pub fn execute_repair(
        &mut self,
        reg: &DefRegistry,
        tool_id: u32,
        id: u32,
    ) -> Option<i64> {
        if let Some(refusal) = self.repair_refusal(reg, tool_id, id) {
            self.log(refusal);
            return None;
        }
        let name = Self::item_display_name(reg, id);
        let move_cost = reg
            .def_by_id(Kind::Item, tool_id)
            .and_then(|d| d.item.as_ref())
            .and_then(|it| it.repair.as_ref())
            .and_then(|r| r.move_cost)
            .unwrap_or(500);
        let attempt_seconds = ((move_cost as i64) / 100).max(1);
        let mut seconds: i64 = 0;
        // Attempt cap: CDDA's activity is interruptible;
        // the bounded loop caps at 500 attempts so a
        // near-zero success chance cannot eat a day.
        for _ in 0..500 {
            if self.item_damage(id) <= 0 {
                break;
            }
            let eval = self.repair_eval(reg, tool_id, id);
            if eval.success <= 0.0 {
                self.log(format!(
                    "It seems working on your {name} is just beyond your current level of expertise."
                ));
                break;
            }
            if eval.have < eval.need {
                self.log(format!(
                    "You don't have enough clean {} to do that.  Have: {}, need: {}",
                    eval.component_name, eval.have, eval.need
                ));
                break;
            }
            seconds += attempt_seconds;
            let roll = (self.rng.next_u64() % 1_000_000) as f32 / 1_000_000.0;
            if roll > 1.0 - eval.damage_chance {
                // Damaging failure (repair_item_actor::repair).
                let before = DefRegistry::damage_indicator(self.item_damage(id));
                let destroyed =
                    self.mod_item_damage(reg, id, crate::defs::ITEM_DAMAGE_STEP);
                if destroyed {
                    self.log(format!("You damage your {name}!  You destroy it!"));
                } else {
                    let after =
                        DefRegistry::damage_indicator(self.item_damage(id));
                    self.log(format!(
                        "You damage your {name}!  ( {before}-> {after})"
                    ));
                }
                break;
            }
            if roll < eval.success {
                let before = DefRegistry::damage_indicator(self.item_damage(id));
                for _ in 0..eval.need {
                    self.carried_remove_one(eval.component_id);
                }
                self.prune_designations();
                self.mod_item_damage(reg, id, -crate::defs::ITEM_DAMAGE_STEP);
                let after = DefRegistry::damage_indicator(self.item_damage(id));
                if self.item_damage(id) > 0 {
                    self.log(format!(
                        "You repair your {name}!  ( {before}-> {after})"
                    ));
                } else {
                    self.log(format!(
                        "You repair your {name} completely!  ( {before}-> {after})"
                    ));
                }
            }
            // Neutral attempt: time passes, nothing changes
            // (CDDA retries silently in the activity).
        }
        Some(seconds.max(attempt_seconds))
    }

    /// The wait/sleep picker's entries (Lane M2): CDDA's
    /// `wait` popup (handle_action.cpp) — the fixed
    /// durations ('1'..'8') and the diurnal entries resolved
    /// against the sim's clock and sun model
    /// (`sunrise_sunset_sec`, the same model the environment
    /// uses): 'd' till daylight (next sunrise), 'n' till
    /// noon, 'k' till night (next sunset), 'm' till
    /// midnight. Upstream's weather-change and stamina
    /// entries are NOT offered: the sim has no weather-change
    /// forecast or stamina model to wait on honestly
    /// (declared in docs §3.2).
    pub fn wait_entry_list(&self) -> Vec<crate::ui::WaitEntry> {
        let e = |key: char, label: &str, seconds: i64| crate::ui::WaitEntry {
            key,
            label: label.to_string(),
            seconds,
        };
        let mut out = vec![
            e('1', "Wait 20 seconds", 20),
            e('2', "Wait 1 minute", 60),
            e('3', "Wait 5 minutes", 300),
            e('4', "Wait 30 minutes", 1800),
            e('5', "Wait 1 hour", 3600),
            e('6', "Wait 2 hours", 7200),
            e('7', "Wait 3 hours", 10_800),
            e('8', "Wait 6 hours", 21_600),
        ];
        const DAY: i64 = 86_400;
        let sod = self.game_turn.rem_euclid(DAY);
        let until = |target: i64| {
            if target > sod {
                target - sod
            } else {
                target - sod + DAY
            }
        };
        let (sunrise, sunset) = crate::environment::sunrise_sunset_sec(self.game_turn);
        out.push(e('d', "Wait till daylight", until(sunrise.round() as i64)));
        out.push(e('n', "Wait till noon", until(DAY / 2)));
        out.push(e('k', "Wait till night", until(sunset.round() as i64)));
        out.push(e('m', "Wait till midnight", until(0)));
        out
    }

    /// The wielded stack's item wire id (Lane M2b), or None
    /// for empty hands. A designation over `carried` — see
    /// the field docs.
    pub fn wielded_item(&self) -> Option<u32> {
        self.wielded
    }

    /// The worn set's item wire ids (Lane M2b), in the order
    /// the stacks were worn. Designations over `carried`.
    pub fn worn_items(&self) -> &[u32] {
        &self.worn
    }

    /// Whether the carried stack `id` is currently worn.
    pub fn is_worn(&self, id: u32) -> bool {
        self.worn.contains(&id)
    }

    /// Designate the carried stack `id` as wielded (Lane
    /// M2b). Any previously wielded stack simply loses the
    /// designation — it never left `carried`, so "swaps back
    /// to plain carried" is automatic in this model.
    pub fn set_wielded(&mut self, id: Option<u32>) {
        self.wielded = id;
    }

    /// Swap a worn designation to a transformed kind (live
    /// emitters: worn headlamp turned on).
    pub fn replace_worn(&mut self, from: u32, to: u32) {
        for w in &mut self.worn {
            if *w == from {
                *w = to;
            }
        }
    }

    /// Add the carried stack `id` to the worn set (Lane
    /// M2b); a no-op when it is already worn.
    pub fn set_worn(&mut self, id: u32, on: bool) {
        if on {
            if !self.worn.contains(&id) {
                self.worn.push(id);
            }
        } else {
            self.worn.retain(|&w| w != id);
        }
    }

    /// Move the worn piece at `from` to index `to` in the
    /// worn order (slice 6 MOVE_ARMOR): the real layer
    /// stack order the Sort Armor screen edits. Indices
    /// clamp; a no-op move changes nothing.
    pub fn move_worn(&mut self, from: usize, to: usize) {
        if from >= self.worn.len() || self.worn.is_empty() {
            return;
        }
        let to = to.min(self.worn.len() - 1);
        if from == to {
            return;
        }
        let id = self.worn.remove(from);
        self.worn.insert(to, id);
    }

    /// Insert a just-worn piece at a worn-order position
    /// (slice 6 EQUIP_ARMOR_HERE): wear normally appends
    /// (outermost); here the piece is spliced at `index`
    /// (clamped), shifting outer pieces out.
    pub fn insert_worn_at(&mut self, id: u32, index: usize) {
        self.worn.retain(|&w| w != id);
        let index = index.min(self.worn.len());
        self.worn.insert(index, id);
    }

    /// Stable-sort the worn order by a rank key (slice 6
    /// SORT_ARMOR natural layer order; the dispatcher
    /// supplies def layer ranks).
    pub fn sort_worn_by_rank(&mut self, rank: impl Fn(u32) -> i32) {
        self.worn.sort_by_key(|&id| rank(id));
    }

    /// TOGGLE_CLOTH state for a worn piece (slice 6).
    pub fn worn_hidden(&self, id: u32) -> bool {
        self.worn_hidden.contains(&id)
    }
    pub fn set_worn_hidden(&mut self, id: u32, hidden: bool) {
        if hidden {
            self.worn_hidden.insert(id);
        } else {
            self.worn_hidden.remove(&id);
        }
    }

    /// CHANGE_SIDE state (slice 6): true when the piece
    /// was flipped to the opposite side.
    pub fn worn_side_flipped(&self, id: u32) -> bool {
        self.worn_side_flipped.contains(&id)
    }
    pub fn set_worn_side_flipped(&mut self, id: u32, flipped: bool) {
        if flipped {
            self.worn_side_flipped.insert(id);
        } else {
            self.worn_side_flipped.remove(&id);
        }
    }

    /// ASSIGN_INVLETS letter for an item kind (slice 6).
    pub fn item_invlet(&self, id: u32) -> Option<char> {
        self.item_invlets.get(&id).copied()
    }
    pub fn set_item_invlet(&mut self, id: u32, invlet: Option<char>) {
        match invlet {
            Some(c) => {
                self.item_invlets.insert(id, c);
            }
            None => {
                self.item_invlets.remove(&id);
            }
        }
    }

    /// Drop designations whose stack has left `carried`
    /// (Lane M2b): a designation lives exactly as long as
    /// its stack. Called after every carried mutation in
    /// rules.rs (drop / consume / apply / throw /
    /// disassemble funnels), so dropping the wielded stack's
    /// last unit unwields and emptying a worn stack unwears.
    pub fn prune_designations(&mut self) {
        if let Some(id) = self.wielded {
            if !self.carried.iter().any(|(s, _)| *s == id) {
                self.wielded = None;
            }
        }
        self.worn.retain(|id| self.carried.iter().any(|(s, _)| s == id));
    }

    /// Raw condition damage of the carried stack `id`
    /// (slice 2b; 0 = undamaged / unknown).
    pub fn item_damage(&self, id: u32) -> i32 {
        self.item_damage.get(&id).copied().unwrap_or(0)
    }

    /// Set a stack's raw damage, clamped to CDDA's
    /// 0..=4000 (fixture / future-progression write path,
    /// the `set_player_skill` shape).
    pub fn set_item_damage(&mut self, id: u32, damage: i32) {
        let damage = damage.clamp(0, crate::defs::ITEM_DAMAGE_MAX);
        if damage == 0 {
            self.item_damage.remove(&id);
        } else {
            self.item_damage.insert(id, damage);
        }
    }

    /// Apply a raw damage delta to a carried stack
    /// (CDDA `item::mod_damage`): returns true when the
    /// item is destroyed (damage would exceed 4000) — one
    /// unit leaves carried, designations prune, and any
    /// remaining units of the stack start undamaged (the
    /// per-stack model's declared consequence).
    /// UNBREAKABLE items never take damage.
    pub fn mod_item_damage(&mut self, reg: &DefRegistry, id: u32, delta: i32) -> bool {
        let unbreakable = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
            .is_some_and(|it| it.flags.iter().any(|f| f == "UNBREAKABLE"));
        if unbreakable && delta > 0 {
            return false;
        }
        let next = self.item_damage(id) + delta;
        if delta > 0 && next > crate::defs::ITEM_DAMAGE_MAX {
            self.item_damage.remove(&id);
            if self.carried_remove_one(id) {
                self.prune_designations();
            }
            return true;
        }
        self.set_item_damage(id, next);
        false
    }

    /// The first carried stack in list order (S6 drop rule:
    /// drop takes from here).
    pub fn carried_first(&self) -> Option<(u32, u16)> {
        self.carried.first().copied()
    }

    /// Add one unit of `id` to the carried list: merges into
    /// the existing stack of that kind if there is one, else
    /// appends a new stack (S6 pickup).
    pub fn carried_add(&mut self, id: u32) {
        if let Some(stack) = self.carried.iter_mut().find(|(s, _)| *s == id) {
            stack.1 = stack.1.saturating_add(1);
        } else {
            self.carried.push((id, 1));
        }
    }

    /// Remove one unit of `id` from the carried list; the
    /// stack leaves the list when it empties. Returns false
    /// when the player does not carry that kind (S6 drop).
    pub fn carried_remove_one(&mut self, id: u32) -> bool {
        let Some(i) = self.carried.iter().position(|(s, _)| *s == id) else {
            return false;
        };
        self.carried[i].1 -= 1;
        if self.carried[i].1 == 0 {
            self.carried.remove(i);
        }
        true
    }

    // -----------------------------------------------------------------
    // Entity wire derivation: worn/wielded overlay sync.
    // -----------------------------------------------------------------

    /// The player's equipment overlay ids derived from live
    /// worn/wielded state, in CDDA draw order: worn pieces
    /// inner-first (worn order, hidden pieces skipped as
    /// CDDA hides them), then the wielded item last. The
    /// id convention is CDDA's `get_overlay_ids`
    /// (`overlay_<gender>_worn_<item>` /
    /// `overlay_<gender>_wielded_<item>`); the engine
    /// resolves them through the tileset entry table.
    /// Shared by the equipment-screen doll and the
    /// in-world player entity (`entities_wire`) so the two
    /// can never disagree about what the player is wearing.
    fn equipment_overlay_ids(&self, reg: &DefRegistry, gender: &str) -> Vec<String> {
        let mut ids = Vec::new();
        for &id in self.worn_items() {
            if self.worn_hidden(id) {
                continue;
            }
            if let Some(sid) = reg.string_of(Kind::Item, id) {
                ids.push(format!("overlay_{gender}_worn_{sid}"));
            }
        }
        if let Some(id) = self.wielded_item() {
            if let Some(sid) = reg.string_of(Kind::Item, id) {
                ids.push(format!("overlay_{gender}_wielded_{sid}"));
            }
        }
        ids
    }

    /// True for an overlay id in the equipment family
    /// (`overlay_*_worn_*` / `overlay_*_wielded_*`, any
    /// gender prefix including the genderless
    /// `overlay_worn_*`): these come from live equipment
    /// state only, never from scene authoring.
    fn is_equipment_overlay_id(id: &str) -> bool {
        id.starts_with("overlay_") && (id.contains("_worn_") || id.contains("_wielded_"))
    }

    /// All entities in wire form, in store order — the
    /// `vehicles_wire` shape. The store itself keeps only
    /// scene-authored overlays; the wire form derives the
    /// PLAYER entity's overlays per send: authored
    /// non-equipment overlays first (mutation/effect
    /// stand-ins like `mut_base`, which precede worn gear
    /// in CDDA's overlay order), then the worn+wielded ids
    /// from live state, gendered by the player sprite
    /// (`player_female` -> `overlay_female_*`, else male).
    /// NPCs/monsters pass through unchanged. Both the
    /// Snapshot builder and the Delta diff/baseline go
    /// through here, so wearing, taking off, hiding, or
    /// wielding shows up as an ordinary entity update.
    pub fn entities_wire(&self, reg: &DefRegistry) -> Vec<EntityT> {
        let mut entities = self.entities.clone();
        if let Some(pid) = self.player_id {
            if let Some(player) = entities.iter_mut().find(|e| e.id == pid) {
                let gender = if player.sprite_id.as_deref() == Some("player_female") {
                    "female"
                } else {
                    "male"
                };
                let mut overlays: Vec<String> = player
                    .overlays
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .filter(|id| !Self::is_equipment_overlay_id(id))
                    .cloned()
                    .collect();
                overlays.extend(self.equipment_overlay_ids(reg, gender));
                player.overlays = if overlays.is_empty() {
                    None
                } else {
                    Some(overlays)
                };
            }
        }
        entities
    }

    // -----------------------------------------------------------------
    // Vehicle store (S6): wire derivation + the mutation APIs
    // the gates drive (the S7 scenario DSL wraps these).
    // -----------------------------------------------------------------

    /// All vehicles in wire form, in store order.
    pub fn vehicles_wire(&self) -> Vec<VehicleT> {
        self.vehicles.iter().map(|v| v.to_wire()).collect()
    }

    /// Declared local light emitters (Addendum 11 live wiring,
    /// Joey option C 2026-12-26): the game side declares what
    /// is lit, the renderer transports it. Sources, in order:
    /// scene [[light]] specs (mock street lights), terrain /
    /// furniture def `light_emitted`, field def per-intensity
    /// emission, vehicle light-class parts when `lights_on`,
    /// and LIGHT_n items carried/worn/wielded or on the
    /// ground (flashlight_on & friends — the transform IS
    /// the on state). Dead lamps declare nothing: their defs
    /// carry no light_emitted. Positions/directions are wire
    /// game space (x east, y south, z up, tiles).
    pub fn emitters_wire(&self, reg: &DefRegistry) -> Vec<proto::LightEmitterT> {
        fn v3f(x: f32, y: f32, z: f32) -> Option<proto::Vec3fT> {
            Some(proto::Vec3fT { x, y, z })
        }
        fn emitter(
            pos: Option<proto::Vec3fT>,
            dir: Option<proto::Vec3fT>,
            half_angle_deg: f32,
            range: f32,
            intensity: f32,
            color: [f32; 3],
            kind: u8,
        ) -> proto::LightEmitterT {
            let mut e = proto::LightEmitterT::default();
            e.pos = pos;
            e.dir = dir;
            e.half_angle_deg = half_angle_deg;
            e.range = range;
            e.intensity = intensity;
            e.color_r = color[0];
            e.color_g = color[1];
            e.color_b = color[2];
            e.kind = kind;
            e
        }
        // Mirror of lighting::intensity_range_for_light_emitted
        // (sim does not depend on the lighting crate; keep the
        // two formulas in sync — ASSISTANT DEFAULTS, Joey's
        // call: intensity clamp(0.55*sqrt(L),0.35,3.2), range
        // clamp(2.2*ln(1+L),3,14)).
        fn map_l(l: f32) -> (f32, f32) {
            let l = l.max(0.0);
            (
                (0.55 * l.sqrt()).clamp(0.35, 3.2),
                (2.2 * (1.0 + l).ln()).clamp(3.0, 14.0),
            )
        }
        fn point(
            pos: [f32; 3],
            down: bool,
            l: f32,
            color: [f32; 3],
            kind: u8,
        ) -> proto::LightEmitterT {
            let (intensity, range) = map_l(l);
            emitter(
                v3f(pos[0], pos[1], pos[2]),
                v3f(0.0, 0.0, if down { -1.0 } else { 1.0 }),
                180.0,
                range,
                intensity,
                color,
                kind,
            )
        }
        // ASSISTANT DEFAULT colours (0.I-1 ter/furn defs carry
        // no light_color): warm white for def/scene sources
        // unless the scene spec says otherwise, lava orange.
        // Tier 1 per-id colours (Joey 2026-12-28; ASSISTANT
        // DEFAULTS awaiting his ratification) so code-3
        // source voxels recolour to the depicted source
        // colour. Values are deepened past the depicted
        // albedo: code-3 recolour is x2.2 unlit, and pale
        // values clip to white in captures (2026-12-28
        // capture loop). Keep in sync with fork
        // voxel_real_adapter.cpp emitter_colour_for_id.
        const WARM: [f32; 3] = [1.0, 0.9, 0.75];
        fn colour_for_id(string_id: &str) -> [f32; 3] {
            match string_id {
                "t_lava" => [0.42, 0.13, 0.03],
                // Ground light floors (ground-stamping
                // quality loop): warm panel, deepened so
                // the x2.2 recolour does not clip white.
                _ if string_id == "t_utility_light"
                    || string_id.ends_with("_olight") =>
                {
                    [0.38, 0.32, 0.22]
                }
                "f_console" => [0.10, 0.85, 0.25],
                "f_alien_tendril" => [0.04, 0.09, 0.32],
                "f_alien_anemone" => [0.03, 0.22, 0.16],
                "f_alien_pod_organ" => [0.07, 0.03, 0.055],
                "f_alien_table" => [0.08, 0.03, 0.04],
                "t_nm_ichor_sh" => [0.30, 0.25, 0.04],
                "f_exodii_lamp" | "f_nl_exodii_lamp" => [0.12, 0.40, 0.18],
                "f_glowingbulb" => [0.15, 0.45, 0.20],
                "f_firefly_terrarium" => [0.35, 0.45, 0.15],
                _ => WARM,
            }
        }
        let mut out: Vec<proto::LightEmitterT> = Vec::new();
        // (c) Scene [[light]] specs: lamp-head height, shining
        // down (the mock street lights).
        for light in &self.lights {
            out.push(point(
                [
                    light.pos[0] as f32 + 0.5,
                    light.pos[1] as f32 + 0.5,
                    light.pos[2] as f32 + 0.85,
                ],
                true,
                light.intensity,
                light.color,
                0,
            ));
        }
        // (a)+(b) Def emission over every tile.
        for block in &self.blocks {
            let o = &block.origin;
            for (i, tile) in block.tiles.iter().enumerate() {
                let tx = o.x + (i % 12) as i32;
                let ty = o.y + (i / 12) as i32;
                let tz = o.z;
                if let Some(d) = reg.def_by_id(Kind::Terrain, tile.terrain) {
                    if d.light_emitted > 0.0 {
                        let color = colour_for_id(&d.string_id);
                        out.push(point(
                            [tx as f32 + 0.5, ty as f32 + 0.5, tz as f32 + 0.15],
                            false,
                            d.light_emitted,
                            color,
                            0,
                        ));
                    }
                }
                if tile.furniture != 0 {
                    if let Some(d) = reg.def_by_id(Kind::Furniture, tile.furniture) {
                        if d.light_emitted > 0.0 {
                            out.push(point(
                                [tx as f32 + 0.5, ty as f32 + 0.5, tz as f32 + 0.7],
                                true,
                                d.light_emitted,
                                colour_for_id(&d.string_id),
                                0,
                            ));
                        }
                    }
                }
                for &(fid, intensity) in &tile.fields {
                    if let Some(d) = reg.def_by_id(Kind::Field, fid) {
                        let lvl = (intensity.max(1) - 1) as usize;
                        if let Some(&l) = d.light_emitted_levels.get(lvl) {
                            if l > 0.0 {
                                // Fire keeps its visibility-lane
                                // colours; other fields warm.
                                let color = if d.string_id.starts_with("fd_fire")
                                    || d.string_id == "fd_incendiary"
                                {
                                    crate::visibility::FIRE_LIGHT_COLOR[lvl.min(2)]
                                } else {
                                    WARM
                                };
                                let is_fire = d.string_id.starts_with("fd_fire")
                                    || d.string_id == "fd_incendiary";
                                out.push(point(
                                    [tx as f32 + 0.5, ty as f32 + 0.5, tz as f32 + 0.4],
                                    false,
                                    l,
                                    color,
                                    // kind 3 = fire field (visibility
                                    // already injects fd_fire itself).
                                    if is_fire { 3 } else { 0 },
                                ));
                            }
                        }
                    }
                }
                // Ground LIGHT_n items (a dropped lit flashlight
                // / torch keeps shining where it lies).
                for &(item, _count) in &tile.items {
                    if let Some(l) = item_light_level(reg, item) {
                        out.push(point(
                            [tx as f32 + 0.5, ty as f32 + 0.5, tz as f32 + 0.25],
                            false,
                            l / 10.0,
                            WARM,
                            2,
                        ));
                    }
                }
            }
        }
        // Vehicle light-class parts, when the switch is on and
        // the part is unbroken. Beam classes cone along the
        // hull facing (face_deg: 0 east, 90 south); overhead
        // classes point down. ASSISTANT DEFAULTS: headlight
        // intensity/range 2.2 / 14 tiles, cone 45° dip -0.02
        // (was 35° / -0.12: Joey 2026-12-26, tree crown in
        // the beam got no light — the circular cone's
        // vertical coverage at close range missed it), wide
        // 55°, overhead mapped from L=20.
        for v in &self.vehicles {
            if !v.lights_on {
                continue;
            }
            let rad = v.face_deg.to_radians();
            let fwd = [rad.cos(), rad.sin()];
            for part in &v.parts {
                if part.is_broken() {
                    continue;
                }
                let Some(d) = reg.def_by_id(Kind::VehiclePart, part.vpart) else {
                    continue;
                };
                let has = |f: &str| d.flags.iter().any(|x| x == f);
                let abs = v.part_abs(part);
                // Origin 0.9 forward of the part centre:
                // outside the part's own voxel, else the RT
                // shadow ray starts inside the car body and
                // the beam is occluded everywhere (capture-
                // verified 2026-12-26; raster is unshadowed
                // and hid it).
                let pos = [
                    abs[0] as f32 + 0.5 + fwd[0] * 0.9,
                    abs[1] as f32 + 0.5 + fwd[1] * 0.9,
                    abs[2] as f32 + 0.5,
                ];
                if has("CONE_LIGHT") || has("WIDE_CONE_LIGHT") {
                    out.push(emitter(
                        v3f(pos[0], pos[1], pos[2]),
                        v3f(fwd[0], fwd[1], -0.02),
                        if has("WIDE_CONE_LIGHT") { 55.0 } else { 45.0 },
                        14.0,
                        2.2,
                        [1.0, 0.85, 0.62],
                        1,
                    ));
                } else if has("CIRCLE_LIGHT")
                    || has("HALF_CIRCLE_LIGHT")
                    || has("DOME_LIGHT")
                    || has("AISLE_LIGHT")
                    || has("ATOMIC_LIGHT")
                {
                    out.push(point(pos, true, 20.0, WARM, 1));
                }
            }
        }
        // Player-carried LIGHT_n items: wielded first (cone
        // along player_dir for flashlight-class), then worn /
        // carried as point sources at the player tile. One
        // emitter per distinct item kind.
        if let Some(p) = self.player_pos() {
            let mut seen: Vec<u32> = Vec::new();
            let mut held: Vec<(u32, bool)> = Vec::new();
            if let Some(w) = self.wielded {
                held.push((w, true));
            }
            for &id in &self.worn {
                held.push((id, false));
            }
            for &(id, _n) in &self.carried {
                held.push((id, false));
            }
            for (id, wielded) in held {
                if seen.contains(&id) {
                    continue;
                }
                seen.push(id);
                let Some(l) = item_light_level(reg, id) else {
                    continue;
                };
                let sid = reg
                    .def_by_id(Kind::Item, id)
                    .map(|d| d.string_id.as_str())
                    .unwrap_or("");
                let cone = wielded && (sid.contains("flashlight") || l >= 200.0);
                if cone {
                    // ASSISTANT DEFAULT: flashlight beam 40°
                    // dip -0.05 (same vertical-coverage fix as
                    // headlights), range 12, intensity mapped
                    // from LIGHT_n/10.
                    let (intensity, _r) = map_l(l / 10.0);
                    out.push(emitter(
                        v3f(p[0] as f32 + 0.5, p[1] as f32 + 0.5, p[2] as f32 + 0.6),
                        v3f(self.player_dir.0 as f32, self.player_dir.1 as f32, -0.05),
                        40.0,
                        12.0,
                        intensity,
                        [1.0, 0.95, 0.85],
                        2,
                    ));
                } else {
                    out.push(point(
                        [p[0] as f32 + 0.5, p[1] as f32 + 0.5, p[2] as f32 + 0.6],
                        true,
                        l / 10.0,
                        WARM,
                        2,
                    ));
                }
            }
        }
        out
    }

    /// Point-approximation light specs for the visibility
    /// recompute: def/vehicle/item emitters join scene lights
    /// + fire in the sim's own lm, so a LIXA floor or a lit
    /// flashlight lights tiles for lit/seen too (game truth),
    /// not just the render. Cone shape is lost here (the
    /// render transport keeps it); intensity is back-mapped
    /// to the game scale the flood expects.
    fn emitter_light_specs(&self, reg: &DefRegistry) -> Vec<LightSpec> {
        self.emitters_wire(reg)
            .iter()
            .filter(|e| e.kind != 3)
            .filter_map(|e| {
                let pos = e.pos.as_ref()?;
                // Scene specs already ride self.lights; skip
                // kind-0 emitters at a scene-light tile to
                // avoid double-counting the mock street lights.
                let tile = [pos.x.floor() as i32, pos.y.floor() as i32, pos.z.floor() as i32];
                if e.kind == 0
                    && self.lights.iter().any(|l| l.pos == tile)
                    && (pos.z.fract() - 0.85).abs() < 0.01
                {
                    return None;
                }
                Some(LightSpec {
                    pos: tile,
                    color: [e.color_r, e.color_g, e.color_b],
                    // Inverse of map_l's intensity leg, floored
                    // so weak sources still register.
                    intensity: ((e.intensity / 0.55).powi(2)).max(1.0),
                })
            })
            .collect()
    }


    /// One vehicle in wire form.
    pub fn vehicle_wire(&self, id: u64) -> Option<VehicleT> {
        self.vehicles.iter().find(|v| v.id == id).map(|v| v.to_wire())
    }

    /// A vehicle's current origin (the mount-(0,0,0) tile).
    pub fn vehicle_origin(&self, id: u64) -> Option<[i32; 3]> {
        self.vehicles.iter().find(|v| v.id == id).map(|v| v.origin)
    }

    /// A vehicle's current facing, the exact stored float.
    pub fn vehicle_face(&self, id: u64) -> Option<f32> {
        self.vehicles.iter().find(|v| v.id == id).map(|v| v.face_deg)
    }

    /// The store index of the part identified by (vpart string
    /// id, mount) on a vehicle — part identity for the
    /// mutation APIs.
    pub fn vehicle_part_index(
        &self,
        reg: &DefRegistry,
        id: u64,
        vpart: &str,
        mount: [i32; 3],
    ) -> Option<usize> {
        let vpart_id = reg.id_of(Kind::VehiclePart, vpart);
        if vpart_id == 0 {
            return None;
        }
        let v = self.vehicles.iter().find(|v| v.id == id)?;
        v.parts
            .iter()
            .position(|p| p.vpart == vpart_id && p.mount == mount)
    }

    /// A vehicle's current speed in vmiph (S9 getter for the
    /// gates / scenario DSL; the motion state is sim-internal).
    pub fn vehicle_velocity(&self, id: u64) -> Option<i32> {
        self.vehicles.iter().find(|v| v.id == id).map(|v| v.velocity)
    }

    /// A vehicle's cruise target in vmiph (S9).
    pub fn vehicle_cruise(&self, id: u64) -> Option<i32> {
        self.vehicles
            .iter()
            .find(|v| v.id == id)
            .map(|v| v.cruise_velocity)
    }

    /// Whether a vehicle's engine is on (S9).
    pub fn vehicle_engine_on(&self, id: u64) -> Option<bool> {
        self.vehicles.iter().find(|v| v.id == id).map(|v| v.engine_on)
    }

    /// A vehicle's steering direction in degrees (S9):
    /// `turn_dir_deg`, which may differ from `face_deg` while
    /// the driver is steering but the hull has not displaced.
    pub fn vehicle_turn_dir(&self, id: u64) -> Option<f32> {
        self.vehicles
            .iter()
            .find(|v| v.id == id)
            .map(|v| v.turn_dir_deg)
    }

    /// The vehicle the player has boarded, if any (S9).
    pub fn player_in_vehicle(&self) -> Option<u64> {
        self.player_vehicle
    }

    /// The vehicle the player is driving, if any (S9).
    pub fn player_controlling(&self) -> Option<u64> {
        self.controlling_vehicle
    }

    /// The (vehicle id, part index) of a part carrying the
    /// string `flag` in its def (S9) on the absolute tile
    /// `pos`, if any — boarding reads `BOARDABLE`, the '^'
    /// control action reads `CONTROLS`. The flags are the
    /// VehiclePart defs' JSON flag strings, carried by the
    /// importer since S9 (kind 6 `flags`).
    pub fn vehicle_part_with_flag_at(
        &self,
        reg: &DefRegistry,
        pos: [i32; 3],
        flag: &str,
    ) -> Option<(u64, usize)> {
        for v in &self.vehicles {
            for (i, p) in v.parts.iter().enumerate() {
                if v.part_abs(p) != pos {
                    continue;
                }
                let has = reg
                    .def_by_id(Kind::VehiclePart, p.vpart)
                    .is_some_and(|d| d.flags.iter().any(|f| f == flag));
                if has {
                    return Some((v.id, i));
                }
            }
        }
        None
    }

    /// The (vehicle id, part index) occupying an absolute
    /// tile, if any — bash scoping and passability read this.
    pub fn vehicle_part_at(&self, pos: [i32; 3]) -> Option<(u64, usize)> {
        for v in &self.vehicles {
            for (i, p) in v.parts.iter().enumerate() {
                if v.part_abs(p) == pos {
                    return Some((v.id, i));
                }
            }
        }
        None
    }

    /// Damage a part by `amount` REAL hit points (vehicle
    /// editing slice 1: pre-slice-1 this subtracted from
    /// the 0-255 `hp_frac` scale; the scenario DSL's
    /// `amount` now means HP against the part's durability,
    /// upstream's own unit). Saturating; at 0 the broken
    /// flag sets — `vehicle_part::is_broken()` (hp == 0).
    /// The change rides the next flush's Delta as a
    /// wholesale vehicle update.
    pub fn damage_vehicle_part(&mut self, id: u64, part_index: usize, amount: u8) -> bool {
        let Some(v) = self.vehicles.iter_mut().find(|v| v.id == id) else {
            return false;
        };
        let Some(p) = v.parts.get_mut(part_index) else {
            return false;
        };
        p.hp = (p.hp - amount as i32).max(0);
        if p.hp == 0 {
            p.flags |= VPART_FLAG_BROKEN;
        }
        true
    }

    /// Remove a part from the store: it leaves the wire on the
    /// next flush (the vehicle update no longer lists it).
    pub fn remove_vehicle_part(&mut self, id: u64, part_index: usize) -> bool {
        let Some(v) = self.vehicles.iter_mut().find(|v| v.id == id) else {
            return false;
        };
        if part_index >= v.parts.len() {
            return false;
        }
        v.parts.remove(part_index);
        true
    }

    /// Move a vehicle rigidly: the origin shifts and every
    /// part's absolute position follows (derived).
    pub fn translate_vehicle(&mut self, id: u64, delta: [i32; 3]) -> bool {
        let Some(v) = self.vehicles.iter_mut().find(|v| v.id == id) else {
            return false;
        };
        v.origin = [
            v.origin[0] + delta[0],
            v.origin[1] + delta[1],
            v.origin[2] + delta[2],
        ];
        true
    }

    /// Set a vehicle's facing: the exact float is stored
    /// verbatim (never quantised); part absolutes follow
    /// through [`vehicle_precalc`] on the next derivation.
    pub fn set_vehicle_face(&mut self, id: u64, face_deg: f32) -> bool {
        let Some(v) = self.vehicles.iter_mut().find(|v| v.id == id) else {
            return false;
        };
        v.face_deg = face_deg;
        true
    }

    /// The UI store handle (readers/tests attach through this;
    /// the server swaps in a file store — fetch the handle
    /// after any attach/resize).
    pub fn ui_store(&self) -> &UiShmStore {
        self.ui.store()
    }

    /// The current UI cell grid (the frame's text source).
    pub fn ui_grid(&self) -> &CellGrid {
        self.ui.grid()
    }

    /// The current UI state.
    pub fn ui_state(&self) -> UiState {
        self.ui.state()
    }

    /// The vehicle-interact session, when open (slice 1).
    pub fn veh_edit_session(&self) -> Option<&crate::veh_edit::VehEditSession> {
        self.ui.veh_edit_session()
    }

    /// The shared vehicle-editing view model for the open
    /// session (slice 1); None when no session is open or
    /// its vehicle is gone.
    pub fn veh_edit_view(&self, reg: &DefRegistry) -> Option<crate::veh_edit::VehEditView> {
        let session = self.ui.veh_edit_session()?;
        self.veh_edit_view_for(reg, session.vehicle_id, session.cursor_mount)
    }

    /// The view model for a vehicle at a cursor mount,
    /// independent of any open session (gate/helper entry;
    /// the session path above is the live one).
    pub fn veh_edit_view_for(
        &self,
        reg: &DefRegistry,
        vehicle_id: u64,
        cursor_mount: [i32; 3],
    ) -> Option<crate::veh_edit::VehEditView> {
        let vehicle = self.vehicles.iter().find(|v| v.id == vehicle_id)?;
        let selected = self
            .ui
            .veh_edit_session()
            .filter(|s| s.vehicle_id == vehicle_id && s.cursor_mount == cursor_mount)
            .map(|s| s.selected)
            .unwrap_or(0);
        let (have, qualities, _too_dark) = self.craft_view_data(reg);
        Some(crate::veh_edit::build_view(
            reg,
            vehicle,
            cursor_mount,
            selected,
            &self.player_skills,
            &have,
            &qualities,
            self.controlling_vehicle == Some(vehicle_id),
            self.ui
                .veh_edit_session()
                .filter(|s| s.vehicle_id == vehicle_id),
        ))
    }

    /// The most recent PickResult received, if any.
    pub fn last_pick(&self) -> Option<&PickResultT> {
        self.last_pick.as_ref()
    }

    /// Append a neutral message to the log (Lane P6).
    pub fn log(&mut self, text: impl Into<String>) {
        self.log_class(text, MsgClass::Neutral);
    }

    /// Append a classed message to the log, with CDDA's
    /// coalescing (0.I-1 Messages::add_msg: the same text
    /// and type as the previous message, arriving within
    /// 3 turns, increments its count and refreshes its
    /// timestamp instead of appending a new record).
    pub fn log_class(&mut self, text: impl Into<String>, class: MsgClass) {
        let text = text.into();
        self.log_entry(
            class,
            MsgCategory::System,
            false,
            vec![LogSegment::plain(text)],
        );
    }

    /// Append a structured message (HUD redesign, mockup
    /// 03): category + combat flag + coloured segments.
    /// The plain text Classic shows is the segments
    /// concatenated — one source, two renderers.
    /// Coalescing matches `log_class` (same text+class
    /// within 3 turns bumps the count).
    pub fn log_entry(
        &mut self,
        class: MsgClass,
        category: MsgCategory,
        combat: bool,
        segments: Vec<LogSegment>,
    ) {
        let text: String = segments.iter().map(|s| s.text.as_str()).collect();
        let turn = self.game_turn;
        if let Some(last) = self.messages.last_mut() {
            if last.text == text && last.class == class && turn - last.turn <= 3 {
                last.count += 1;
                last.turn = turn;
                return;
            }
        }
        self.messages.push(LogMessage {
            turn,
            class,
            text,
            count: 1,
            category,
            combat,
            segments,
        });
    }

    /// "You {verb} the {item}." as a structured entry:
    /// player span cyan, item span gold (mockup 03).
    /// `category` is Item for handling, PlayerAction for
    /// use/craft/fire/throw; `combat` marks fire/throw
    /// for the COMBAT tab.
    pub fn log_you_item(
        &mut self,
        verb: &str,
        item: &str,
        category: MsgCategory,
        combat: bool,
    ) {
        self.log_entry(
            MsgClass::Neutral,
            category,
            combat,
            vec![
                LogSegment::new("You", MsgSegKind::Player),
                LogSegment::plain(format!(" {verb} the ")),
                LogSegment::new(item.to_string(), MsgSegKind::Item),
                LogSegment::plain("."),
            ],
        );
    }

    /// Display name of a creature entity (its monster
    /// def's name), for combat log lines.
    pub fn entity_display_name(&self, reg: &DefRegistry, id: u64) -> String {
        // Slice 11: an NPC reads by its own name everywhere
        // a creature name is shown.
        if let Some(npc) = self.npcs.get(id) {
            return npc.name.clone();
        }
        self.entities
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| reg.def_by_id(Kind::Monster, e.type_def))
            .map(|d| def_display_name(Some(d), d.id))
            .unwrap_or_else(|| "creature".to_string())
    }

    /// Faction display name by id (factions.rs seed);
    /// unknown ids read as themselves.
    pub fn faction_display_name(&self, id: &str) -> String {
        self.factions
            .get(id)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| id.to_string())
    }

    /// Combat log: the player dealt `damage` to a
    /// creature (bump/throw/fire hit), plus the kill
    /// line when it died. CDDA logs these lines; the
    /// sim previously dealt the damage silently.
    /// `name` is captured by the caller BEFORE the
    /// damage lands: a kill removes the entity, so the
    /// name is unrecoverable afterwards.
    pub fn log_player_hit(&mut self, name: &str, damage: i32, killed: bool) {
        let name = name.to_string();
        self.log_entry(
            MsgClass::Good,
            MsgCategory::DamageDealt,
            true,
            vec![
                LogSegment::new("You", MsgSegKind::Player),
                LogSegment::plain(" hit the "),
                LogSegment::new(name.clone(), MsgSegKind::Enemy),
                LogSegment::plain(" for "),
                LogSegment::new(damage.to_string(), MsgSegKind::DamageDealt),
                LogSegment::plain(" damage."),
            ],
        );
        if killed {
            // Slice 5 diary/kill-tracker hook: CDDA counts
            // avatar/follower kills only (kill_tracker.cpp
            // notify); every player-damage path funnels
            // through here, so this is the one seam.
            self.diary.record_kill(self.game_turn, &name);
            self.log_entry(
                MsgClass::Good,
                MsgCategory::Kill,
                true,
                vec![
                    LogSegment::new("You", MsgSegKind::Player),
                    LogSegment::plain(" kill the "),
                    LogSegment::new(name, MsgSegKind::Enemy),
                    LogSegment::new("!", MsgSegKind::Kill),
                ],
            );
        }
    }

    /// Combat log: a creature hit the player.
    pub fn log_creature_hit(&mut self, reg: &DefRegistry, attacker: u64, damage: i32) {
        let name = self.entity_display_name(reg, attacker);
        let mut chars = name.chars();
        let name = match chars.next() {
            Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
            None => name,
        };
        self.log_entry(
            MsgClass::Bad,
            MsgCategory::DamageTaken,
            true,
            vec![
                LogSegment::new(name, MsgSegKind::Enemy),
                LogSegment::plain(" hits "),
                LogSegment::new("you", MsgSegKind::Player),
                LogSegment::plain(" for "),
                LogSegment::new(damage.to_string(), MsgSegKind::DamageTaken),
                LogSegment::plain(" damage."),
            ],
        );
    }

    /// CDDA's time-of-day stamp for a calendar turn
    /// (calendar::to_string_time_of_day: 12-hour clock,
    /// "8:01:03AM"). The log dialog's timestamp column.
    pub fn time_of_day(turn: i64) -> String {
        let secs = turn.rem_euclid(86_400);
        let (h24, min, sec) = (secs / 3600, (secs % 3600) / 60, secs % 60);
        let (h12, ampm) = match h24 {
            0 => (12, "AM"),
            1..=11 => (h24, "AM"),
            12 => (12, "PM"),
            _ => (h24 - 12, "PM"),
        };
        format!("{h12}:{min:02}:{sec:02}{ampm}")
    }

    /// ListItems data (Classic-menus slice 1): visible
    /// ground stacks and visible creatures within
    /// MAX_VIEW_DISTANCE (60) on the player's level —
    /// CDDA `list_items_monsters` searches the reality
    /// bubble and verifies visibility per entry
    /// (game.cpp); the sim's visibility cache is that
    /// verification. Real state only.
    pub fn nearby_list_entries(
        &self,
        reg: &DefRegistry,
    ) -> (Vec<crate::ui::UiListEntry>, Vec<crate::ui::UiListEntry>) {
        let Some(player) = self.player_pos() else {
            return (Vec::new(), Vec::new());
        };
        let direction = |pos: [i32; 3]| -> String {
            let (dx, dy) = (pos[0] - player[0], pos[1] - player[1]);
            let ns = if dy < 0 {
                "N"
            } else if dy > 0 {
                "S"
            } else {
                ""
            };
            let ew = if dx < 0 {
                "W"
            } else if dx > 0 {
                "E"
            } else {
                ""
            };
            format!("{ns}{ew}")
        };
        let distance = |pos: [i32; 3]| -> i32 {
            (pos[0] - player[0])
                .abs()
                .max((pos[1] - player[1]).abs())
        };
        let mut items = Vec::new();
        for &pos in &self.visible {
            if pos[2] != player[2] || distance(pos) > 60 {
                continue;
            }
            for (id, count) in self.tile_stacks(pos) {
                if id == 0 || count == 0 {
                    continue;
                }
                let row = Self::item_row(reg, id, count);
                items.push(crate::ui::UiListEntry {
                    name: row.name,
                    count,
                    distance: distance(pos),
                    direction: direction(pos),
                    pos,
                    category: row.category,
                    description: row.description,
                    monster: false,
                });
            }
        }
        let mut monsters = Vec::new();
        for e in &self.entities {
            if Some(e.id) == self.player_id {
                continue;
            }
            let Some(pos) = e.pos.as_ref().map(|p| [p.x, p.y, p.z]) else {
                continue;
            };
            if pos[2] != player[2]
                || distance(pos) > 60
                || !self.visible.contains(&pos)
            {
                continue;
            }
            let def = reg.def_by_id(Kind::Monster, e.type_def);
            // Slice 11: NPCs list in the creatures tab with
            // faction + opinion as the description (CDDA's
            // list shows NPCs among the monsters).
            let description = if let Some(npc) = self.npcs.get(e.id) {
                format!(
                    "{} — {}. {}",
                    self.faction_display_name(&npc.faction),
                    npc.attitude.label(),
                    npc.opinion.opinion_text().replace('\n', " ")
                )
            } else {
                def.and_then(|d| d.description.clone())
                    .unwrap_or_default()
            };
            monsters.push(crate::ui::UiListEntry {
                name: self.entity_display_name(reg, e.id),
                count: 1,
                distance: distance(pos),
                direction: direction(pos),
                pos,
                category: String::new(),
                description,
                monster: true,
            });
        }
        (items, monsters)
    }

    /// One advanced-inventory pane's view data (slice 3):
    /// rows for `source` from real state. Ground sources
    /// read tile piles; Around aggregates the 9 tiles
    /// (each row keeps its tile); Worn is the worn subset
    /// of carried; Container is the contents pool;
    /// DraggedVehicle is honestly empty (no dragged
    /// vehicle / vehicle-cargo item model in the sim —
    /// declared; the `d` key refuses before a pane can
    /// select it, this arm is the belt-and-braces empty).
    pub fn adv_pane_view(
        &self,
        reg: &DefRegistry,
        source: crate::ui::AdvSource,
    ) -> crate::ui::AdvPaneView {
        use crate::ui::AdvSource;
        let make_row = |id: u32, n: u16, tile: Option<[i32; 3]>| {
            let mut row = Self::item_row(reg, id, n);
            row.worn = self.is_worn(id);
            row.wielded = self.wielded_item() == Some(id);
            row.damage = self.item_damage(id);
            row.contents_units =
                self.container_contents(id).iter().map(|&(_, c)| c).sum();
            row.auto_pickup = self.auto_pickup_enabled(&row.name.clone());
            crate::ui::AdvRow { row, item: id, tile }
        };
        let (title, rows, used_ml, capacity_ml) = match source {
            AdvSource::Inventory => (
                "Inventory".to_string(),
                self.carried
                    .iter()
                    .map(|&(id, n)| make_row(id, n, None))
                    .collect(),
                self.volume_used_ml(reg),
                Some(self.volume_capacity_ml(reg)),
            ),
            AdvSource::Worn => (
                "Worn Items".to_string(),
                self.carried
                    .iter()
                    .filter(|&&(id, _)| self.is_worn(id))
                    .map(|&(id, n)| make_row(id, n, None))
                    .collect(),
                self.carried
                    .iter()
                    .filter(|&&(id, _)| self.is_worn(id))
                    .map(|&(id, n)| {
                        reg.def_by_id(Kind::Item, id)
                            .and_then(|d| d.item.as_ref())
                            .and_then(|it| it.volume_ml)
                            .unwrap_or(0)
                            * n as u64
                    })
                    .sum(),
                None,
            ),
            AdvSource::Tile(dx, dy) => {
                let tile = self
                    .player_pos()
                    .map(|p| [p[0] + dx, p[1] + dy, p[2]]);
                let stacks = tile.map_or(Vec::new(), |t| self.tile_stacks(t));
                let used: u64 = stacks
                    .iter()
                    .map(|&(id, n)| {
                        reg.def_by_id(Kind::Item, id)
                            .and_then(|d| d.item.as_ref())
                            .and_then(|it| it.volume_ml)
                            .unwrap_or(0)
                            * n as u64
                    })
                    .sum();
                (
                    source.label(),
                    stacks
                        .iter()
                        .map(|&(id, n)| make_row(id, n, tile))
                        .collect(),
                    used,
                    None,
                )
            }
            AdvSource::Around => {
                let mut rows = Vec::new();
                let mut used = 0u64;
                if let Some(p) = self.player_pos() {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let tile = [p[0] + dx, p[1] + dy, p[2]];
                            for (id, n) in self.tile_stacks(tile) {
                                used += reg
                                    .def_by_id(Kind::Item, id)
                                    .and_then(|d| d.item.as_ref())
                                    .and_then(|it| it.volume_ml)
                                    .unwrap_or(0)
                                    * n as u64;
                                rows.push(make_row(id, n, Some(tile)));
                            }
                        }
                    }
                }
                ("Surrounding area".to_string(), rows, used, None)
            }
            AdvSource::Container(id) => (
                format!("Container: {}", Self::item_display_name(reg, id)),
                self.container_contents(id)
                    .iter()
                    .map(|&(cid, n)| make_row(cid, n, None))
                    .collect(),
                self.container_contents_volume_ml(reg, id),
                Some(self.container_pool_capacity_ml(reg, id)),
            ),
            AdvSource::DraggedVehicle => {
                ("Grabbed Vehicle".to_string(), Vec::new(), 0, None)
            }
        };
        crate::ui::AdvPaneView {
            title,
            rows,
            used_ml,
            capacity_ml,
        }
    }

    /// Examine-contents overlay data for container `id`.
    pub fn contents_view(
        &self,
        reg: &DefRegistry,
        id: u32,
    ) -> crate::ui::ContentsView {
        crate::ui::ContentsView {
            title: format!("Contents of {}", Self::item_display_name(reg, id)),
            rows: self
                .container_contents(id)
                .iter()
                .map(|&(cid, n)| {
                    let mut row = Self::item_row(reg, cid, n);
                    row.contents_units = self
                        .container_contents(cid)
                        .iter()
                        .map(|&(_, c)| c)
                        .sum();
                    row.auto_pickup = self.auto_pickup_enabled(&row.name.clone());
                    row
                })
                .collect(),
            used_ml: self.container_contents_volume_ml(reg, id),
            capacity_ml: self.container_pool_capacity_ml(reg, id),
        }
    }

    /// Assemble the render view from world state (plain data —
    /// `crate::ui` never touches the world).
    pub fn ui_view(&self, reg: &DefRegistry) -> UiView {
        let secs = self.game_turn.rem_euclid(86_400);
        let clock = format!(
            "Day {}  {:02}:{:02}",
            self.game_turn.div_euclid(86_400) + 1,
            secs / 3600,
            (secs % 3600) / 60
        );
        // Look data (Lane P5): the tile panel lines and the
        // extended-description tab texts for the look
        // cursor's tile, built in both look states (the
        // description's default tab is chosen from them at
        // open time, while still in LookAround). Lane M2:
        // Targeting aims with the same panel (its tile lines
        // tell the player what they are aiming at), so it
        // builds them too.
        let in_look = matches!(
            self.ui.state(),
            UiState::LookAround | UiState::ExtendedDesc | UiState::Targeting
        );
        let look_lines = if in_look {
            self.look_panel_lines(reg, self.ui.look_cursor())
        } else {
            Vec::new()
        };
        let look_desc = if in_look {
            self.look_descriptions(reg, self.ui.look_cursor())
        } else {
            UiDescTabs::default()
        };
        // The Pickup selector's rows: the FULL stack list of
        // the pile on the player's own tile (Parity P3,
        // D4=A — the pre-P3 view carried only the top stack).
        // Transfer screen: DropAdjacent's right panel is the
        // chosen adjacent tile; every other ground read is
        // the player's own tile (Classic never sets a target).
        let ground_stacks: Vec<(u32, u16)> =
            match self.ui.transfer_target().or_else(|| self.player_pos()) {
                Some(p) => self.tile_stacks(p),
                None => Vec::new(),
            };
        let ground_items: Vec<(String, u16)> = ground_stacks
            .iter()
            .map(|&(id, n)| (Self::item_display_name(reg, id), n))
            .collect();
        let ground_rows: Vec<crate::ui::UiItemRow> = ground_stacks
            .iter()
            .map(|&(id, n)| Self::item_row(reg, id, n))
            .collect();
        let carried_rows: Vec<crate::ui::UiItemRow> = self
            .carried
            .iter()
            .map(|&(id, n)| {
                let mut row = Self::item_row(reg, id, n);
                row.worn = self.is_worn(id);
                row.wielded = self.wielded_item() == Some(id);
                row.damage = self.item_damage(id);
                row.contents_units = self
                    .container_contents(id)
                    .iter()
                    .map(|&(_, n)| n)
                    .sum();
                row.auto_pickup = self.auto_pickup_enabled(&row.name.clone());
                if row.damage > 0 {
                    if let Some(def) = reg.def_by_id(Kind::Item, id) {
                        row.props = reg.item_property_lines(def, row.damage);
                    }
                }
                row
            })
            .collect();
        // Lane M2 view data: the wielded/worn display names
        // (sidebar wield line, worn panes), the verb
        // selector's rows (from the same eligibility
        // computation the confirm path re-runs), the
        // item-action menu's entries, and the wait picker's
        // entries.
        let wielded_name = self
            .wielded_item()
            .map(|id| Self::item_display_name(reg, id));
        let worn_names: Vec<String> = self
            .worn_items()
            .iter()
            .map(|&id| Self::item_display_name(reg, id))
            .collect();
        let verb_rows: Vec<crate::ui::UiItemRow> = if self.ui.state() == UiState::VerbSelect {
            self.verb_eligible(reg, self.ui.verb())
                .iter()
                .map(|&m| {
                    if m < 0 {
                        // The Wield selector's empty-hands
                        // entry: no category (ungrouped lead
                        // row), no measures.
                        crate::ui::UiItemRow {
                            name: "Nothing".to_string(),
                            count: 1,
                            category: String::new(),
                            weight_g: 0,
                            volume_ml: 0,
                            length_mm: 0,
                            description: String::new(),
                            worn: false,
                            wielded: false,
                            item_id: String::new(),
                            materials: Vec::new(),
                            price_cents: None,
                            damage: 0,
                            props: Vec::new(),
                            container_capacity_ml: 0,
                            contents_units: 0,
                            auto_pickup: false,
                        }
                    } else {
                        let (id, n) = self.carried[m as usize];
                        let mut row = Self::item_row(reg, id, n);
                        row.worn = self.is_worn(id);
                        row.wielded = self.wielded_item() == Some(id);
                        row.damage = self.item_damage(id);
                        row
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let action_entries: Vec<crate::ui::ActionEntry> =
            if self.ui.state() == UiState::ItemAction {
                match self.ui.action_source() {
                    Some(src) => self.item_action_entries(reg, src),
                    None => Vec::new(),
                }
            } else if self.ui.state() == UiState::Inventory
                && self.ui.effective_menu_style(crate::ui::MenuId::Inventory)
                    == crate::ui::MenuStyle::Modern
            {
                // Slice 5: the Modern inventory detail pane's
                // verb buttons (grid fallback mirror of the
                // Blitz pane) read the same entries Enter's
                // item-action menu would list for the cursor.
                match self.ui.cursor_source() {
                    Some(src) => self.item_action_entries(reg, src),
                    None => Vec::new(),
                }
            } else {
                Vec::new()
            };
        let wait_entries: Vec<crate::ui::WaitEntry> = if self.ui.state() == UiState::WaitMenu {
            self.wait_entry_list()
        } else {
            Vec::new()
        };
        let player_pos = self.player_pos();
        // Crafting availability inputs (Parity P4), only
        // while the Crafting state is up: item counts by
        // string id over the carried items plus ground piles
        // within CDDA's crafting radius (PICKUP_RANGE = 6,
        // square, same level — upstream's crafting inventory
        // is a radius query, not a 1-tile one). Since Parity
        // P3 (D4=A) the ground side counts EVERY stack on
        // each tile — P4's lossy top-stack caveat is retired.
        let (craft_have, craft_qualities, craft_too_dark) =
            if self.ui.state() == UiState::Crafting {
                self.craft_view_data(reg)
            } else {
                (Default::default(), Default::default(), false)
            };
        let craft_skills = if self.ui.state() == UiState::Crafting {
            self.player_skills.clone()
        } else {
            Default::default()
        };
        // Character data (slice 4): skill universe is the
        // recipe corpus's skill ids (14) plus any seeded
        // skill outside it; worn armor portions from defs.
        let character = {
            let in_character = self.ui.state() == UiState::Character;
            let skills = if in_character {
                // Slice 10: the imported skill table
                // (sort_rank order, displayable skills) is
                // the universe when present; older defs
                // fall back to the recipe corpus ids.
                let mut ids: Vec<String> = reg
                    .skills()
                    .iter()
                    .filter(|k| k.display_category.as_deref() != Some("none"))
                    .map(|k| k.id.clone())
                    .collect();
                if ids.is_empty() {
                    let set: std::collections::BTreeSet<String> = reg
                        .recipes()
                        .iter()
                        .filter_map(|r| r.skill_used.clone())
                        .collect();
                    ids = set.into_iter().collect();
                }
                for id in self.player_skills.keys() {
                    if !ids.contains(id) {
                        ids.push(id.clone());
                    }
                }
                ids.into_iter()
                    .map(|id| {
                        let level = self.player_skill(&id);
                        (id, level)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let worn_armor = if in_character
                || matches!(
                    self.ui.state(),
                    UiState::Medical | UiState::BodyStatus | UiState::SortArmor
                )
            {
                self.worn_items()
                    .iter()
                    .map(|&id| crate::ui::UiWornArmor {
                        name: Self::item_display_name(reg, id),
                        portions: reg
                            .def_by_id(Kind::Item, id)
                            .and_then(|d| d.item.as_ref())
                            .map(|info| {
                                info.armor
                                    .iter()
                                    .map(|p| crate::ui::UiArmorPortion {
                                        covers: p.covers.clone(),
                                        coverage: p.coverage,
                                        encumbrance_min: p.encumbrance_min,
                                        encumbrance_max: p.encumbrance_max,
                                        material_thickness: p.material_thickness,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            crate::ui::UiCharacterView {
                skills,
                worn_armor,
                // Slice 6: names/descriptions resolve from
                // the imported bionic/mutation defs.
                traits: self
                    .player_traits
                    .iter()
                    .map(|t| {
                        let mut t = t.clone();
                        if let Some(def) = reg.mutation(&t.id) {
                            t.name = def.name.clone();
                            if let Some(desc) = &def.description {
                                t.description = desc.clone();
                            }
                        }
                        t
                    })
                    .collect(),
                bionics: self
                    .player_bionics
                    .iter()
                    .map(|b| {
                        let mut b = b.clone();
                        if let Some(def) = reg.bionic(&b.id) {
                            b.name = def.name.clone();
                            if let Some(desc) = &def.description {
                                b.description = desc.clone();
                            }
                        }
                        b
                    })
                    .collect(),
                effects: self.player_effects.clone(),
                proficiencies: self.player_proficiencies.clone(),
                vitals: {
                    // Slice 8: the sidebar Safe line reads
                    // the real safemode option state.
                    let mut v = self.player_vitals;
                    v.safe_mode = self.safemode.enabled;
                    v
                },
                power: self.player_power,
                moon_phase: self.moon_phase().to_string(),
            }
        };
        // Slice 6 targeting panel data.
        let target = if self.ui.state() == UiState::Targeting {
            let cursor = self.ui.look_cursor();
            let (dx, dy) = match player_pos {
                Some(p) => (cursor[0] - p[0], cursor[1] - p[1]),
                None => (0, 0),
            };
            let dist2 = dx * dx + dy * dy;
            let throw_item = self.ui.target_throw().and_then(|src| {
                self.carried.get(src).map(|&(id, _)| Self::item_display_name(reg, id))
            });
            let (gun_name, ammo) = if throw_item.is_none() {
                match self.wielded_item() {
                    Some(wid) => {
                        let gun_ammo: Vec<String> = reg
                            .def_by_id(Kind::Item, wid)
                            .and_then(|d| d.item.as_ref())
                            .and_then(|i| i.gun.as_ref())
                            .map(|g| g.ammo.clone())
                            .unwrap_or_default();
                        let compat: Vec<(u32, u16)> = self
                            .carried
                            .iter()
                            .copied()
                            .filter(|&(aid, _)| {
                                reg.def_by_id(Kind::Item, aid)
                                    .and_then(|d| d.item.as_ref())
                                    .is_some_and(|ai| {
                                        let t = ai
                                            .ammo
                                            .as_ref()
                                            .and_then(|a| a.ammo_type.as_deref())
                                            .or(ai.ammo_type.as_deref());
                                        t.is_some_and(|t| gun_ammo.iter().any(|g| g == t))
                                    })
                            })
                            .collect();
                        let selected_id = self
                            .selected_ammo
                            .filter(|id| compat.iter().any(|&(aid, _)| aid == *id))
                            .or_else(|| compat.first().map(|&(aid, _)| aid));
                        (
                            Some(Self::item_display_name(reg, wid)),
                            compat
                                .iter()
                                .map(|&(aid, n)| {
                                    (
                                        Self::item_display_name(reg, aid),
                                        n,
                                        Some(aid) == selected_id,
                                    )
                                })
                                .collect(),
                        )
                    }
                    None => (None, Vec::new()),
                }
            } else {
                (None, Vec::new())
            };
            // Slice 9 aim facts (Classic panel only).
            let aim = if self.ui.target_throw().is_none() {
                let floor = self.aim_floor();
                let recoil = self.aim.recoil;
                let range = (dist2 as f32).sqrt();
                let (regular, careful, precise) = crate::aim::aim_thresholds(floor);
                Some(crate::ui::UiAimView {
                    recoil_word: crate::aim::recoil_word(recoil, floor).to_string(),
                    steadiness_pct: crate::aim::steadiness_pct(recoil, floor),
                    dispersion: recoil,
                    hit_pct: crate::aim::hit_chance_pct(recoil, range),
                    confidence: crate::aim::confidence_label(recoil, range).to_string(),
                    aim_rows: vec![
                        ("Regular".to_string(), 'a', crate::aim::aim_turns_to(recoil, floor, regular) + 1),
                        ("Careful".to_string(), 'c', crate::aim::aim_turns_to(recoil, floor, careful) + 1),
                        ("Precise".to_string(), 'p', crate::aim::aim_turns_to(recoil, floor, precise) + 1),
                    ],
                })
            } else {
                None
            };
            Some(crate::ui::UiTargetView {
                throw_item,
                gun_name,
                ammo,
                mode: if self.fire_burst { "Burst (3)".to_string() } else { "Single".to_string() },
                burst: self.fire_burst,
                distance_tenths: ((dist2 as f32).sqrt() * 10.0).round() as i32,
                max_range: crate::rules::TARGET_MAX_RANGE,
                in_range: dist2 <= crate::rules::TARGET_MAX_RANGE * crate::rules::TARGET_MAX_RANGE,
                targets: self.target_list().len(),
                snap_to_target: self.aim.snap_to_target,
                shifting_view: self.aim.shifting_view,
                aim,
            })
        } else {
            None
        };
        // Slice 2b repair selector data (only while it is
        // up): candidate rows + CDDA's hint line inputs.
        let (repair_rows, repair_tool_name, repair_skill_line) =
            if self.ui.state() == UiState::RepairSelect {
                match self.ui.repair_tool_id() {
                    Some(tool_id) => {
                        let repair = reg
                            .def_by_id(Kind::Item, tool_id)
                            .and_then(|d| d.item.as_ref())
                            .and_then(|it| it.repair.as_ref());
                        let skill_line = repair
                            .and_then(|r| r.skill.as_deref())
                            .map(|skill| {
                                format!(
                                    "Skill used: {skill} ({})",
                                    self.player_skill(skill)
                                )
                            })
                            .unwrap_or_default();
                        (
                            self.repair_candidates(reg, tool_id),
                            Self::item_display_name(reg, tool_id),
                            skill_line,
                        )
                    }
                    None => (Vec::new(), String::new(), String::new()),
                }
            } else {
                (Vec::new(), String::new(), String::new())
            };
        let (nearby_items, nearby_monsters) =
            if self.ui.state() == UiState::ListItems {
                self.nearby_list_entries(reg)
            } else {
                (Vec::new(), Vec::new())
            };
        // Slice 3 advinv panes + contents overlay data.
        let adv_panes = if self.ui.state() == UiState::AdvancedInventory {
            let sources = self.ui.adv_sources();
            [
                self.adv_pane_view(reg, sources[0]),
                self.adv_pane_view(reg, sources[1]),
            ]
        } else {
            Default::default()
        };
        let contents = self
            .ui
            .contents_for()
            .map(|id| self.contents_view(reg, id));
        // M2: repair offer for the unified browse cursor
        // (carried/worn sources only; ground has no
        // per-stack damage model). Publish recomputes
        // after sel_ensure settles the cursor.
        let repair_offer = if self.ui.state() == UiState::Inventory
            && !self.ui.uni_source().is_noncarried()
        {
            self.ui
                .cursor_source()
                .and_then(|src| self.carried.get(src))
                .and_then(|&(id, _)| self.repair_offer_for(reg, id))
        } else {
            None
        };
        // Slice 4 overmap publish (sprite-id view; only
        // built while the Overmap state is up).
        let overmap = if self.ui.state() == UiState::Overmap {
            Some(self.overmap_view(reg))
        } else {
            None
        };
        // Slice 5 view data (only built while the owning
        // state is up; diary view also feeds Scores).
        let missions = if self.ui.state() == UiState::Missions {
            self.missions
                .missions
                .iter()
                .map(|m| crate::ui::UiMission {
                    id: m.id,
                    name: m.name.clone(),
                    description: m.description.clone(),
                    origin: m.origin.clone(),
                    faction_name: if m.faction.is_empty() {
                        String::new()
                    } else {
                        self.factions.display_name(&m.faction)
                    },
                    target: m.target.clone(),
                    reward: m.reward.clone(),
                    status: m.status,
                    deadline_label: m.deadline_turn.map(Self::diary_time_label),
                    finished_label: m.finished_turn.map(Self::diary_time_label),
                })
                .collect()
        } else {
            Vec::new()
        };
        let factions = if self.ui.state() == UiState::Factions {
            self.factions
                .known_others()
                .into_iter()
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let diary = if matches!(self.ui.state(), UiState::Diary | UiState::Scores) {
            Some(crate::ui::UiDiary {
                owner: self.name.clone(),
                pages: self
                    .diary
                    .pages
                    .iter()
                    .enumerate()
                    .map(|(i, p)| crate::ui::UiDiaryPage {
                        head: format!(
                            "Entry: {}/{}, {}",
                            i + 1,
                            self.diary.pages.len(),
                            Self::diary_time_label(p.turn)
                        ),
                        date_label: Self::diary_time_label(p.turn),
                        text: p.text.clone(),
                        changes: self.diary.change_lines(i),
                    })
                    .collect(),
                events: self
                    .diary
                    .events
                    .iter()
                    .map(|e| (Self::diary_time_label(e.turn), e.text.clone()))
                    .collect(),
                kills: self.diary.kills.iter().map(|(k, v)| (k.clone(), *v)).collect(),
                total_kills: self.diary.total_kills(),
                crafts: self.diary.crafts,
                missions_completed: self.diary.missions_completed,
                missions_failed: self.diary.missions_failed,
                missions_active: self.missions.count(crate::missions::MissionStatus::Active),
                days_survived: self.game_turn.div_euclid(86_400).max(0),
            })
        } else {
            None
        };
        // Slice 6 rows, built only while their state is up.
        let bionics = if self.ui.state() == UiState::Bionics {
            self.bionic_rows(reg)
        } else {
            Vec::new()
        };
        let bionic_fuel = if self.ui.state() == UiState::Bionics {
            self.bionic_fuel(reg)
        } else {
            Vec::new()
        };
        let mutations = if self.ui.state() == UiState::Mutations {
            self.mutation_rows(reg)
        } else {
            Vec::new()
        };
        let worn_rows = if matches!(
            self.ui.state(),
            UiState::SortArmor | UiState::Medical | UiState::BodyStatus | UiState::Equipment
        ) {
            self.worn_rows(reg)
        } else {
            Vec::new()
        };
        let part_rows = if matches!(
            self.ui.state(),
            UiState::SortArmor | UiState::Medical | UiState::BodyStatus | UiState::Equipment
        ) {
            self.part_rows(reg)
        } else {
            Vec::new()
        };
        let medical_treatments = if matches!(
            self.ui.state(),
            UiState::Medical | UiState::BodyStatus
        ) {
            self.medical_treatments(reg)
        } else {
            Vec::new()
        };
        // Slice 7 rows, built only while their state is up.
        let construction = if self.ui.state() == UiState::Construction {
            self.construction_view(reg)
        } else {
            Default::default()
        };
        let (zones, zone_types) = if self.ui.state() == UiState::Zones {
            (self.zone_rows(reg), self.zone_type_rows(reg))
        } else {
            (Vec::new(), Vec::new())
        };
        let zone_footprint = if self.ui.state() == UiState::Zones {
            self.zone_footprint_view(reg, &zones)
        } else {
            None
        };
        // M4 Adjacent browse rows (surrounding aggregate).
        let adjacent_rows = if self.ui.state() == UiState::Inventory {
            self.adv_pane_view(reg, crate::ui::AdvSource::Around)
                .rows
                .into_iter()
                .map(|r| r.row)
                .collect()
        } else {
            Vec::new()
        };
        // Slice 8 manager data: clones while a manager is
        // up (small state; colors is Ui-owned).
        let managers = if self.ui.state().is_manager() {
            crate::ui::UiManagerView {
                autopickup: self.autopickup.clone(),
                safemode: self.safemode.clone(),
                autonotes: self.autonotes.clone(),
                distractions: self.distractions.clone(),
            }
        } else {
            crate::ui::UiManagerView::default()
        };
        let chargen = self.chargen_view(reg);
        // Slice 12 debug/editmap view data (only while
        // the owning state is up).
        let pick_rows = if self.ui.state() == UiState::DebugPick {
            self.ui
                .pick_purpose()
                .map(|purpose| self.debug_pick_rows(reg, &purpose))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let editmap = if self.ui.state() == UiState::EditMap {
            Some(self.editmap_view(reg))
        } else {
            None
        };
        UiView {
            scene_name: self.name.clone(),
            player_pos,
            player_hp: self
                .player_id
                .and_then(|id| self.entities.iter().find(|e| e.id == id))
                .map(|e| e.hp_frac),
            clock,
            weather: self.weather.preset.to_string(),
            carried: self
                .carried
                .iter()
                .map(|&(id, n)| (Self::item_display_name(reg, id), n))
                .collect(),
            messages: self
                .messages
                .iter()
                .map(|m| UiMessage {
                    time: Self::time_of_day(m.turn),
                    class: m.class,
                    text: m.text.clone(),
                    count: m.count,
                    category: m.category,
                    combat: m.combat,
                    segments: m.segments.clone(),
                })
                .collect(),
            motd: reg.motd().map(str::to_string),
            credits: reg.credits().map(str::to_string),
            title_art: reg.title_art().to_vec(),
            tip: {
                let tips = reg.tips();
                if tips.is_empty() {
                    None
                } else {
                    let day = self.game_turn.div_euclid(86_400).max(0) as usize;
                    Some(tips[day % tips.len()].clone())
                }
            },
            look_lines,
            look_desc,
            ground_items,
            ground_rows,
            carried_rows,
            wielded_name,
            worn_names,
            verb_rows,
            action_entries,
            wait_entries,
            target,
            item_categories: reg
                .item_categories()
                .iter()
                .map(|c| (c.id.clone(), c.name.clone(), c.sort_rank))
                .collect(),
            // Lane P2 sidebar data: all real sim state (see
            // the field docs in ui.rs). The place name is the
            // scene's authored `place` or, failing that, the
            // scene's own name — scenes are authored, so the
            // name is authored data, not an invention.
            place_name: self
                .place_name
                .clone()
                .unwrap_or_else(|| self.name.clone()),
            body_parts: if self.player_id.is_some() {
                Some(self.player_parts)
            } else {
                None
            },
            stats: self.player_stats,
            speed: self.player_speed(reg),
            move_balance: self.move_balance,
            in_vehicle: self.player_vehicle.is_some(),
            carried_weight_g: self.carried_weight_g(reg),
            weight_capacity_g: self.weight_capacity_g(),
            lighting: player_pos.map_or("very dark", |p| lighting_word(self.lit_at(p))),
            minimap: self.minimap_cells(reg),
            craft_have,
            craft_qualities,
            craft_too_dark,
            craft_skills,
            character,
            veh_edit: if self.ui.state() == UiState::VehicleInteract {
                self.veh_edit_view(reg)
            } else {
                None
            },
            nearby_items,
            nearby_monsters,
            repair_rows,
            repair_offer,
            repair_tool_name,
            repair_skill_line,
            volume_used_ml: self.volume_used_ml(reg),
            volume_capacity_ml: self.volume_capacity_ml(reg),
            adv_panes,
            contents,
            overmap,
            missions,
            mission_objective: self.missions.active_objective,
            factions,
            diary,
            bionics,
            bionic_fuel,
            mutations,
            worn_rows,
            part_rows,
            medical_treatments,
            equipment: if self.ui.state() == UiState::Equipment {
                Some(self.equipment_view(reg))
            } else {
                None
            },
            construction,
            zones,
            zone_footprint,
            adjacent_rows,
            zone_types,
            managers,
            chargen,
            player_name: self.player_name.clone(),
            player_profession: reg
                .profession(&self.player_profession)
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            worlds: self
                .world_options
                .as_ref()
                .map(|w| vec![w.name.clone()])
                .unwrap_or_default(),
            chat_entries: if self.ui.state() == crate::ui::UiState::ChatMenu {
                self.chat_entries()
            } else {
                Vec::new()
            },
            chat_select: if self.ui.state() == crate::ui::UiState::ChatSelect {
                self.chat_select
                    .iter()
                    .filter_map(|id| self.npcs.get(*id).map(|n| n.name.clone()))
                    .collect()
            } else {
                Vec::new()
            },
            dialogue: if self.ui.state() == crate::ui::UiState::Dialogue {
                self.dialogue_view()
            } else {
                None
            },
            trade: if self.ui.state() == crate::ui::UiState::Trade {
                self.trade_view(reg)
            } else {
                None
            },
            npc_menu: if self.ui.state() == crate::ui::UiState::NpcMenu {
                self.npc_menu_view()
            } else {
                None
            },
            debug_mode: self.debug.mode,
            debug_filters: self.debug.filters.clone(),
            pick_rows,
            editmap,
        }
    }




    // -----------------------------------------------------
    // Classic-menus slice 6: bionics / mutations /
    // medical / body / sort-armor view rows. The world
    // joins installed entries with the slice-6 def
    // tables; ui.rs renders plain rows.
    // -----------------------------------------------------

    /// Carried heal items for the M3 Medical/Body
    /// treatment buttons: carried stacks whose def
    /// carries a `heal` use action (the same set the
    /// Apply/heal dispatcher accepts), in carried order.
    pub fn medical_treatments(
        &self,
        reg: &DefRegistry,
    ) -> Vec<crate::ui::UiTreatmentRow> {
        self.carried
            .iter()
            .enumerate()
            .filter_map(|(source, &(id, count))| {
                let heal = reg
                    .def_by_id(Kind::Item, id)
                    .and_then(|d| d.item.as_ref())
                    .and_then(|it| it.heal.as_ref())?;
                let mut parts: Vec<String> = Vec::new();
                if let Some(p) = heal.bandages_power {
                    parts.push(format!("bandages power {p}"));
                }
                if let Some(p) = heal.disinfectant_power {
                    parts.push(format!("disinfectant power {p}"));
                }
                if let Some(b) = heal.bleed {
                    parts.push(format!("stops bleeding {b}"));
                }
                if let Some(p) = heal.limb_power {
                    parts.push(format!("heals {p} HP (limb)"));
                }
                Some(crate::ui::UiTreatmentRow {
                    source,
                    id,
                    name: Self::item_display_name(reg, id),
                    count,
                    detail: parts.join(", "),
                })
            })
            .collect()
    }

    /// Bionics rows (install order) joined with defs.
    pub fn bionic_rows(&self, reg: &DefRegistry) -> Vec<crate::ui::UiBionicRow> {
        self.player_bionics
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let def = reg.bionic(&entry.id);
                crate::ui::UiBionicRow {
                    index,
                    id: entry.id.clone(),
                    name: def
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| entry.name.clone()),
                    description: def
                        .and_then(|d| d.description.clone())
                        .unwrap_or_else(|| entry.description.clone()),
                    invlet: entry.invlet,
                    powered: entry.activated,
                    activatable: def.map(|d| d.activatable()).unwrap_or(false),
                    toggled: def.map(|d| d.toggled()).unwrap_or(false),
                    fueled: def.map(|d| d.fueled()).unwrap_or(false),
                    act_j: def.and_then(|d| d.act_cost_j).unwrap_or(0),
                    deact_j: def.and_then(|d| d.deact_cost_j).unwrap_or(0),
                    react_j: def.and_then(|d| d.react_cost_j).unwrap_or(0),
                    trigger_j: def.and_then(|d| d.trigger_cost_j).unwrap_or(0),
                    charge_time_s: def.and_then(|d| d.charge_time_s).unwrap_or(0),
                    capacity_j: def.and_then(|d| d.capacity_j).unwrap_or(0),
                    fuel_options: def
                        .map(|d| d.fuel_options.clone())
                        .unwrap_or_default(),
                    fuel_efficiency: def
                        .and_then(|d| d.fuel_efficiency)
                        .unwrap_or(1.0),
                    show_sprite: entry.show_sprite,
                    safe_fuel: entry.safe_fuel,
                    auto_start: entry.auto_start,
                    faulty: def
                        .map(|d| d.has_flag("BIONIC_FAULTY"))
                        .unwrap_or(false),
                    def_missing: def.is_none(),
                }
            })
            .collect()
    }

    /// Carried fuel units for installed fueled bionics:
    /// (item name, fuel material, units). A carried stack
    /// is fuel when one of its def materials is in an
    /// installed bionic's fuel_options (CDDA
    /// get_bionic_fuels over BIONIC_FUEL_SOURCE items;
    /// bounded: material match, no contents model).
    pub fn bionic_fuel(&self, reg: &DefRegistry) -> Vec<(String, String, u16)> {
        let mut wanted: Vec<String> = Vec::new();
        for entry in &self.player_bionics {
            if let Some(def) = reg.bionic(&entry.id) {
                for opt in &def.fuel_options {
                    if !wanted.contains(opt) {
                        wanted.push(opt.clone());
                    }
                }
            }
        }
        let mut out = Vec::new();
        for &(id, n) in &self.carried {
            let Some(info) = reg.def_by_id(Kind::Item, id).and_then(|d| d.item.as_ref())
            else {
                continue;
            };
            if let Some(mat) = info.materials.iter().find(|m| wanted.contains(m)) {
                out.push((Self::item_display_name(reg, id), mat.clone(), n));
            }
        }
        out
    }

    /// Mutation rows (add order) joined with defs;
    /// player_display=false defs hidden (CDDA).
    pub fn mutation_rows(&self, reg: &DefRegistry) -> Vec<crate::ui::UiMutationRow> {
        self.player_traits
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                reg.mutation(&entry.id)
                    .map(|d| d.player_display)
                    .unwrap_or(true)
            })
            .map(|(index, entry)| {
                let def = reg.mutation(&entry.id);
                crate::ui::UiMutationRow {
                    index,
                    id: entry.id.clone(),
                    name: def
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| entry.name.clone()),
                    description: def
                        .and_then(|d| d.description.clone())
                        .unwrap_or_else(|| entry.description.clone()),
                    invlet: entry.invlet,
                    powered: entry.powered,
                    active: def.map(|d| d.active).unwrap_or(false),
                    cost: def.and_then(|d| d.cost).unwrap_or(0),
                    kcal: def.map(|d| d.kcal).unwrap_or(false),
                    thirst: def.map(|d| d.thirst).unwrap_or(false),
                    sleepiness: def.map(|d| d.sleepiness).unwrap_or(false),
                    mana: def.map(|d| d.mana).unwrap_or(false),
                    cooldown_s: def.and_then(|d| d.cooldown_s).unwrap_or(0),
                    points: def.and_then(|d| d.points),
                    starting_trait: def.map(|d| d.starting_trait).unwrap_or(false),
                    purifiable: def.map(|d| d.purifiable).unwrap_or(true),
                    show_sprite: entry.show_sprite,
                    def_missing: def.is_none(),
                    categories: def
                        .map(|d| d.category.clone())
                        .unwrap_or_default(),
                }
            })
            .collect()
    }

    /// Worn rows in worn order (slice 6), with effective
    /// covers (CHANGE_SIDE flip applied).
    pub fn worn_rows(&self, reg: &DefRegistry) -> Vec<crate::ui::UiWornRow> {
        self.worn_items()
            .iter()
            .map(|&id| {
                let def = reg.def_by_id(Kind::Item, id);
                let info = def.and_then(|d| d.item.as_ref());
                let flipped = self.worn_side_flipped(id);
                let mut covers: Vec<String> = Vec::new();
                if let Some(info) = info {
                    for portion in &info.armor {
                        for cover in &portion.covers {
                            let cover = if flipped {
                                match cover.as_str() {
                                    "arm_l" => "arm_r",
                                    "arm_r" => "arm_l",
                                    "leg_l" => "leg_r",
                                    "leg_r" => "leg_l",
                                    "hand_l" => "hand_r",
                                    "hand_r" => "hand_l",
                                    "foot_l" => "foot_r",
                                    "foot_r" => "foot_l",
                                    other => other,
                                }
                                .to_string()
                            } else {
                                cover.clone()
                            };
                            if !covers.contains(&cover) {
                                covers.push(cover);
                            }
                        }
                    }
                }
                let sided = (covers.iter().any(|c| c == "arm_l")
                    != covers.iter().any(|c| c == "arm_r"))
                    || (covers.iter().any(|c| c == "leg_l")
                        != covers.iter().any(|c| c == "leg_r"));
                let layers = info.map(|i| i.layers.clone()).unwrap_or_default();
                let layer_rank = layers
                    .iter()
                    .map(|l| crate::defs::layer_rank(l))
                    .max()
                    .unwrap_or(2);
                crate::ui::UiWornRow {
                    id,
                    string_id: def
                        .map(|d| d.string_id.clone())
                        .unwrap_or_default(),
                    name: Self::item_display_name(reg, id),
                    layers,
                    layer_rank,
                    covers,
                    hidden: self.worn_hidden(id),
                    side_flipped: flipped,
                    sided,
                    invlet: self.item_invlet(id),
                    integrated: info
                        .map(|i| i.flags.iter().any(|f| f == "INTEGRATED"))
                        .unwrap_or(false),
                    warmth: info.and_then(|i| i.warmth),
                    props: def
                        .map(|d| reg.item_property_lines(d, self.item_damage(id)))
                        .unwrap_or_default(),
                }
            })
            .collect()
    }

    /// Per-part summary rows (slice 6): HP + worn
    /// covering + coverage/encumbrance/protection
    /// averages from slice-2b portion data.
    pub fn part_rows(&self, reg: &DefRegistry) -> Vec<crate::ui::UiPartRow> {
        let names = ["Head", "Torso", "L Arm", "R Arm", "L Leg", "R Leg"];
        let covers = ["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"];
        let worn = self.worn_rows(reg);
        (0..6)
            .map(|part| {
                let cover = covers[part];
                let covering: Vec<&crate::ui::UiWornRow> = worn
                    .iter()
                    .filter(|r| r.covers.iter().any(|c| c == cover))
                    .collect();
                let mut cov_sum = 0i32;
                let mut cov_n = 0i32;
                let mut enc = (0i32, 0i32);
                let mut bash_sum = 0f32;
                let mut cut_sum = 0f32;
                let mut prot_n = 0i32;
                for row in &covering {
                    let Some(info) = reg
                        .def_by_id(Kind::Item, row.id)
                        .and_then(|d| d.item.as_ref())
                    else {
                        continue;
                    };
                    for portion in &info.armor {
                        // Portion covers the part (pre-flip
                        // covers; flip only swaps sides, so
                        // match either side of the pair).
                        let portion_covers = portion.covers.iter().any(|c| {
                            c == cover
                                || (row.side_flipped
                                    && matches!(
                                        (c.as_str(), cover),
                                        ("arm_l", "arm_r")
                                            | ("arm_r", "arm_l")
                                            | ("leg_l", "leg_r")
                                            | ("leg_r", "leg_l")
                                    ))
                        });
                        if !portion_covers {
                            continue;
                        }
                        if let Some(cov) = portion.coverage {
                            cov_sum += cov;
                            cov_n += 1;
                        }
                        match (portion.encumbrance_min, portion.encumbrance_max) {
                            (Some(lo), Some(hi)) => {
                                enc.0 += lo;
                                enc.1 += hi;
                            }
                            (Some(v), None) | (None, Some(v)) => {
                                enc.0 += v;
                                enc.1 += v;
                            }
                            (None, None) => {}
                        }
                        if let (Some(b), Some(c)) = (
                            reg.portion_protection(info, portion, "bash"),
                            reg.portion_protection(info, portion, "cut"),
                        ) {
                            bash_sum += b;
                            cut_sum += c;
                            prot_n += 1;
                        }
                    }
                }
                crate::ui::UiPartRow {
                    name: names[part].to_string(),
                    hp: self.player_parts[part],
                    worn: covering.iter().map(|r| r.name.clone()).collect(),
                    coverage_avg: (cov_n > 0).then(|| cov_sum / cov_n),
                    encumbrance: enc,
                    protection_bash: (prot_n > 0)
                        .then(|| bash_sum / prot_n as f32),
                    protection_cut: (prot_n > 0).then(|| cut_sum / prot_n as f32),
                }
            })
            .collect()
    }


    // -----------------------------------------------------
    // M2b Equipment screen view data (mockup 29, plan §3d).
    // Fit = Classic wear compatibility narrowed to the
    // slot: carried, not worn, armor portion covering the
    // part (feet under legs, hands under arms); Wielded =
    // carried, not wielded (CDDA can wield any item, the
    // verb_eligible Wield rule). The candidate list and
    // the execution validation share `equip_fit_sources`.
    // -----------------------------------------------------

    /// Def `covers` ids that fit an equipment slot.
    pub fn equip_slot_covers(slot: usize) -> &'static [&'static str] {
        match slot {
            0 => &["head"],
            1 => &["torso"],
            2 => &["arm_l", "hand_l"],
            3 => &["arm_r", "hand_r"],
            4 => &["leg_l", "foot_l"],
            5 => &["leg_r", "foot_r"],
            _ => &[],
        }
    }

    /// Carried source indices that fit `slot` (candidate
    /// list identity; execution re-checks membership).
    pub fn equip_fit_sources(&self, reg: &DefRegistry, slot: usize) -> Vec<usize> {
        let covers = Self::equip_slot_covers(slot);
        self.carried
            .iter()
            .enumerate()
            .filter(|&(_, &(id, _))| {
                if slot == crate::ui::EQUIP_WIELDED {
                    return self.wielded_item() != Some(id);
                }
                if self.is_worn(id) {
                    return false;
                }
                reg.def_by_id(Kind::Item, id)
                    .and_then(|d| d.item.as_ref())
                    .is_some_and(|info| {
                        info.armor.iter().any(|portion| {
                            portion.covers.iter().any(|c| covers.contains(&c.as_str()))
                        })
                    })
            })
            .map(|(src, _)| src)
            .collect()
    }

    /// (protection bash, cut, encumbrance, warmth) summary
    /// of one item for delta text: portion protection
    /// averaged over portions covering the slot (all
    /// portions for Wielded), encumbrance summed maxima
    /// (min when no max), def warmth. Real def values;
    /// absent protection reads 0 in the delta only.
    fn equip_item_stats(
        reg: &DefRegistry,
        id: u32,
        slot: usize,
    ) -> (f32, f32, i32, i32) {
        let Some(info) = reg
            .def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
        else {
            return (0.0, 0.0, 0, 0);
        };
        let covers = Self::equip_slot_covers(slot);
        let (mut bash, mut cut, mut n, mut enc) = (0f32, 0f32, 0i32, 0i32);
        for portion in &info.armor {
            let relevant = slot == crate::ui::EQUIP_WIELDED
                || portion.covers.iter().any(|c| covers.contains(&c.as_str()));
            if !relevant {
                continue;
            }
            if let (Some(b), Some(c)) = (
                reg.portion_protection(info, portion, "bash"),
                reg.portion_protection(info, portion, "cut"),
            ) {
                bash += b;
                cut += c;
                n += 1;
            }
            enc += portion
                .encumbrance_max
                .or(portion.encumbrance_min)
                .unwrap_or(0);
        }
        if n > 0 {
            bash /= n as f32;
            cut /= n as f32;
        }
        (bash, cut, enc, info.warmth.unwrap_or(0))
    }

    /// Build the Equipment view (only while Equipment is
    /// up): slot boxes outer-first, effective selection,
    /// candidates with deltas, repair offer, header, doll.
    pub fn equipment_view(&self, reg: &DefRegistry) -> crate::ui::EquipmentView {
        use crate::ui::{EquipCandidate, EquipItemRow, EquipSlotView, EQUIP_WIELDED};
        let slot = self.ui.equip_slot();
        let worn = self.worn_rows(reg);
        let parts = self.part_rows(reg);
        let source_of = |id: u32| {
            self.carried
                .iter()
                .position(|&(c, _)| c == id)
                .unwrap_or(usize::MAX)
        };
        let mark_of = |covers: &[String]| -> String {
            let has = |c: &str| covers.iter().any(|x| x == c);
            if has("leg_l") && has("leg_r") {
                "(covers both legs)".to_string()
            } else if has("arm_l") && has("arm_r") {
                "(covers both arms)".to_string()
            } else if has("foot_l") || has("foot_r") {
                "(feet)".to_string()
            } else if has("hand_l") || has("hand_r") {
                "(hands)".to_string()
            } else {
                String::new()
            }
        };
        let mut slots: Vec<EquipSlotView> = Vec::new();
        for i in 0..7 {
            if i == EQUIP_WIELDED {
                let items = self
                    .wielded_item()
                    .map(|id| {
                        vec![EquipItemRow {
                            source: source_of(id),
                            id,
                            name: Self::item_display_name(reg, id),
                            mark: String::new(),
                            damage: self.item_damage(id),
                            props: reg
                                .def_by_id(Kind::Item, id)
                                .map(|d| reg.item_property_lines(d, self.item_damage(id)))
                                .unwrap_or_default(),
                            integrated: false,
                        }]
                    })
                    .unwrap_or_default();
                slots.push(EquipSlotView {
                    hp_pct: -1,
                    summary: "one wielded item, as Classic".to_string(),
                    items,
                });
                continue;
            }
            let covers = Self::equip_slot_covers(i);
            // Worn order is inner-first; slot boxes list
            // outer-first, as Sort armor orders them.
            let items: Vec<EquipItemRow> = worn
                .iter()
                .rev()
                .filter(|r| r.covers.iter().any(|c| covers.contains(&c.as_str())))
                .map(|r| EquipItemRow {
                    source: source_of(r.id),
                    id: r.id,
                    name: r.name.clone(),
                    mark: mark_of(&r.covers),
                    damage: self.item_damage(r.id),
                    props: r.props.clone(),
                    integrated: r.integrated,
                })
                .collect();
            let part = &parts[i];
            let summary = match (part.protection_bash, part.protection_cut) {
                (Some(b), Some(c)) => format!(
                    "armor bash {b:.0}/cut {c:.0} - encumbrance {}-{}",
                    part.encumbrance.0, part.encumbrance.1
                ),
                _ => format!(
                    "armor 0 - encumbrance {}-{}",
                    part.encumbrance.0, part.encumbrance.1
                ),
            };
            slots.push(EquipSlotView {
                hp_pct: part.hp,
                summary,
                items,
            });
        }
        // Effective selection: clicked item if still in the
        // slot, else the slot's outermost item, else None.
        let selected: Option<EquipItemRow> = slots[slot]
            .items
            .iter()
            .find(|it| Some(it.id) == self.ui.equip_selected())
            .cloned()
            .or_else(|| slots[slot].items.first().cloned());
        let selected_row = selected.as_ref().map(|sel| {
            let count = self
                .carried
                .get(sel.source)
                .map(|&(_, n)| n)
                .unwrap_or(1);
            let mut row = Self::item_row(reg, sel.id, count);
            row.worn = self.is_worn(sel.id);
            row.wielded = self.wielded_item() == Some(sel.id);
            row.damage = self.item_damage(sel.id);
            if let Some(def) = reg.def_by_id(Kind::Item, sel.id) {
                row.props = reg.item_property_lines(def, row.damage);
            }
            row
        });
        let sel_stats = selected
            .as_ref()
            .map(|sel| Self::equip_item_stats(reg, sel.id, slot));
        let candidates: Vec<EquipCandidate> = self
            .equip_fit_sources(reg, slot)
            .into_iter()
            .map(|src| {
                let (id, n) = self.carried[src];
                let mut row = Self::item_row(reg, id, n);
                row.worn = self.is_worn(id);
                row.wielded = self.wielded_item() == Some(id);
                row.damage = self.item_damage(id);
                if let Some(def) = reg.def_by_id(Kind::Item, id) {
                    row.props = reg.item_property_lines(def, row.damage);
                }
                let (bash, cut, enc, warmth) = Self::equip_item_stats(reg, id, slot);
                let dur = crate::ui::Ui::durability_pct(row.damage);
                let delta = match (sel_stats, &selected) {
                    (Some((sb, sc, senc, swarm)), Some(sel)) => format!(
                        "prot {:+.0} enc {:+} warmth {:+} dur {:+}%",
                        (bash + cut) - (sb + sc),
                        enc - senc,
                        warmth - swarm,
                        dur - crate::ui::Ui::durability_pct(sel.damage)
                    ),
                    _ => format!(
                        "prot {:+.0} enc {:+} warmth {:+} dur {}%",
                        bash + cut,
                        enc,
                        warmth,
                        dur
                    ),
                };
                let layers = reg
                    .def_by_id(Kind::Item, id)
                    .and_then(|d| d.item.as_ref())
                    .map(|info| {
                        info.layers
                            .iter()
                            .map(|l| crate::defs::layer_display_name(l))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                let sub = if layers.is_empty() {
                    format!("prot {bash:.0}/{cut:.0} - warmth {warmth}")
                } else {
                    format!("prot {bash:.0}/{cut:.0} - warmth {warmth} - layer {layers}")
                };
                EquipCandidate {
                    source: src,
                    id,
                    row,
                    delta,
                    sub,
                }
            })
            .collect();
        let repair_offer = selected
            .as_ref()
            .and_then(|sel| self.repair_offer_for(reg, sel.id));
        let vol_ml: u64 = self
            .carried
            .iter()
            .map(|&(id, n)| Self::item_row(reg, id, n).volume_ml * n as u64)
            .sum();
        let header_line = format!(
            "Weight {:.1} / {:.1} lbs\u{a0}\u{a0}\u{a0}Volume {:.1} L\u{a0}\u{a0}\u{a0}Encumbrance: torso {}-{}, legs {}-{}, arms {}-{}",
            self.carried_weight_g(reg) as f64 / 453.592,
            self.weight_capacity_g() as f64 / 453.592,
            vol_ml as f64 / 1000.0,
            parts[1].encumbrance.0,
            parts[1].encumbrance.1,
            parts[4].encumbrance.0.max(parts[5].encumbrance.0),
            parts[4].encumbrance.1.max(parts[5].encumbrance.1),
            parts[2].encumbrance.0.max(parts[3].encumbrance.0),
            parts[2].encumbrance.1.max(parts[3].encumbrance.1),
        );
        // Doll: base + equipment overlays from the shared
        // derivation (`equipment_overlay_ids` — worn
        // inner-first, hidden skipped, wielded last), so
        // the doll and the in-world billboard always agree.
        // The doll base stays player_male, as before.
        let mut doll_sprite_ids = vec!["player_male".to_string()];
        doll_sprite_ids.extend(self.equipment_overlay_ids(reg, "male"));
        crate::ui::EquipmentView {
            slots,
            selected,
            selected_row,
            candidates,
            repair_offer,
            header_line,
            doll_sprite_ids,
        }
    }

    // -----------------------------------------------------
    // Classic-menus slice 5: missions / factions / diary
    // public APIs. These are the seams other systems use
    // (NPC dialogue offers missions and moves opinion;
    // goal evaluation completes/fails missions) — the
    // Classic screens only read this state plus the one
    // CDDA UI verb each (set objective; new/edit/delete/
    // export page), dispatched centrally in rules.rs.
    // -----------------------------------------------------

    /// Add a mission (dialogue offer / scene seed shape);
    /// records the diary event. Returns the mission id.
    pub fn add_mission(&mut self, spec: crate::missions::MissionSpec) -> u32 {
        let name = spec.name.clone();
        let id = self.missions.add(spec);
        self.record_diary_event(format!("Mission accepted: {name}."));
        id
    }

    /// Complete an active mission: status transition +
    /// diary counter/event + log line. False when
    /// unknown/already finished.
    pub fn complete_mission(&mut self, id: u32) -> bool {
        self.finish_mission(id, crate::missions::MissionStatus::Completed)
    }

    /// Fail an active mission (same shape as complete).
    pub fn fail_mission(&mut self, id: u32) -> bool {
        self.finish_mission(id, crate::missions::MissionStatus::Failed)
    }

    fn finish_mission(&mut self, id: u32, status: crate::missions::MissionStatus) -> bool {
        let Some(name) = self.missions.get(id).map(|m| m.name.clone()) else {
            return false;
        };
        if !self.missions.finish(id, status, self.game_turn) {
            return false;
        }
        match status {
            crate::missions::MissionStatus::Completed => {
                self.diary.missions_completed += 1;
                self.record_diary_event(format!("Mission completed: {name}."));
                self.log(format!("Mission completed: {name}."));
            }
            crate::missions::MissionStatus::Failed => {
                self.diary.missions_failed += 1;
                self.record_diary_event(format!("Mission failed: {name}."));
                self.log(format!("Mission failed: {name}."));
            }
            crate::missions::MissionStatus::Active => unreachable!("finish gates Active out"),
        }
        true
    }

    /// Adjust a faction's opinion axes (CDDA likes_u /
    /// respects_u / trusts_u deltas). False for an
    /// unknown faction id.
    pub fn adjust_faction_opinion(
        &mut self,
        id: &str,
        likes_delta: i32,
        respects_delta: i32,
        trusts_delta: i32,
    ) -> bool {
        let Some(f) = self.factions.get_mut(id) else {
            return false;
        };
        f.likes_u += likes_delta;
        f.respects_u += respects_delta;
        f.trusts_u += trusts_delta;
        true
    }

    /// Mark a faction known/unknown to the player (CDDA
    /// known_by_u — OTHER FACTIONS lists known only).
    pub fn set_faction_known(&mut self, id: &str, known: bool) -> bool {
        let Some(f) = self.factions.get_mut(id) else {
            return false;
        };
        f.known_by_u = known;
        true
    }

    /// The one central diary-event recorder (diary.rs):
    /// every hook (kill/craft/mission/day) funnels here
    /// or through the typed DiaryState wrappers.
    pub fn record_diary_event(&mut self, text: impl Into<String>) {
        self.diary.record_event(self.game_turn, text);
    }

    /// Diary day-rollover hook: crossing a calendar-day
    /// boundary records survival. Called by both clock
    /// paths (flush_turn per second, advance_clock jump)
    /// so neither can skip the record.
    fn note_day_rollover(&mut self, from: i64, to: i64) {
        let (a, b) = (from.div_euclid(86_400), to.div_euclid(86_400));
        if b > a {
            self.diary.record_event(
                to,
                format!("You have survived {} day{}.", b, if b == 1 { "" } else { "s" }),
            );
        }
    }

    /// "Day N  h:mm:ssAM" label for a calendar turn
    /// (diary head text / event stamps).
    pub fn diary_time_label(turn: i64) -> String {
        format!(
            "Day {}  {}",
            turn.div_euclid(86_400) + 1,
            Self::time_of_day(turn)
        )
    }

    /// Export the diary as .txt (CDDA export_to_txt):
    /// head text + change list + page text per page,
    /// then the recorded events. Writes
    /// "<scene>s_diary.txt" under `diary_export_dir`
    /// (default `./diary_exports`). Returns the path.
    pub fn export_diary(&self) -> Result<std::path::PathBuf, String> {
        let dir = self
            .diary_export_dir
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from("diary_exports"));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("diary export: cannot create {}: {e}", dir.display()))?;
        let path = dir.join(format!("{}s_diary.txt", self.name));
        let mut out = String::new();
        for (i, page) in self.diary.pages.iter().enumerate() {
            out.push_str(&format!(
                "Entry: {}/{}, {}\n\n",
                i + 1,
                self.diary.pages.len(),
                Self::diary_time_label(page.turn)
            ));
            for line in self.diary.change_lines(i) {
                out.push_str(&line);
                out.push('\n');
            }
            out.push_str(&page.text);
            out.push_str("\n\n\n");
        }
        if !self.diary.events.is_empty() {
            out.push_str("Events:\n");
            for e in &self.diary.events {
                out.push_str(&format!("{}  {}\n", Self::diary_time_label(e.turn), e.text));
            }
        }
        std::fs::write(&path, out)
            .map_err(|e| format!("diary export: cannot write {}: {e}", path.display()))?;
        Ok(path)
    }

    /// The note at an omt cell, if any (slice 4 gate /
    /// info accessor).
    pub fn overmap_note(&self, pos: [i32; 3]) -> Option<crate::overmap::OvermapNote> {
        self.overmap.notes.get(&pos).cloned()
    }

    /// Build the published overmap view (slice 4): cells
    /// derived from the world extent at the cursor's z,
    /// plus a margin ring, with sprite ids + overlays
    /// (overmap.rs module docs declare the model and the
    /// engine sprite-layer remainder). Explored = any
    /// tile memory / visibility in the cell, flipped by a
    /// TOGGLE_EXPLORED override; unexplored cells publish
    /// as CDDA's `unexplored` whatever lies beneath.
    /// Zones-manager rows (slice 7): every zone in
    /// manager order joined with its type def. Hidden
    /// types are filtered here (normal mode, game.cpp
    /// get_zones); the distant filter is view-side.
    pub fn zone_rows(&self, reg: &DefRegistry) -> Vec<crate::ui::UiZoneRow> {
        let player = self.player_pos().unwrap_or([0, 0, 0]);
        self.zones
            .zones
            .iter()
            .filter(|z| {
                !reg.zone_type(&z.type_id).is_some_and(|t| t.hidden)
            })
            .map(|z| {
                let (start, end) = z.abs_rect(player);
                let center = z.center(player);
                let dx = (center[0] - player[0]) as f64;
                let dy = (center[1] - player[1]) as f64;
                crate::ui::UiZoneRow {
                    id: z.id,
                    type_id: z.type_id.clone(),
                    type_name: reg
                        .zone_type(&z.type_id)
                        .map(|t| t.name.clone())
                        .unwrap_or_else(|| z.type_id.clone()),
                    name: z.name.clone(),
                    enabled: z.enabled,
                    personal: z.personal,
                    displayed: z.displayed,
                    is_vehicle: z.is_vehicle,
                    start,
                    end,
                    center,
                    distance: (dx * dx + dy * dy).sqrt().round() as i32,
                    direction: crate::zones::direction_short(player, center)
                        .to_string(),
                    options: z.options.descriptions(&z.type_id),
                    has_options: crate::zones::ZoneOptions::has_options(
                        &z.type_id,
                    ),
                }
            })
            .collect()
    }

    /// Zone-type picker rows (slice 7): visible types
    /// sorted by display name (clzones.cpp query_type).
    pub fn zone_type_rows(
        &self,
        reg: &DefRegistry,
    ) -> Vec<crate::ui::UiZoneTypeRow> {
        let mut rows: Vec<crate::ui::UiZoneTypeRow> = reg
            .zone_types()
            .iter()
            .filter(|t| !t.hidden)
            .map(|t| crate::ui::UiZoneTypeRow {
                id: t.id.clone(),
                name: t.name.clone(),
                description: t.description.clone().unwrap_or_default(),
                can_be_personal: t.can_be_personal,
            })
            .collect();
        rows.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        rows
    }

    /// M4 zone footprint preview: windowed cells around
    /// the selected zone / painting rect with terrain or
    /// furniture sprite ids, fallback glyphs, zone and
    /// player masks. On the wire as MenuGrid cells (M5).
    pub fn zone_footprint_view(
        &self,
        reg: &DefRegistry,
        zones: &[crate::ui::UiZoneRow],
    ) -> Option<crate::ui::UiZoneFootprint> {
        use crate::ui::ZoneMode;
        let player = self.player_pos().unwrap_or([0, 0, 0]);
        let shown: Vec<&crate::ui::UiZoneRow> = zones
            .iter()
            .filter(|z| {
                self.ui.zone_show_all()
                    || crate::zones::rl_dist(player, z.center)
                        <= crate::zones::MAX_VIEW_DISTANCE
            })
            .collect();
        let selected = shown
            .get(self.ui.cursor().min(shown.len().saturating_sub(1)))
            .copied();
        let (title, start, end) = match self.ui.zone_mode() {
            ZoneMode::Position { first, cursor_pos, .. } => {
                let a = first.unwrap_or(cursor_pos);
                (
                    "FOOTPRINT".to_string(),
                    [a[0].min(cursor_pos[0]), a[1].min(cursor_pos[1]), cursor_pos[2]],
                    [a[0].max(cursor_pos[0]), a[1].max(cursor_pos[1]), cursor_pos[2]],
                )
            }
            ZoneMode::MovePosition { cursor_pos, size, .. } => (
                "FOOTPRINT".to_string(),
                cursor_pos,
                [
                    cursor_pos[0] + size[0],
                    cursor_pos[1] + size[1],
                    cursor_pos[2] + size[2],
                ],
            ),
            ZoneMode::EditMenu { id, .. } => {
                let z = zones.iter().find(|z| z.id == id)?;
                (format!("FOOTPRINT: {}", z.name), z.start, z.end)
            }
            _ => {
                let z = selected?;
                (format!("FOOTPRINT: {}", z.name), z.start, z.end)
            }
        };
        // Window: rect + 2 margin, capped 25x15 centred on
        // the rect (assistant default; clipping is noted).
        let (mut x0, mut x1) = (start[0] - 2, end[0] + 2);
        let (mut y0, mut y1) = (start[1] - 2, end[1] + 2);
        let mut clipped = false;
        if x1 - x0 + 1 > 25 {
            let c = (start[0] + end[0]) / 2;
            x0 = c - 12;
            x1 = c + 12;
            clipped = true;
        }
        if y1 - y0 + 1 > 15 {
            let c = (start[1] + end[1]) / 2;
            y0 = c - 7;
            y1 = c + 7;
            clipped = true;
        }
        let z = start[2];
        let string_id = |kind: Kind, id: Option<u32>| -> String {
            id.and_then(|id| reg.def_by_id(kind, id))
                .map(|d| d.string_id.clone())
                .unwrap_or_default()
        };
        let mut rows = Vec::new();
        for y in y0..=y1 {
            let mut glyphs = String::new();
            let mut sprite_ids = Vec::new();
            let mut zone_mask = String::new();
            let mut player_mask = String::new();
            for x in x0..=x1 {
                let pos = [x, y, z];
                let terrain = string_id(Kind::Terrain, self.terrain_at(pos));
                let furniture =
                    string_id(Kind::Furniture, self.furniture_at(pos));
                glyphs.push(crate::editmap::glyph_for(&terrain, &furniture));
                sprite_ids.push(if furniture.is_empty() {
                    terrain
                } else {
                    furniture
                });
                zone_mask.push(
                    if x >= start[0] && x <= end[0] && y >= start[1] && y <= end[1] {
                        'Z'
                    } else {
                        '.'
                    },
                );
                player_mask.push(if pos == player { '@' } else { '.' });
            }
            rows.push(crate::ui::UiZoneFootprintRow {
                glyphs,
                sprite_ids,
                zone_mask,
                player_mask,
            });
        }
        Some(crate::ui::UiZoneFootprint {
            title,
            note: if clipped {
                format!(
                    "Preview clipped; footprint is {}x{}x{}.",
                    end[0] - start[0] + 1,
                    end[1] - start[1] + 1,
                    end[2] - start[2] + 1
                )
            } else {
                String::new()
            },
            rows,
        })
    }

    pub fn overmap_view(&self, reg: &DefRegistry) -> crate::overmap::OvermapView {
        use crate::overmap::{classify, note_display, omt_of, oter_info, CellCounts, OMT_TILES};
        let player = self.player_pos().map(omt_of).unwrap_or([0, 0, 0]);
        let cursor = self.ui.overmap_cursor();
        let z = cursor[2];
        // Omt extent of blocks at this z, widened to cover
        // cursor/player/destination/notes, plus margin.
        let (mut lo, mut hi) = ([i32::MAX, i32::MAX], [i32::MIN, i32::MIN]);
        let cover = |p: [i32; 3], lo: &mut [i32; 2], hi: &mut [i32; 2]| {
            lo[0] = lo[0].min(p[0]); lo[1] = lo[1].min(p[1]);
            hi[0] = hi[0].max(p[0]); hi[1] = hi[1].max(p[1]);
        };
        for b in &self.blocks {
            if b.origin.z == z {
                cover(omt_of([b.origin.x, b.origin.y, z]), &mut lo, &mut hi);
                cover(
                    omt_of([b.origin.x + SUBMAP as i32 - 1, b.origin.y + SUBMAP as i32 - 1, z]),
                    &mut lo, &mut hi,
                );
            }
        }
        cover(cursor, &mut lo, &mut hi);
        cover(player, &mut lo, &mut hi);
        if let Some(d) = self.overmap.destination {
            if d[2] == z { cover(d, &mut lo, &mut hi); }
        }
        for pos in self.overmap.notes.keys() {
            if pos[2] == z { cover(*pos, &mut lo, &mut hi); }
        }
        // Slice 7: displayed zone centers publish a
        // marker cell (cover them so distant zones are
        // on the published extent).
        let player_tile = self.player_pos().unwrap_or([0, 0, 0]);
        let zone_markers: std::collections::HashMap<[i32; 3], String> =
            self.zones
                .zones
                .iter()
                .filter(|zn| zn.displayed)
                .map(|zn| {
                    (
                        omt_of(zn.center(player_tile)),
                        zn.name.clone(),
                    )
                })
                .collect();
        for pos in zone_markers.keys() {
            if pos[2] == z { cover(*pos, &mut lo, &mut hi); }
        }
        if lo[0] == i32::MAX { lo = [player[0], player[1]]; hi = lo; }
        let margin = 3;
        lo = [lo[0] - margin, lo[1] - margin];
        hi = [hi[0] + margin, hi[1] + margin];

        // Per-cell tile-category counts + explored, from
        // real tiles at this z.
        let mut counts: HashMap<[i32; 3], CellCounts> = HashMap::new();
        for b in &self.blocks {
            if b.origin.z != z { continue; }
            for (i, t) in b.tiles.iter().enumerate() {
                let pos = [
                    b.origin.x + (i % SUBMAP) as i32,
                    b.origin.y + (i / SUBMAP) as i32,
                    z,
                ];
                let c = counts.entry(omt_of(pos)).or_default();
                c.total += 1;
                let ter = reg.string_of(Kind::Terrain, t.terrain).unwrap_or("");
                let furn = reg.string_of(Kind::Furniture, t.furniture).unwrap_or("");
                let id = if furn.is_empty() { ter } else { furn };
                if ter.contains("wall") || ter.contains("floor") || ter.contains("door")
                    || ter.contains("window") || ter.contains("roof")
                    || ter.contains("counter") || furn.contains("table")
                {
                    c.building += 1;
                }
                if ter.contains("floor") { c.floor += 1; }
                if ter.contains("water") || ter.contains("swamp") { c.water += 1; }
                if id.contains("tree") || ter.contains("forest") { c.trees += 1; }
                if ter.contains("pavement") || ter.contains("asphalt")
                    || ter.contains("road") || ter.contains("sidewalk")
                {
                    c.road += 1;
                }
                if ter.contains("rock") || ter.contains("stone") { c.rock += 1; }
            }
        }
        let explored_of = |cell: [i32; 3]| -> bool {
            let base = self.memory.keys().chain(self.visible.iter()).any(|p| {
                p[2] == z && omt_of(*p) == cell
            });
            self.overmap
                .explored_override
                .get(&cell)
                .copied()
                .unwrap_or(base)
        };

        let mut cells = Vec::new();
        for cy in lo[1]..=hi[1] {
            for cx in lo[0]..=hi[0] {
                let pos = [cx, cy, z];
                let explored = explored_of(pos);
                let derived = classify(counts.get(&pos).unwrap_or(&CellCounts::default()), z);
                // Unexplored ground cells publish as
                // unexplored; open_air/solid_earth are
                // structural (no ground to explore).
                let oter_id = if !explored && z == 0 { "unexplored" } else { derived };
                let info = oter_info(oter_id);
                let note = self.overmap.notes.get(&pos);
                cells.push(crate::overmap::OvermapCellView {
                    pos,
                    oter_id: info.id.to_string(),
                    sprite_id: info.id.to_string(),
                    sprite_fallback: info.sprite_fallback.map(str::to_string),
                    name: info.name.to_string(),
                    glyph: info.glyph,
                    color: crate::ui::cdda_color(info.color),
                    land_use_glyph: info.land_use_glyph,
                    explored,
                    note: note.map(|n| n.text.clone()),
                    note_glyph: note.map(|n| note_display(&n.text).0),
                    danger_radius: note.and_then(|n| n.danger_radius),
                    is_player: pos == player,
                    is_cursor: pos == cursor,
                    is_destination: self.overmap.destination == Some(pos),
                    zone_marker: zone_markers.get(&pos).cloned(),
                });
                let _ = OMT_TILES;
            }
        }
        let mut notes: Vec<([i32; 3], crate::overmap::OvermapNote)> = self
            .overmap
            .notes
            .iter()
            .filter(|(pos, _)| pos[2] == z)
            .map(|(pos, n)| (*pos, n.clone()))
            .collect();
        notes.sort_by_key(|(pos, _)| *pos);
        crate::overmap::OvermapView {
            cells,
            cursor,
            player,
            destination: self.overmap.destination,
            place_name: self
                .place_name
                .clone()
                .unwrap_or_else(|| self.name.clone()),
            notes,
        }
    }

    /// The sidebar minimap (Lane P2, map S5 / decision
    /// D5=A): a `MINIMAP_W`×`MINIMAP_H` glyph window centred
    /// on the player, built from the sim's own map knowledge
    /// — the visibility cache's tile memory (`memory`: every
    /// tile ever visible, as last seen) — in CDDA's minimap
    /// style (one terrain-class glyph per tile). Currently
    /// visible tiles render at full colour, memorised-only
    /// tiles dimmed, never-seen tiles and tiles outside the
    /// scene blank. The player's own cell is `@`. There is
    /// no text-grid parity oracle for this panel (the gate
    /// file's header records why); its gates are structural.
    fn minimap_cells(&self, reg: &DefRegistry) -> Vec<Vec<(char, [u8; 4])>> {
        let mut blank = vec![vec![(' ', crate::ui::COL_BG); MINIMAP_W]; MINIMAP_H];
        let Some(p) = self.player_pos() else {
            return blank;
        };
        for row in 0..MINIMAP_H {
            for col in 0..MINIMAP_W {
                let pos = [
                    p[0] + col as i32 - MINIMAP_W as i32 / 2,
                    p[1] + row as i32 - MINIMAP_H as i32 / 2,
                    p[2],
                ];
                if pos == p {
                    blank[row][col] = ('@', crate::ui::COL_FG);
                    continue;
                }
                let Some(&(terrain, _furniture)) = self.memory.get(&pos) else {
                    continue; // never seen: blank
                };
                let (ch, fg) = minimap_glyph(reg, terrain);
                let fg = if self.visible.contains(&pos) {
                    fg
                } else {
                    // Memorised but not currently visible:
                    // same glyph, dimmed toward the panel bg.
                    [
                        (fg[0] / 2).max(24),
                        (fg[1] / 2).max(24),
                        (fg[2] / 2).max(32),
                        255,
                    ]
                };
                blank[row][col] = (ch, fg);
            }
        }
        blank
    }

    /// The crafting screen's availability inputs (Parity
    /// P4): (item counts by string id, best quality level
    /// per quality id, player tile is BLANK-lit). See
    /// `ui_view` for the radius and ground-model notes.
    pub(crate) fn craft_view_data(
        &self,
        reg: &DefRegistry,
    ) -> (std::collections::HashMap<String, u32>, std::collections::HashMap<String, i32>, bool)
    {
        let mut have: std::collections::HashMap<String, u32> = Default::default();
        for &(id, n) in &self.carried {
            if let Some(sid) = reg.string_of(Kind::Item, id) {
                *have.entry(sid.to_string()).or_default() += n as u32;
            }
        }
        let mut too_dark = false;
        if let Some(p) = self.player_pos() {
            for dx in -6..=6 {
                for dy in -6..=6 {
                    // Parity P3 (D4=A): every stack on the
                    // tile counts, not just the top one.
                    for (id, count) in self.tile_stacks([p[0] + dx, p[1] + dy, p[2]]) {
                        if id != 0 && count > 0 {
                            if let Some(sid) = reg.string_of(Kind::Item, id) {
                                *have.entry(sid.to_string()).or_default() += count as u32;
                            }
                        }
                    }
                }
            }
            too_dark = matches!(self.lit_at(p), Some(LitLevel::BLANK));
        }
        let mut qualities: std::collections::HashMap<String, i32> = Default::default();
        for sid in have.keys() {
            if let Some(info) =
                reg.def_by_string(Kind::Item, sid).and_then(|d| d.item.as_ref())
            {
                for (q, lvl) in &info.qualities {
                    let e = qualities.entry(q.clone()).or_insert(*lvl);
                    *e = (*e).max(*lvl);
                }
            }
        }
        (have, qualities, too_dark)
    }

    /// The look panel's lines for the cursor tile (Lane
    /// P5): CDDA's `print_all_tile_info` (game.cpp), in its
    /// order — visibility gate, terrain block (area name,
    /// terrain name, prose, furniture name + prose,
    /// concealment, tree line, features, move cost /
    /// impassable, lighting), fields, trap, creature,
    /// vehicle, items. Every datum is real: prose from the
    /// P1 def descriptions, concealment from the defs'
    /// `coverage` (map::coverage: furniture wins), move
    /// cost from `tile_move_cost` × 50 (print_terrain_info),
    /// lighting from the visibility cache's lit level at
    /// the tile (the P2 word set), items grouped from the
    /// per-item ground stacks (print_items_info: sorted by
    /// name, "name [N]" for N > 1). Declared gaps (see the
    /// docs' Lane P5 settlements): the workbench pseudo-
    /// item quality lines and signage (not in the P1
    /// data), the vehicle-obstacle coverage case, the
    /// items overflow ellipsis, and the creature block's
    /// origin/senses/speed lines.
    fn look_panel_lines(&self, reg: &DefRegistry, pos: [i32; 3]) -> Vec<LookLine> {
        use crate::ui::LookLineKind as K;
        let line = |text: String, kind: K| LookLine { text, kind };
        let Some((b, i)) = self.tile_at(pos) else {
            return vec![line("(outside the scene)".to_string(), K::Body)];
        };
        // print_all_tile_info's switch on visibility:
        // anything but CLEAR gets only the visibility line.
        // The sim's cache knows visible / memorised / never
        // seen: memorised reads as darkness, unseen as
        // unseen.
        if !self.visible.contains(&pos) {
            let text = if self.memory.contains_key(&pos) {
                "Darkness."
            } else {
                "Unseen."
            };
            return vec![line(text.to_string(), K::Body)];
        }
        // Copy the tile's def ids / piles out first: the
        // builders below call &self methods (move cost,
        // creature / vehicle lookups).
        let (terrain_id, furniture_id, trap_id, items, fields) = {
            let t = &self.blocks[b].tiles[i];
            (
                t.terrain,
                t.furniture,
                t.trap,
                t.items.clone(),
                t.fields.clone(),
            )
        };
        let ter_def = reg.def_by_id(Kind::Terrain, terrain_id);
        let furn_def = if furniture_id != 0 {
            reg.def_by_id(Kind::Furniture, furniture_id)
        } else {
            None
        };
        let mut lines = Vec::new();
        // Terrain block (print_terrain_info).
        let place = self
            .place_name
            .clone()
            .unwrap_or_else(|| self.name.clone());
        lines.push(line(uppercase_first(&place), K::Area));
        lines.push(line(
            uppercase_first(&def_display_name(ter_def, terrain_id)),
            K::Name,
        ));
        // An empty description still emits its (blank)
        // folded line upstream.
        lines.push(line(
            ter_def
                .and_then(|d| d.description.clone())
                .unwrap_or_default(),
            K::Body,
        ));
        if let Some(fd) = furn_def {
            lines.push(line(
                uppercase_first(&def_display_name(Some(fd), furniture_id)),
                K::Name,
            ));
            lines.push(line(fd.description.clone().unwrap_or_default(), K::Body));
        }
        // Concealment (map::coverage: the furniture's
        // coverage when furniture stands here, else the
        // terrain's; the vehicle-obstacle case is declared).
        let coverage = match furn_def {
            Some(d) => coverage_of(d),
            None => ter_def.map_or(0, coverage_of),
        };
        lines.push(line(String::new(), K::Body));
        lines.push(line(format!("Concealment: {coverage}%"), K::Body));
        if has_flag(ter_def, "TREE") || has_flag(furn_def, "TREE") {
            lines.push(line(
                "Can be cut down with the right tools.".to_string(),
                K::Body,
            ));
        }
        let features = features_string(ter_def, furn_def, true);
        if !features.is_empty() {
            lines.push(line(features, K::Body));
        }
        // Move cost: CDDA prints move_cost(p) * 50, or
        // "Impassable" in red when the tile costs 0.
        let cost = self.tile_move_cost(reg, pos);
        if cost == 0 {
            lines.push(line("Impassable".to_string(), K::Warn));
        } else {
            lines.push(line(format!("Move cost: {}", cost * 50), K::Body));
        }
        lines.push(line(
            format!("Lighting: {}", lighting_word(self.lit_at(pos))),
            K::Body,
        ));
        lines.push(line(String::new(), K::Body));
        // Fields (print_fields_info: def names, then a
        // blank line when any are present).
        if !fields.is_empty() {
            for &(type_, _intensity) in &fields {
                lines.push(line(
                    def_display_name(reg.def_by_id(Kind::Field, type_), type_),
                    K::Body,
                ));
            }
            lines.push(line(String::new(), K::Body));
        }
        // Trap (print_trap_info: the name, then a blank
        // line either way).
        if trap_id != 0 {
            lines.push(line(
                def_display_name(reg.def_by_id(Kind::Trap, trap_id), trap_id),
                K::Body,
            ));
        }
        lines.push(line(String::new(), K::Body));
        // Creature (print_creature_info): the player reads
        // as "You"; a monster as its HP bar + name, its
        // attitude, and its description prose (monster::
        // print_info minus the origin/senses/speed lines,
        // which need data the sim does not carry — declared).
        if self.player_pos() == Some(pos) {
            lines.push(line("You".to_string(), K::Body));
        } else if let Some(cid) = self.creature_id_at(pos) {
            if let Some(e) = self.entities.iter().find(|e| e.id == cid) {
                lines.push(line(
                    format!(
                        "{} {}",
                        hp_bar_5(e.hp_frac as i32, 255, true),
                        self.entity_display_name(reg, cid)
                    ),
                    K::Body,
                ));
                // Slice 11: an NPC's faction + attitude +
                // opinion, never a blanket "Hostile!".
                if let Some(npc) = self.npcs.get(cid) {
                    lines.push(line(
                        format!(
                            "{} — {}",
                            self.faction_display_name(&npc.faction),
                            npc.attitude.label()
                        ),
                        K::Body,
                    ));
                    for part in npc.opinion.opinion_text().lines() {
                        lines.push(line(part.to_string(), K::Body));
                    }
                } else {
                    lines.push(line("Hostile!".to_string(), K::Body));
                }
                if let Some(desc) = reg
                    .def_by_id(Kind::Monster, e.type_def)
                    .and_then(|d| d.description.clone())
                {
                    lines.push(line(desc, K::Body));
                }
            }
        }
        // Vehicle (print_vehicle_info): the vehicle's name,
        // then the parts mounted at this tile.
        if let Some((vid, _)) = self.vehicle_part_at(pos) {
            if let Some(v) = self.vehicles.iter().find(|v| v.id == vid) {
                lines.push(line(format!("Vehicle: {}", v.name), K::Body));
                for p in &v.parts {
                    if v.part_abs(p) == pos {
                        lines.push(line(
                            def_display_name(
                                reg.def_by_id(Kind::VehiclePart, p.vpart),
                                p.vpart,
                            ),
                            K::Body,
                        ));
                    }
                }
            }
        }
        // Items (print_items_info): grouped by display
        // name over EVERY stack on the tile (Parity P3's
        // per-item ground model), sorted by name.
        if !items.is_empty() {
            let mut counts: std::collections::BTreeMap<String, u32> =
                Default::default();
            for &(id, n) in &items {
                *counts.entry(Self::item_display_name(reg, id)).or_default() +=
                    n as u32;
            }
            for (name, n) in counts {
                if n > 1 {
                    lines.push(line(format!("{name} [{n}]"), K::Body));
                } else {
                    lines.push(line(name, K::Body));
                }
            }
        }
        lines
    }

    /// The extended description's four tab texts for the
    /// cursor tile (Lane P5): CDDA's per-target description
    /// shapes — `map_data_common_t::extended_description`
    /// for terrain/furniture (origin, "That is a %s.", the
    /// prose, concealment, tree line, features, then the
    /// deconstruct/bash yields from the P1 def data),
    /// `monster::extended_description` (origin, the HP bar
    /// + name + attitude, the injury state, the prose),
    /// `Character::extended_description` for the player
    /// (the body-part HP lines — the wield/wearing lines
    /// are M2b, declared), and `vehicle::extended_
    /// description` (origin, the vehicle name, its parts
    /// at the tile; the owner name is not modelled,
    /// declared). A tab with nothing visible at the tile
    /// stays empty and the renderer shows CDDA's own
    /// "You do not see…" sentence. Yield lines name the
    /// items only: the P1 import carries item ids, not
    /// CDDA's count ranges (declared).
    fn look_descriptions(&self, reg: &DefRegistry, pos: [i32; 3]) -> UiDescTabs {
        let mut tabs = UiDescTabs::default();
        let Some((b, i)) = self.tile_at(pos) else {
            return tabs;
        };
        // Every tab's text is built only for a tile the
        // player currently sees (the upstream constructor's
        // `sees` gate).
        if !self.visible.contains(&pos) {
            return tabs;
        }
        let (terrain_id, furniture_id) = {
            let t = &self.blocks[b].tiles[i];
            (t.terrain, t.furniture)
        };
        // Creature tab.
        if self.player_pos() == Some(pos) {
            let mut v = vec!["This is you.".to_string(), "--".to_string()];
            let longest = BODY_PART_NAMES
                .iter()
                .map(|n| n.chars().count())
                .max()
                .unwrap_or(0);
            for part in 0..6 {
                v.push(format!(
                    "{:<longest$}{}",
                    BODY_PART_NAMES[part],
                    hp_bar_5(self.player_parts[part], PLAYER_PART_MAX_HP, false),
                ));
            }
            // Lane M2: CDDA's player description parts
            // (`Character::short_description_parts`) — the
            // Wielding line when armed, the Wearing line
            // (comma-joined names) when anything is worn;
            // both absent for empty hands / nothing worn, as
            // upstream omits them.
            if let Some(wid) = self.wielded_item() {
                v.push("--".to_string());
                v.push(format!(
                    "Wielding: {}",
                    Self::item_display_name(reg, wid)
                ));
            }
            if !self.worn_items().is_empty() {
                let names: Vec<String> = self
                    .worn_items()
                    .iter()
                    .map(|&id| Self::item_display_name(reg, id))
                    .collect();
                v.push(format!("Wearing: {}", names.join(", ")));
            }
            tabs.creature = v;
        } else if let Some(cid) = self.creature_id_at(pos) {
            if let Some(e) = self.entities.iter().find(|e| e.id == cid) {
                // Slice 11: NPC creature tab — name, faction,
                // attitude, opinion (honest bounded state).
                if let Some(npc) = self.npcs.get(cid) {
                    let mut v = vec![
                        format!(
                            "This is {} {}.",
                            hp_bar_5(e.hp_frac as i32, 255, true),
                            npc.name
                        ),
                        "--".to_string(),
                        format!("Faction: {}", self.faction_display_name(&npc.faction)),
                        format!("Attitude: {}", npc.attitude.label()),
                        "--".to_string(),
                    ];
                    v.extend(
                        npc.opinion
                            .opinion_text()
                            .lines()
                            .map(|l| l.to_string()),
                    );
                    tabs.creature = v;
                } else {
                let mut v = vec![
                    "Origin: 'Dark Days Ahead'".to_string(),
                    "--".to_string(),
                    format!(
                        "This is a {} {}. Hostile!",
                        hp_bar_5(e.hp_frac as i32, 255, true),
                        monster_name(reg, e)
                    ),
                    "--".to_string(),
                    monster_hp_description(e.hp_frac).to_string(),
                ];
                if let Some(desc) = reg
                    .def_by_id(Kind::Monster, e.type_def)
                    .and_then(|d| d.description.clone())
                {
                    v.push("--".to_string());
                    v.push(desc);
                }
                tabs.creature = v;
                }
            }
        }
        // Furniture + terrain tabs (the shared shape).
        if furniture_id != 0 {
            if let Some(fd) = reg.def_by_id(Kind::Furniture, furniture_id) {
                tabs.furniture = def_extended_description(reg, fd);
            }
        }
        if let Some(td) = reg.def_by_id(Kind::Terrain, terrain_id) {
            tabs.terrain = def_extended_description(reg, td);
        }
        // Vehicle tab.
        if let Some((vid, _)) = self.vehicle_part_at(pos) {
            if let Some(v) = self.vehicles.iter().find(|v| v.id == vid) {
                let mut lines = vec![
                    "Origin: 'Dark Days Ahead'".to_string(),
                    "--".to_string(),
                    v.name.clone(),
                    "--".to_string(),
                ];
                for p in &v.parts {
                    if v.part_abs(p) == pos {
                        lines.push(def_display_name(
                            reg.def_by_id(Kind::VehiclePart, p.vpart),
                            p.vpart,
                        ));
                    }
                }
                tabs.vehicle = lines;
            }
        }
        tabs
    }

    /// Clamp bounds for the look cursor: the scene's tile
    /// extent ([min, max] absolute pos over all blocks).
    pub fn look_bounds(&self) -> ([i32; 3], [i32; 3]) {
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];
        for b in &self.blocks {
            min[0] = min[0].min(b.origin.x);
            min[1] = min[1].min(b.origin.y);
            min[2] = min[2].min(b.origin.z);
            max[0] = max[0].max(b.origin.x + SUBMAP as i32 - 1);
            max[1] = max[1].max(b.origin.y + SUBMAP as i32 - 1);
            max[2] = max[2].max(b.origin.z);
        }
        (min, max)
    }

    /// Render + publish the current UI state; returns the
    /// UiFrame notification to send, or `None` on a store error
    /// (logged, never a panic — a UI failure must not kill the
    /// game loop).
    pub fn refresh_ui(&mut self, reg: &DefRegistry) -> Option<UiFrameT> {
        // Parity P4: install the crafting index once (built
        // from the registry's recipe store at first publish,
        // never per frame).
        if !self.ui.has_crafting_index() && reg.recipe_count() > 0 {
            self.ui.set_crafting_index(std::sync::Arc::new(
                crate::ui::CraftingIndex::build(reg),
            ));
        }
        let view = self.ui_view(reg);
        match self.ui.publish(&view) {
            Ok(frame) => Some(frame),
            Err(e) => {
                eprintln!("sim: ui publish failed: {e}");
                None
            }
        }
    }

    /// The player's level in a skill (0 when untrained —
    /// the baseline).
    pub fn player_skill(&self, skill: &str) -> i32 {
        self.player_skills.get(skill).copied().unwrap_or(0)
    }

    /// Set a skill level (fixture state today; the future
    /// progression system's write path). Invalidates the
    /// crafting list cache so verdicts rebuild.
    pub fn set_player_skill(&mut self, skill: &str, level: i32) {
        self.player_skills.insert(skill.to_string(), level);
        self.ui.invalidate_craft_cache();
    }

    pub fn add_player_trait(&mut self, id: &str) {
        if !self.player_traits.iter().any(|t| t.id == id) {
            let taken: Vec<char> = self.player_traits.iter().map(|t| t.invlet).collect();
            let mut entry = CharacterEntry::from_id(id);
            entry.invlet = next_invlet(&taken);
            self.player_traits.push(entry);
        }
    }
    pub fn add_player_bionic(&mut self, id: &str) {
        if !self.player_bionics.iter().any(|b| b.id == id) {
            let taken: Vec<char> =
                self.player_bionics.iter().map(|b| b.invlet).collect();
            let mut entry = BionicEntry::from_id(id);
            entry.invlet = next_invlet(&taken);
            self.player_bionics.push(entry);
        }
    }
    pub fn add_player_effect(&mut self, effect: EffectEntry) {
        self.player_effects.retain(|e| e.id != effect.id);
        self.player_effects.push(effect);
    }
    pub fn add_player_proficiency(&mut self, id: &str) {
        if !self.player_proficiencies.iter().any(|p| p.id == id) {
            self.player_proficiencies.push(ProficiencyEntry::from_id(id));
        }
    }
    pub fn set_player_power(&mut self, current: i64, max: i64) {
        self.player_power = (current, max);
    }
    /// Moon phase from the calendar: 29.53-day cycle,
    /// turn 0 = new moon (declared epoch; CDDA's lunar
    /// epoch is not in the sim calendar data).
    pub fn moon_phase(&self) -> &'static str {
        const CYCLE: i64 = 29 * 86_400 + 45_792; // 29.53 days in seconds
        let phase = self.game_turn.rem_euclid(CYCLE) * 8 / CYCLE;
        ["New", "Waxing Crescent", "First Quarter", "Waxing Gibbous", "Full", "Waning Gibbous", "Last Quarter", "Waning Crescent"][phase as usize]
    }

    /// The crafting requirements verdict message for the
    /// cursor recipe, when Crafting is open with a recipe
    /// selected (Joey 2026-12-08: "just send over the wire
    /// requirements met or not"). Published immediately
    /// before its UiFrame, both styles — Classic peers may
    /// ignore it; the Modern document renders button state
    /// and the requirements menu from it.
    pub fn craft_requirements_message(&mut self, reg: &DefRegistry) -> Option<MessageT> {
        if self.ui.state() != UiState::Crafting {
            return None;
        }
        // The verdict needs the crafting index; install it
        // exactly as refresh_ui does.
        if !self.ui.has_crafting_index() && reg.recipe_count() > 0 {
            self.ui.set_crafting_index(std::sync::Arc::new(
                crate::ui::CraftingIndex::build(reg),
            ));
        }
        let view = self.ui_view(reg);
        self.ui
            .craft_verdict_view(&view)
            .map(|v| MessageT::CraftRequirementsView(Box::new(v.to_proto())))
    }

    /// The pre-UiFrame wire messages for one UI publish, in
    /// order (slices 8 + 8b): `HudView` when the global
    /// menu style is Modern, in EVERY state (8b removed
    /// the interim 8a guard — every Modern menu now
    /// publishes, so no grid mirror needs to stand in;
    /// Joey's rule: nothing is drawn from the sim UI
    /// using Modern menus). The one exception: a menu
    /// whose per-menu override is Classic is a Classic
    /// menu — no HUD seats over it, or the seated HUD
    /// would suppress the Classic grid that must draw.
    /// A `UiFrame` with no preceding `HudView` means
    /// Classic and the grid sidebar stands. Then
    /// `MenuView` when the open menu is Modern: Options,
    /// selectors/transfer, palette, look, extended
    /// description, targeting, wait, message log, main
    /// menu and the context dropdown under global Modern
    /// (no per-menu override rows exist for them — the
    /// slice-5/6 decision); Inventory/Crafting/Character
    /// under their effective style, overrides included.
    /// A `UiFrame` with no preceding `MenuView` clears
    /// the Blitz menu. Then `CraftRequirementsView`
    /// while Crafting is open (slice 3 — requirements
    /// met or not, over the wire, both styles). Classic
    /// global with no Modern menu and no crafting
    /// verdict is exactly the one `UiFrame` it always
    /// was. Every publish point goes through here so the
    /// pairing can never split.
    pub fn ui_pre_frame_messages(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        use crate::ui::{MenuId, MenuStyle};
        // The crafting payload/verdict need the crafting
        // index; install it exactly as
        // `craft_requirements_message` / `refresh_ui` do,
        // so a standalone pre-frame call (no refresh
        // first) still publishes the real display model.
        if matches!(self.ui.state(), UiState::Crafting | UiState::RelatedRecipes | UiState::Palette)
            && !self.ui.has_crafting_index()
            && reg.recipe_count() > 0
        {
            self.ui.set_crafting_index(std::sync::Arc::new(
                crate::ui::CraftingIndex::build(reg),
            ));
        }
        let global_modern = self.ui.menu_style() == MenuStyle::Modern;
        // A per-menu Classic override makes that menu
        // Classic even under global Modern (see above).
        let classic_override = match self.ui.state() {
            UiState::Inventory => {
                self.ui.effective_menu_style(MenuId::Inventory)
                    == MenuStyle::Classic
            }
            UiState::Crafting => {
                self.ui.effective_menu_style(MenuId::Crafting)
                    == MenuStyle::Classic
            }
            UiState::Character => {
                self.ui.effective_menu_style(MenuId::Character)
                    == MenuStyle::Classic
            }
            _ => false,
        };
        let menu_modern = match self.ui.state() {
            UiState::Gameplay => false,
            // Classic-menus interim: these render the
            // Classic grid under global Modern with NO
            // MenuView publish and NO HudView
            // seating/suppression until their Modern
            // slices land. Help / ListItems left in M1
            // (mockups 11/12): they follow the global
            // style below like the slice-8b menus.
            // M9 FINAL: ActionMenu / debug / editmap /
            // wish / minigames follow the global style
            // (mockups 23-26). SortArmor alone stays
            // interim (declared fallback).
            // M5: Overmap follows the global style
            // (Modern MenuGrid document, mockup 01).
            // M6: Missions/Factions/Chat/Dialogue/Trade/
            // NpcMenu follow the global style (mockups
            // 03/04/22).
            // M7: Diary/Scores + the five managers follow
            // the global style (mockups 14/13).
            // M3: Bionics/Mutations/Medical/BodyStatus
            // follow the global style (Modern documents).
            // SortArmor stays interim (Modern `+` routes
            // to Equipment; declared fallback).
            // M4: Construction/Zones follow the global
            // style (Modern documents, mockups 09/10).
            | UiState::SortArmor => false,
            UiState::Inventory => {
                self.ui.effective_menu_style(MenuId::Inventory)
                    == MenuStyle::Modern
            }
            UiState::Crafting => {
                self.ui.effective_menu_style(MenuId::Crafting)
                    == MenuStyle::Modern
            }
            UiState::Character => {
                self.ui.effective_menu_style(MenuId::Character)
                    == MenuStyle::Modern
            }
            // Slice 8b: every remaining menu follows the
            // global style (selectors/palette/context via
            // `modern_selectors`, look/wait/log/main menu
            // via `modern_remaining` — both are the global
            // style; Options likewise).
            _ => global_modern,
        };
        let crafting = self.ui.state() == UiState::Crafting;
        if !global_modern && !menu_modern && !crafting {
            return Vec::new();
        }
        // One view build feeds HUD, menu payload and the
        // crafting verdict (the verdict evaluation is
        // `craft_requirements_message`'s, on this view).
        let view = self.ui_view(reg);
        let mut msgs = Vec::new();
        if global_modern
            && !classic_override
            && !self.ui.state().is_classic_interim()
        {
            msgs.push(MessageT::HudView(Box::new(self.ui.hud_view(&view))));
        }
        if menu_modern {
            let payload = match self.ui.state() {
                UiState::Options => self.ui.options_menu_view(),
                UiState::Inventory => {
                    // Verb entries for the cursor item,
                    // after the display model settles (the
                    // builder re-ensures; cursor_source
                    // must read the settled model). Ground
                    // source: no carried verbs (pick up
                    // first); repair offer recomputed on
                    // the settled cursor.
                    self.ui.sel_ensure(&view);
                    let mut view = view.clone();
                    // Non-carried sources (Ground/Adjacent/
                    // Vehicle): no carried verbs or repair.
                    let ground = self.ui.uni_source().is_noncarried();
                    let entries = if ground {
                        Vec::new()
                    } else {
                        match self.ui.cursor_source() {
                            Some(src) => self.item_action_entries(reg, src),
                            None => Vec::new(),
                        }
                    };
                    view.repair_offer = if ground {
                        None
                    } else {
                        self.ui
                            .cursor_source()
                            .and_then(|src| self.carried.get(src))
                            .and_then(|&(id, _)| self.repair_offer_for(reg, id))
                    };
                    self.ui.inventory_menu_view(&view, &entries)
                }
                UiState::CompareSelect | UiState::Compare => {
                    self.ui.compare_menu_view(&view)
                }
                UiState::RepairSelect => self.ui.repair_menu_view(&view),
                UiState::AdvancedInventory => self.ui.adv_menu_view(&view),
                UiState::RelatedRecipes => {
                    self.ui.related_menu_view(&view)
                }
                UiState::Crafting => self.ui.crafting_menu_view(&view),
                UiState::Character => self.ui.character_menu_view(&view),
                // Slice 8b menus. Pickup/Drop/DropAdjacent
                // in Modern are the FO4 transfer screen;
                // VerbSelect keeps the mockup-06 selector.
                UiState::Pickup | UiState::Drop | UiState::DropAdjacent => {
                    self.ui.transfer_menu_view(&view)
                }
                UiState::VerbSelect => self.ui.selector_menu_view(&view),
                UiState::ItemAction => self.ui.item_action_menu_view(&view),
                UiState::Palette => self.ui.palette_menu_view(),
                UiState::LookAround | UiState::Targeting => {
                    self.ui.look_menu_view(&view)
                }
                UiState::ExtendedDesc => {
                    self.ui.extended_desc_menu_view(&view)
                }
                UiState::WaitMenu => self.ui.wait_menu_view(&view),
                UiState::MessageLog => self.ui.log_menu_view(&view),
                UiState::MainMenu => self.ui.main_menu_menu_view(&view),
                UiState::ContextMenu => self.ui.context_menu_view(),
                // M1: Help + List items, born live-published.
                UiState::Help => self.ui.help_menu_view(),
                UiState::ListItems => self.ui.list_menu_view(&view),
                // Vehicle editing slice 1: interim generic
                // rows (slice 5 builds the real document).
                UiState::VehicleInteract => self.ui.vehicle_interact_menu_view(&view),
                // M2b Equipment (Modern-only, global style).
                UiState::Equipment => self.ui.equipment_menu_view(&view),
                // M3 Character family.
                UiState::Bionics => self.ui.bionics_menu_view(&view),
                UiState::Mutations => self.ui.mutations_menu_view(&view),
                UiState::Medical | UiState::BodyStatus => {
                    self.ui.medical_menu_view(&view)
                }
                // M4 Construction / Zones.
                UiState::Construction => {
                    self.ui.construction_menu_view(&view)
                }
                UiState::Zones => self.ui.zones_menu_view(&view),
                // M5 Overmap (MenuGrid sprite cells).
                UiState::Overmap => self.ui.overmap_menu_view(&view),
                // M6 Society (mockups 03/04/22).
                UiState::Missions => self.ui.missions_menu_view(&view),
                UiState::Factions => self.ui.factions_menu_view(&view),
                UiState::ChatMenu => self.ui.chat_menu_view(&view),
                UiState::ChatSelect => self.ui.chat_select_menu_view(&view),
                UiState::Dialogue => self.ui.dialogue_menu_view(&view),
                UiState::Trade => self.ui.trade_menu_view(&view),
                UiState::NpcMenu => self.ui.npc_menu_menu_view(&view),
                // M7 Managers hub + Diary (mockups 13/14).
                UiState::AutoPickup
                | UiState::Safemode
                | UiState::AutoNotes
                | UiState::Distraction
                | UiState::Colors => self.ui.managers_menu_view(&view),
                UiState::Diary | UiState::Scores => {
                    self.ui.diary_menu_view(&view)
                }
                // M8 Chargen + worldgen (mockups 20/21).
                UiState::CharGen => self.ui.chargen_menu_view(&view),
                UiState::WorldGen
                | UiState::WorldGenMods
                | UiState::WorldGenOptions => {
                    self.ui.worldgen_menu_view(&view)
                }
                UiState::TemplateSelect => {
                    self.ui.templates_menu_view(&view)
                }
                UiState::WorldManage => {
                    self.ui.world_manage_menu_view(&view)
                }
                // M9 Debug/editmap/wish + minigames +
                // ActionMenu (mockups 23-26).
                UiState::ActionMenu => {
                    self.ui.action_menu_view(&view)
                }
                UiState::DebugMenu
                | UiState::DebugMode
                | UiState::DebugPick
                | UiState::EditMap => {
                    self.ui.debug_menu_view(&view)
                }
                UiState::GameChoice
                | UiState::Sokoban
                | UiState::Minesweeper
                | UiState::LightsOn => {
                    self.ui.minigame_menu_view(&view)
                }
                UiState::Gameplay | UiState::SortArmor => {
                    unreachable!("menu_modern gates these states out")
                }
            };
            msgs.push(MessageT::MenuView(Box::new(payload)));
        }
        if crafting {
            if let Some(verdict) = self.ui.craft_verdict_view(&view) {
                msgs.push(MessageT::CraftRequirementsView(Box::new(
                    verdict.to_proto(),
                )));
            }
        }
        msgs
    }

    /// Publish the UI as messages: the pre-frame messages
    /// (above) immediately before their UiFrame. A store-write
    /// failure drops everything (no frame, no pairing
    /// messages — the pairing never dangles).
    pub fn ui_messages(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        let Some(frame) = self.refresh_ui(reg) else {
            return Vec::new();
        };
        let mut msgs = Vec::new();
        // Video options (slice 2): a queued pick rides
        // FIRST, before the pre-frame messages and the
        // UiFrame — whose grid still shows the confirmed
        // values, because the holder only moves on the
        // engine's VideoState echo (plan §2.1).
        if let Some(request) = self.ui.take_video_request() {
            msgs.push(MessageT::VideoSettingsRequest(Box::new(request)));
        }
        // F0 (plan §2.4): a queued style/toggle pick
        // rides the same way, before the pre-frame
        // messages — whose MenuView still shows the
        // confirmed publish value (the style itself
        // applied locally at pick time; see
        // `Ui::queue_ui_style_pick`).
        if let Some(request) = self.ui.take_ui_style_request() {
            msgs.push(MessageT::UiStyleRequest(Box::new(request)));
        }
        msgs.extend(self.ui_pre_frame_messages(reg));
        msgs.push(MessageT::UiFrame(Box::new(frame)));
        msgs
    }

    /// Apply the engine's authoritative `VideoState` echo
    /// (video options slice 2) and republish the UI so the
    /// Options rows show the confirmed (possibly clamped)
    /// values. The reply is the usual publish; outside
    /// Options it is one UiFrame with unchanged content.
    pub fn apply_video_state(
        &mut self,
        reg: &DefRegistry,
        state: &proto::VideoStateT,
    ) -> Vec<MessageT> {
        self.ui.apply_video_state(state);
        self.ui_messages(reg)
    }

    /// Apply the engine's authoritative `UiStyleRequest`
    /// (F0, plan §2.4 E2) and republish the UI so the
    /// Options rows + the seated style show the
    /// confirmed state. The reply is the usual publish;
    /// `ui_publish` does not gate sim publish (see
    /// `Ui::apply_ui_style_request`).
    pub fn apply_ui_style_request(
        &mut self,
        reg: &DefRegistry,
        req: &proto::UiStyleRequestT,
    ) -> Vec<MessageT> {
        self.ui.apply_ui_style_request(req);
        self.ui_messages(reg)
    }

    /// Attach the server-side file store (after the handshake
    /// told us the screen size) and publish the current state
    /// into it; returns the UiFrame notification to send.
    pub fn ui_attach_file(
        &mut self,
        reg: &DefRegistry,
        path: PathBuf,
        width: u32,
        height: u32,
    ) -> Result<UiFrameT, String> {
        self.ui
            .attach_file(path, width, height)
            .map_err(|e| format!("ui store: {e}"))?;
        self.refresh_ui(reg).ok_or_else(|| "ui publish failed".to_string())
    }

    /// Handle a Resize message: recreate the store at the new
    /// geometry and publish a full frame with the new size.
    /// A same-size resize is a no-op (no messages).
    pub fn apply_resize(&mut self, reg: &DefRegistry, width: u32, height: u32) -> Vec<MessageT> {
        if self.ui.size() == (width, height) || width == 0 || height == 0 {
            return Vec::new();
        }
        if let Err(e) = self.ui.resize(width, height) {
            eprintln!("sim: ui resize failed: {e}");
            return Vec::new();
        }
        self.ui_messages(reg)
    }

    /// Record a PickResult from the engine. A pick is a query
    /// answer (the engine ran the ray; gate 4.11): it is kept
    /// for the gates and never mutates the world — with ONE
    /// exception (menu-mouse, 2026-11-30): in LookAround, a
    /// hit pick is how a terrain CLICK reaches the sim (the
    /// engine cannot forward it as a MouseButton input — in
    /// UiInput a click inside the terrain rect is a world
    /// pick, not a UI click), so the look cursor moves to the
    /// picked tile (clamped to the look bounds, exactly like a
    /// movement key's `move_look` clamp) and the reply is one
    /// UiFrame. Every other state, a miss, and a re-pick of
    /// the tile already under the cursor only record and
    /// reply with nothing. The player never moves and no turn
    /// is consumed either way.
    pub fn apply_pick_result(
        &mut self,
        reg: &DefRegistry,
        pick: &PickResultT,
    ) -> Vec<MessageT> {
        self.last_pick = Some(pick.clone());
        // Slice 9: a hit pick in Modern Gameplay is the
        // right-clicked tile — open its contextual dropdown
        // (the button-2 press parked the anchor first).
        // Classic Gameplay picks still only record.
        if self.ui.state() == UiState::Gameplay && pick.hit && self.ui.modern_selectors() {
            if let Some(pos) = &pick.pos {
                return self.open_context_menu(reg, [pos.x, pos.y, pos.z]);
            }
            return Vec::new();
        }
        if self.ui.state() != UiState::LookAround || !pick.hit {
            return Vec::new();
        }
        let Some(pos) = &pick.pos else {
            return Vec::new();
        };
        let (lo, hi) = self.look_bounds();
        let target = [
            pos.x.clamp(lo[0], hi[0]),
            pos.y.clamp(lo[1], hi[1]),
            pos.z.clamp(lo[2], hi[2]),
        ];
        if target == self.ui.look_cursor() {
            return Vec::new();
        }
        self.ui.set_look_cursor(target);
        self.ui_messages(reg)
    }

    /// The current EnvironmentUpdate (this world's seq/epoch are
    /// filled in by the caller-visible builders below; this is
    /// the pure value for a given seq/epoch).
    pub fn environment_update(&self, seq: u64, epoch: u64) -> EnvironmentUpdateT {
        environment::build_environment(seq, epoch, self.game_turn, &self.weather)
    }

    /// Is an EnvironmentUpdate due at the current turn? (Only
    /// scenes with `environment = true` ever send one.)
    fn env_due(&self) -> bool {
        self.environment
            && (self.env_dirty
                || self.game_turn - self.last_env_turn >= environment::ENV_CADENCE_SECONDS)
    }

    /// Submaps changed since the last Snapshot/Delta send. S1:
    /// every submap is dirty until the first Snapshot.
    pub fn dirty_submaps(&self) -> &HashSet<(i32, i32, i32)> {
        &self.dirty
    }

    pub fn mark_dirty(&mut self, origin: (i32, i32, i32)) {
        self.dirty.insert(origin);
    }

    /// Build a Snapshot of the current state with the given
    /// seq/epoch. Pure: does not touch the send baseline (the
    /// mirror-invariant gate uses it to ask "what would a fresh
    /// Snapshot say right now?"). Reads the visibility cache —
    /// refreshed by `snapshot()`, `flush_turn()`,
    /// `advance_clock()` and `set_weather()`. Note the S2
    /// simplification: a Snapshot contains ALL scene submaps —
    /// the scene extent is the bubble; there is no view-window
    /// culling yet.
    pub fn build_snapshot(&self, reg: &DefRegistry, seq: u64, epoch: u64) -> SnapshotT {
        let blocks: Vec<SubmapBlockT> = self
            .blocks
            .iter()
            .enumerate()
            .map(|(bi, b)| self.build_block(reg, b, &self.vis[bi]))
            .collect();
        let mut snap = SnapshotT::default();
        snap.view_origin = Some(self.view_origin.clone());
        snap.view_radius = self.view_radius;
        snap.blocks = Some(blocks);
        snap.memory_blocks = self.build_memory_blocks();
        let entities = self.entities_wire(reg);
        snap.entities = if entities.is_empty() {
            None
        } else {
            Some(entities)
        };
        let vehicles = self.vehicles_wire();
        snap.vehicles = if vehicles.is_empty() {
            None
        } else {
            Some(vehicles)
        };
        snap.seq = seq;
        snap.epoch = epoch;
        snap.environment = if self.environment {
            Some(Box::new(self.environment_update(seq, epoch)))
        } else {
            None
        };
        let emitters = self.emitters_wire(reg);
        snap.emitters = if emitters.is_empty() {
            None
        } else {
            Some(emitters)
        };
        snap
    }

    /// Memory blocks in the fork exporter's shape
    /// (voxel_exporter.cpp build_memory_blocks): one block per
    /// submap holding at least one memorized-but-not-currently-
    /// visible tile; terrain/furniture only, lit MEMORIZED on
    /// those tiles and BLANK elsewhere in the block, seen 0,
    /// outside all false, no frac/tint. `None` when nothing is
    /// memorized out of sight.
    fn build_memory_blocks(&self) -> Option<Vec<SubmapBlockT>> {
        let mut by_origin: HashMap<(i32, i32, i32), Vec<([i32; 3], (u32, u32))>> = HashMap::new();
        for (pos, tf) in &self.memory {
            if self.visible.contains(pos) {
                continue;
            }
            by_origin
                .entry(submap_origin(*pos))
                .or_default()
                .push((*pos, *tf));
        }
        if by_origin.is_empty() {
            return None;
        }
        let mut origins: Vec<(i32, i32, i32)> = by_origin.keys().copied().collect();
        origins.sort();
        let mut blocks = Vec::with_capacity(origins.len());
        for origin in origins {
            let mut block = SubmapBlockT::default();
            block.origin = Some(v3(origin.0, origin.1, origin.2));
            let mut terrain = vec![0u32; TILES];
            let mut furniture = vec![0u32; TILES];
            let mut lit = vec![LitLevel::BLANK; TILES];
            for (pos, (ter, furn)) in &by_origin[&origin] {
                let i = idx((pos[0] - origin.0) as usize, (pos[1] - origin.1) as usize);
                terrain[i] = *ter;
                furniture[i] = *furn;
                lit[i] = LitLevel::MEMORIZED;
            }
            block.terrain = Some(terrain);
            block.furniture = Some(furniture);
            block.trap = Some(vec![0; TILES]);
            block.fields = Some(Vec::new());
            block.field_index = Some(vec![-1; TILES]);
            block.displayed_field = Some(vec![
                DisplayedFieldT {
                    field_type: 0,
                    intensity: 0
                };
                TILES
            ]);
            block.top_item = Some(vec![0; TILES]);
            block.item_count = Some(vec![0; TILES]);
            block.lit = Some(lit);
            block.seen = Some(vec![0; TILES]);
            block.has_graffiti = Some(vec![false; TILES]);
            block.outside = Some(vec![false; TILES]);
            block.light_frac = None;
            block.light_tint = None;
            blocks.push(block);
        }
        Some(blocks)
    }

    /// Record a Snapshot as sent: it becomes the diff baseline,
    /// the dirty set clears, and the player's submap at this
    /// Snapshot is remembered for shift detection. A piggybacked
    /// environment counts as sent at the current turn.
    fn record_sent(&mut self, snap: &SnapshotT) {
        self.seq = snap.seq;
        self.epoch = snap.epoch;
        self.last_blocks = snap.blocks.clone().unwrap_or_default();
        self.last_entities = snap.entities.clone().unwrap_or_default();
        self.last_vehicles = snap.vehicles.clone().unwrap_or_default();
        self.last_emitters = snap.emitters.clone().unwrap_or_default();
        self.last_snapshot_player_submap = self.player_pos().map(submap_index);
        self.dirty.clear();
        if snap.environment.is_some() {
            self.last_env_turn = self.game_turn;
            self.env_dirty = false;
        }
    }

    /// The initial Snapshot send (seq 1, epoch 1 on a fresh
    /// world) — the all-dirty first send.
    pub fn snapshot(&mut self, reg: &DefRegistry) -> SnapshotT {
        self.recompute_visibility(reg);
        let snap = self.build_snapshot(reg, self.seq + 1, self.epoch);
        self.record_sent(&snap);
        snap
    }

    // -----------------------------------------------------------------
    // Turn-loop support (S2): tile/entity access for the rules,
    // and the diff-shaped flush.
    // -----------------------------------------------------------------

    /// (block index, tile index) for an absolute tile pos, if the
    /// scene has a submap containing it.
    pub fn tile_at(&self, pos: [i32; 3]) -> Option<(usize, usize)> {
        let b = self.blocks.iter().position(|b| {
            b.origin.z == pos[2]
                && (b.origin.x..b.origin.x + SUBMAP as i32).contains(&pos[0])
                && (b.origin.y..b.origin.y + SUBMAP as i32).contains(&pos[1])
        })?;
        let o = &self.blocks[b].origin;
        Some((b, idx((pos[0] - o.x) as usize, (pos[1] - o.y) as usize)))
    }

    /// Terrain wire id at an absolute pos.
    pub fn terrain_at(&self, pos: [i32; 3]) -> Option<u32> {
        let (b, i) = self.tile_at(pos)?;
        Some(self.blocks[b].tiles[i].terrain)
    }

    /// The computed lit level at an absolute pos, from the
    /// visibility cache (S3/S5): what the wire currently says
    /// about the tile. `None` outside the scene or before the
    /// first recompute.
    pub fn lit_at(&self, pos: [i32; 3]) -> Option<LitLevel> {
        let (b, i) = self.tile_at(pos)?;
        self.vis.get(b).and_then(|v| v.lit.get(i)).copied()
    }

    /// Furniture wire id at an absolute pos (0 = none).
    pub fn furniture_at(&self, pos: [i32; 3]) -> Option<u32> {
        let (b, i) = self.tile_at(pos)?;
        Some(self.blocks[b].tiles[i].furniture)
    }

    /// Trap wire id at an absolute pos (0 = none).
    pub fn trap_at(&self, pos: [i32; 3]) -> Option<u32> {
        let (b, i) = self.tile_at(pos)?;
        Some(self.blocks[b].tiles[i].trap)
    }

    /// Set the terrain at an absolute pos and mark its submap
    /// dirty. Returns false if the pos is outside the scene.
    pub fn set_terrain(&mut self, pos: [i32; 3], terrain: u32) -> bool {
        let Some((b, i)) = self.tile_at(pos) else {
            return false;
        };
        self.blocks[b].tiles[i].terrain = terrain;
        let o = &self.blocks[b].origin;
        self.mark_dirty((o.x, o.y, o.z));
        true
    }

    /// Set the furniture at an absolute pos and mark its
    /// submap dirty (0 = no furniture). Returns false if the
    /// pos is outside the scene. (S6: the bash chain's
    /// furn_set goes through here.)
    pub fn set_furniture(&mut self, pos: [i32; 3], furniture: u32) -> bool {
        let Some((b, i)) = self.tile_at(pos) else {
            return false;
        };
        self.blocks[b].tiles[i].furniture = furniture;
        let o = &self.blocks[b].origin;
        self.mark_dirty((o.x, o.y, o.z));
        true
    }

    /// The item pile at an absolute pos, as its TOP stack:
    /// (uppermost item wire id, its count) — (0, 0) for an
    /// empty tile. Compat accessor for the pre-P3 consumers
    /// (destruction gate, scenario expectations) whose
    /// assertions are about the pile's top; the full model is
    /// `tile_stacks`.
    pub fn tile_items(&self, pos: [i32; 3]) -> Option<(u32, u16)> {
        let (b, i) = self.tile_at(pos)?;
        let t = &self.blocks[b].tiles[i];
        Some(t.top_stack().unwrap_or((0, 0)))
    }

    /// The tile's FULL ground stack list at an absolute pos
    /// (Parity P3, D4=A): (item def id, count) per stack, in
    /// pile order (last = top). Empty for an empty tile or an
    /// out-of-scene pos.
    pub fn tile_stacks(&self, pos: [i32; 3]) -> Vec<(u32, u16)> {
        match self.tile_at(pos) {
            Some((b, i)) => self.blocks[b].tiles[i].items.clone(),
            None => Vec::new(),
        }
    }

    /// Add `count` units of `item` to the tile's pile (merge
    /// or new stack — see `TileState::add_item`) and mark its
    /// submap dirty. Returns false if the pos is outside the
    /// scene.
    pub fn add_tile_item(&mut self, pos: [i32; 3], item: u32, count: u16) -> bool {
        let Some((b, i)) = self.tile_at(pos) else {
            return false;
        };
        self.blocks[b].tiles[i].add_item(item, count);
        let o = &self.blocks[b].origin;
        self.mark_dirty((o.x, o.y, o.z));
        true
    }

    /// Remove up to `count` units of `item` from the tile's
    /// pile and mark its submap dirty; returns the units
    /// actually removed (0 if the pos is outside the scene or
    /// the kind is absent).
    pub fn remove_tile_item(&mut self, pos: [i32; 3], item: u32, count: u16) -> u16 {
        let Some((b, i)) = self.tile_at(pos) else {
            return 0;
        };
        let taken = self.blocks[b].tiles[i].remove_item(item, count);
        if taken > 0 {
            let o = &self.blocks[b].origin;
            self.mark_dirty((o.x, o.y, o.z));
        }
        taken
    }

    /// The player's current position: the player entity's pos
    /// (the entity list is the source of truth once spawned),
    /// falling back to the scene's `player` key.
    pub fn player_pos(&self) -> Option<[i32; 3]> {
        if let Some(id) = self.player_id {
            if let Some(e) = self.entities.iter().find(|e| e.id == id) {
                if let Some(p) = &e.pos {
                    return Some([p.x, p.y, p.z]);
                }
            }
        }
        self.player_pos
    }

    /// Move any entity to `pos`, updating facing from the
    /// horizontal step: LEFT if dx < 0, RIGHT if dx > 0,
    /// unchanged if dx == 0 (§2.4: facing is the horizontal
    /// flip only). No submap is dirtied — entities are not
    /// tile state; the entity diff carries the move.
    pub fn set_entity_pos(&mut self, id: u64, pos: [i32; 3]) {
        if let Some(idx) = self.entities.iter().position(|e| e.id == id) {
            self.set_entity_pos_at(idx, pos);
        }
    }

    /// Move the entity at store index `idx` (the E1 by-index
    /// path for `tick_creatures`, which already holds the index
    /// — same facing rule, no second linear find).
    pub fn set_entity_pos_at(&mut self, idx: usize, pos: [i32; 3]) {
        if let Some(e) = self.entities.get_mut(idx) {
            let dx = e.pos.as_ref().map_or(0, |p| pos[0] - p.x);
            if dx < 0 {
                e.facing = Facing::LEFT;
            } else if dx > 0 {
                e.facing = Facing::RIGHT;
            }
            e.pos = Some(v3(pos[0], pos[1], pos[2]));
        }
    }

    /// Move the player entity to `pos` (§3.2 facing rule, via
    /// `set_entity_pos`).
    pub fn set_player_pos(&mut self, pos: [i32; 3]) {
        if let Some(old) = self.player_pos {
            let d = (pos[0] - old[0], pos[1] - old[1]);
            if d != (0, 0) {
                self.player_dir = (d.0.signum(), d.1.signum());
            }
        }
        if let Some(id) = self.player_id {
            self.set_entity_pos(id, pos);
        }
        self.player_pos = Some(pos);
    }

    /// True if a creature entity (not the player) occupies `pos`.
    pub fn creature_at(&self, pos: [i32; 3]) -> bool {
        self.creature_id_at(pos).is_some()
    }

    /// The creature entity (not the player) occupying `pos`.
    pub fn creature_id_at(&self, pos: [i32; 3]) -> Option<u64> {
        self.entities
            .iter()
            .find(|e| {
                Some(e.id) != self.player_id
                    && e.pos
                        .as_ref()
                        .is_some_and(|p| p.x == pos[0] && p.y == pos[1] && p.z == pos[2])
            })
            .map(|e| e.id)
    }

    /// Any entity (player included) occupying `pos`.
    pub fn entity_at(&self, pos: [i32; 3]) -> Option<u64> {
        self.entities
            .iter()
            .find(|e| {
                e.pos
                    .as_ref()
                    .is_some_and(|p| p.x == pos[0] && p.y == pos[1] && p.z == pos[2])
            })
            .map(|e| e.id)
    }

    /// An entity's absolute position.
    pub fn entity_pos(&self, id: u64) -> Option<[i32; 3]> {
        self.entities
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.pos.as_ref())
            .map(|p| [p.x, p.y, p.z])
    }

    /// An entity's max HP: the player's pool, or its monster
    /// def's `hp` (fallback `DEFAULT_MONSTER_HP`).
    pub fn max_hp(&self, reg: &DefRegistry, id: u64) -> i32 {
        if Some(id) == self.player_id {
            return PLAYER_MAX_HP;
        }
        self.entities
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| reg.def_by_id(Kind::Monster, e.type_def))
            .and_then(|d| d.hp)
            .unwrap_or(DEFAULT_MONSTER_HP)
    }

    /// An entity's current sim HP (0 if unknown/dead).
    pub fn current_hp(&self, id: u64) -> i32 {
        self.hp.get(&id).copied().unwrap_or(0)
    }

    /// Recompute an entity's wire `hp_frac` from its sim HP:
    /// round(255 * hp / max), clamped to 0..=255.
    pub fn sync_hp_frac(&mut self, reg: &DefRegistry, id: u64) {
        let max = self.max_hp(reg, id);
        let hp = self.current_hp(id).clamp(0, max.max(1));
        let frac = if max > 0 {
            ((hp * 255 + max / 2) / max).clamp(0, 255) as u8
        } else {
            0
        };
        if let Some(e) = self.entities.iter_mut().find(|e| e.id == id) {
            e.hp_frac = frac;
        }
    }

    /// Slice 10 chargen/worldgen view data: built while
    /// a new-game state or the MainMenu is up (the
    /// managers-view shape). Catalogs come from the
    /// imported profession/skill/scenario tables,
    /// filtered by the session scenario + meta-progress.

    // -----------------------------------------------------
    // Classic-menus slice 11: NPC chat/dialogue/trade view
    // data + pricing. Execution lives in rules.rs
    // (execute_chat_action / execute_dialogue_action /
    // execute_trade_action / execute_npc_menu_action).
    // -----------------------------------------------------

    /// NPC at a tile, if any.
    pub fn npc_at(&self, pos: [i32; 3]) -> Option<u64> {
        self.creature_id_at(pos)
            .filter(|id| self.npcs.is_npc(*id))
    }

    /// Talkable NPCs (game::chat): same z, visible,
    /// rl_dist <= SEEX*2 (24). Sorted by distance, then id
    /// (creature_select_menu order is bubble order; the
    /// sim's is declared deterministic).
    pub fn talkable_npcs(&self) -> Vec<u64> {
        let Some(player) = self.player_pos() else {
            return Vec::new();
        };
        let mut out: Vec<(i32, u64)> = Vec::new();
        for npc in &self.npcs.npcs {
            let Some(pos) = self.entity_pos(npc.entity_id) else {
                continue;
            };
            if pos[2] != player[2] || !self.visible.contains(&pos) {
                continue;
            }
            let dist = (pos[0] - player[0]).abs().max((pos[1] - player[1]).abs());
            if dist <= 24 {
                out.push((dist, npc.entity_id));
            }
        }
        out.sort();
        out.into_iter().map(|(_, id)| id).collect()
    }

    /// The chat menu entries (game::chat bounded set):
    /// Talk (when someone is talkable), follower guard /
    /// follow orders, Yell, Yell a sentence, Emote.
    /// CDDA's activity/seminar/mount/danger entries need
    /// systems the sim lacks — named gaps, not listed.
    pub fn chat_entries(&self) -> Vec<crate::npc::ChatEntry> {
        use crate::npc::{ChatEntry, ChatKind, OrderKind};
        let mut entries = Vec::new();
        let talkable = self.talkable_npcs();
        if talkable.len() == 1 {
            if let Some(npc) = self.npcs.get(talkable[0]) {
                entries.push(ChatEntry {
                    key: 't',
                    label: format!("Talk to {}", npc.name),
                    kind: ChatKind::Talk,
                });
            }
        } else if talkable.len() > 1 {
            entries.push(ChatEntry {
                key: 't',
                label: "Talk to…".to_string(),
                kind: ChatKind::Talk,
            });
        }
        let followers: Vec<&crate::npc::Npc> = self
            .npcs
            .npcs
            .iter()
            .filter(|n| n.is_ally())
            .collect();
        if followers.iter().any(|n| n.is_following()) {
            entries.push(ChatEntry {
                key: 'g',
                label: "Tell your followers to guard".to_string(),
                kind: ChatKind::Order(OrderKind::Guard),
            });
        }
        if followers
            .iter()
            .any(|n| n.attitude == crate::npc::NpcAttitude::Guard)
        {
            entries.push(ChatEntry {
                key: 'f',
                label: "Tell your guards to follow".to_string(),
                kind: ChatKind::Order(OrderKind::Follow),
            });
        }
        entries.push(ChatEntry {
            key: 'a',
            label: "Yell".to_string(),
            kind: ChatKind::Yell,
        });
        entries.push(ChatEntry {
            key: 'b',
            label: "Yell a sentence".to_string(),
            kind: ChatKind::YellSentence,
        });
        entries.push(ChatEntry {
            key: 'E',
            label: "Emote".to_string(),
            kind: ChatKind::Emote,
        });
        entries
    }

    pub fn dialogue_view(&self) -> Option<crate::ui::DialogueView> {
        use crate::npc::DialogueEffect as E;
        use crate::ui::DialogueSideAction as A;
        let session = self.dialogue.as_ref()?;
        let npc = self.npcs.get(session.npc_id)?;
        let op = &npc.opinion;
        Some(crate::ui::DialogueView {
            name: npc.name.clone(),
            faction_name: self.faction_display_name(&npc.faction),
            opinion_line: format!(
                "Trust {}, Fear {}, Value {}, Anger {}",
                op.trust, op.fear, op.value, op.anger
            ),
            line: session.line.clone(),
            responses: session
                .responses
                .iter()
                .map(|r| r.text.clone())
                .collect(),
            hotkeys: crate::npc::response_hotkeys(session.responses.len()),
            attitude_label: npc.attitude.label().to_string(),
            health_pct: self.npc_health_pct(session.npc_id),
            // M6 side-button classification (D7): a button
            // is live exactly when the current topic offers
            // the mirroring Classic response. Follow =
            // suggest-follow entry or stop-guard; Wait =
            // assign-guard. Trial responses themselves stay
            // list-only (no bypassing the persuasion pick).
            response_actions: session
                .responses
                .iter()
                .map(|r| match r.effect {
                    E::StartTrade => A::Trade,
                    E::AssignGuard => A::Wait,
                    E::StopGuard => A::Follow,
                    _ => match r.next_topic {
                        "TALK_MISSION_LIST" | "TALK_MISSION_INQUIRE" => {
                            A::AskMission
                        }
                        "TALK_SUGGEST_FOLLOW" => A::Follow,
                        _ => A::Other,
                    },
                })
                .collect(),
        })
    }

    /// NPC health as a percentage of PLAYER_MAX_HP (the
    /// bounded NPC HP pool), for the M6 side panel.
    fn npc_health_pct(&self, npc_id: u64) -> i32 {
        let hp = self.hp.get(&npc_id).copied().unwrap_or(PLAYER_MAX_HP);
        (hp.max(0) * 100 / PLAYER_MAX_HP.max(1)).min(100)
    }

    /// CDDA `npc_trading::adjusted_price` bounded: base
    /// price_cents, net_price_adjustment over INT + speech
    /// (price_adjustment skill curve), price *= 1 +
    /// 0.25*adjust, ceil. Faction price rules and the
    /// NPC's per-item `value()` are not modelled (declared).
    pub fn trading_price_cents(
        &self,
        reg: &DefRegistry,
        npc: &crate::npc::Npc,
        item_id: u32,
        npc_sells: bool,
    ) -> i64 {
        let base = reg
            .def_by_id(Kind::Item, item_id)
            .and_then(|d| d.item.as_ref())
            .and_then(|i| i.price_cents)
            .unwrap_or(0);
        if base <= 0 {
            return 0;
        }
        let (seller_int, buyer_int, seller_speech, buyer_speech) = if npc_sells {
            (
                npc.intelligence,
                self.player_stats.intelligence,
                npc.speech,
                self.player_skill("speech") as i32,
            )
        } else {
            (
                self.player_stats.intelligence,
                npc.intelligence,
                self.player_skill("speech") as i32,
                npc.speech,
            )
        };
        let int_diff = seller_int - buyer_int;
        let int_adj = 1.0 + 0.05 * int_diff.abs().min(19) as f64;
        let barter = (seller_speech - buyer_speech).clamp(-5, 5);
        let skill = barter.abs().min(5) as f64;
        let val = 0.045 * skill * skill - 0.025 * skill + 1.0;
        let soc_adj = if barter >= 0 { val } else { 1.0 / val };
        let adjust = if int_diff >= 0 {
            int_adj * soc_adj
        } else {
            soc_adj / int_adj
        };
        let adjust = if npc_sells { adjust } else { -1.0 / adjust };
        (base as f64 * (1.0 + 0.25 * adjust)).ceil() as i64
    }

    /// wants_to_buy bounded: TRADER_AVOID / priceless items
    /// are never bought.
    pub fn npc_will_buy(&self, reg: &DefRegistry, item_id: u32) -> bool {
        let Some(def) = reg.def_by_id(Kind::Item, item_id) else {
            return false;
        };
        let price = def
            .item
            .as_ref()
            .and_then(|i| i.price_cents)
            .unwrap_or(0);
        price > 0
            && !def
                .item
                .as_ref()
                .map(|i| i.flags.iter().any(|f| f == "TRADER_AVOID"))
                .unwrap_or(false)
    }

    pub fn trade_view(&self, reg: &DefRegistry) -> Option<crate::ui::TradeView> {
        let npc = self.npcs.get(self.trade_npc?)?;
        let npc_rows = npc
            .items
            .iter()
            .map(|&(id, count)| crate::ui::TradeRow {
                name: Self::item_display_name(reg, id),
                count,
                price_cents: self.trading_price_cents(reg, npc, id, true),
                sellable: true,
            })
            .collect();
        let player_rows = self
            .carried_items()
            .iter()
            .map(|&(id, count)| crate::ui::TradeRow {
                name: Self::item_display_name(reg, id),
                count,
                price_cents: self.trading_price_cents(reg, npc, id, false),
                sellable: self.npc_will_buy(reg, id),
            })
            .collect();
        Some(crate::ui::TradeView {
            npc_name: npc.name.clone(),
            faction_name: self.faction_display_name(&npc.faction),
            attitude_label: npc.attitude.label().to_string(),
            npc_rows,
            player_rows,
            exchange: npc.exchanges_freely(),
            owed_cents: npc.opinion.owed as i64,
            credit_cents: npc.max_credit_extended().min(1_000_000_000),
        })
    }

    /// npc_menu entries (bounded): Talk, Swap positions,
    /// Push away, Examine wounds, Examine status, Trade
    /// (ally), Attack. Use-item-on / sort-armor / disarm /
    /// steal are named gaps.
    pub fn npc_menu_view(&self) -> Option<crate::ui::NpcMenuView> {
        let npc = self.npcs.get(self.npc_menu_target?)?;
        let mut entries = vec![
            ('t', "Talk".to_string(), true),
            (
                's',
                "Swap positions".to_string(),
                npc.is_ally() || npc.opinion.trust >= 0,
            ),
            (
                'p',
                "Push away".to_string(),
                npc.attitude != crate::npc::NpcAttitude::Hostile,
            ),
            ('w', "Examine wounds".to_string(), true),
            ('e', "Examine status".to_string(), true),
        ];
        if npc.is_ally() {
            entries.push(('b', "Trade".to_string(), true));
        }
        entries.push(('a', "Attack".to_string(), true));
        Some(crate::ui::NpcMenuView {
            name: npc.name.clone(),
            entries,
            faction_name: self.faction_display_name(&npc.faction),
            attitude_label: npc.attitude.label().to_string(),
            health_pct: self.npc_health_pct(npc.entity_id),
            opinion_line: format!(
                "Trust {}, Fear {}, Value {}, Anger {}",
                npc.opinion.trust, npc.opinion.fear, npc.opinion.value,
                npc.opinion.anger
            ),
        })
    }

    pub fn chargen_view(&self, reg: &DefRegistry) -> crate::chargen::ChargenView {
        use crate::chargen::*;
        if !self.ui.state().is_new_game() && self.ui.state() != UiState::MainMenu {
            return ChargenView::default();
        }
        let session = self.new_game.clone();
        let (scenario_id, meta, male, outfit_male) = match &session {
            Some(s) => (
                s.build.scenario.clone(),
                s.world.meta_progress,
                s.build.male,
                s.build.outfit_male,
            ),
            None => ("evacuee".to_string(), true, true, true),
        };
        let professions = permitted_professions(reg, &scenario_id, meta)
            .into_iter()
            .map(|p| prof_row(p, male, outfit_male))
            .collect();
        let hobbies = reg
            .professions()
            .iter()
            .filter(|p| p.hobby)
            .filter(|p| !(meta && p.requirement.is_some()))
            .map(|p| prof_row(p, male, outfit_male))
            .collect();
        let scenarios = reg
            .scenarios()
            .iter()
            .filter(|s| !(meta && s.requirement.is_some()))
            .map(|s| ScenRow {
                id: s.id.clone(),
                name: s.name.clone(),
                description: s.description.clone().unwrap_or_default(),
                points: s.point_cost(),
                start_name: s.start_name.clone().unwrap_or_default(),
            })
            .collect();
        let forbidden: Vec<String> = reg
            .scenario(&scenario_id)
            .map(|s| s.forbidden_traits.clone())
            .unwrap_or_default();
        let traits = reg
            .mutations()
            .iter()
            .filter(|m| m.starting_trait && m.valid && m.player_display)
            .filter(|m| !forbidden.contains(&m.id))
            .map(|m| TraitRow {
                id: m.id.clone(),
                name: m.name.clone(),
                description: m.description.clone().unwrap_or_default(),
                points: m.points.unwrap_or(0),
            })
            .collect();
        let skills = reg
            .skills()
            .iter()
            .filter(|k| k.display_category.as_deref() != Some("none"))
            .map(|k| SkillRow {
                id: k.id.clone(),
                name: k.name.clone(),
                description: k.description.clone().unwrap_or_default(),
            })
            .collect();
        let locations = reg
            .scenario(&scenario_id)
            .map(|s| {
                s.allowed_locs
                    .iter()
                    .map(|id| {
                        let name = reg
                            .start_location(id)
                            .map(|l| l.name.clone())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| id.clone());
                        (id.clone(), name)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (locked_traits, points_line, overspend, unspent) = match &session {
            Some(s) => (
                s.build.locked_traits(reg),
                points_line(s.pool, reg, &s.build),
                overspend_popup(s.pool, reg, &s.build).map(str::to_string),
                has_unspent(s.pool, reg, &s.build),
            ),
            None => (Vec::new(), String::new(), None, false),
        };
        ChargenView {
            session,
            professions,
            hobbies,
            scenarios,
            traits,
            skills,
            templates: self.templates.iter().map(|t| t.name.clone()).collect(),
            locations,
            locked_traits,
            points_line,
            overspend,
            unspent,
        }
    }

    /// Slice 10: clear carried/worn/wielded (created
    /// character gear replaces the scene stand-in's).
    pub fn clear_carried(&mut self) {
        self.carried.clear();
        self.worn.clear();
        self.wielded = None;
    }

    /// Slice 10 SPAWN_DENSITY: scale the scene monster
    /// population at game start (declared scene-population
    /// scaling). Duplicates copy existing monsters onto
    /// free passable tiles near them; excess removes from
    /// the end. Deterministic (world RNG).
    pub fn scale_monster_population(&mut self, reg: &DefRegistry, density: f32) {
        let monsters: Vec<(u64, u32, Option<String>, [i32; 3])> = self
            .entities
            .iter()
            .filter(|e| Some(e.id) != self.player_id)
            .map(|e| {
                let pos = e
                    .pos
                    .as_ref()
                    .map(|p| [p.x, p.y, p.z])
                    .unwrap_or([0, 0, 0]);
                (e.id, e.type_def, e.sprite_id.clone(), pos)
            })
            .collect();
        if monsters.is_empty() {
            return;
        }
        let target = ((monsters.len() as f32 * density).round() as usize).min(200);
        if target < monsters.len() {
            let remove: Vec<u64> = monsters[target..].iter().map(|m| m.0).collect();
            self.entities.retain(|e| !remove.contains(&e.id));
            for id in remove {
                self.hp.remove(&id);
            }
            return;
        }
        let mut spawned = monsters.len();
        let mut guard = 0;
        while spawned < target && guard < 4000 {
            guard += 1;
            let (_, _, sprite, pos) =
                &monsters[(self.rng.below(monsters.len() as u64)) as usize];
            let Some(sprite) = sprite.clone() else {
                break;
            };
            let dx = self.rng.below(9) as i32 - 4;
            let dy = self.rng.below(9) as i32 - 4;
            let at = [pos[0] + dx, pos[1] + dy, pos[2]];
            if self.entity_at(at).is_some() || !self.passable(reg, at) {
                continue;
            }
            if self.spawn_monster(reg, &sprite, at).is_some() {
                spawned += 1;
            }
        }
    }

    /// Slice 10 ITEM_SPAWNRATE: scale ground stack counts
    /// at game start (declared). Stacks rounding to zero
    /// are removed.
    pub fn scale_ground_items(&mut self, rate: f32) {
        if (rate - 1.0).abs() < f32::EPSILON {
            return;
        }
        for block in &mut self.blocks {
            let mut changed = false;
            for tile in &mut block.tiles {
                let before = tile.items.len();
                tile.items.retain_mut(|(_, count)| {
                    let next = (*count as f32 * rate).round();
                    if next < 1.0 {
                        false
                    } else {
                        *count = (next as u16).max(1);
                        true
                    }
                });
                if tile.items.len() != before {
                    changed = true;
                }
            }
            if changed {
                self.dirty
                    .insert((block.origin.x, block.origin.y, block.origin.z));
            }
        }
    }

    /// Slice 10 MONSTER_RESILIENCE: scale monster HP.
    pub fn scale_monster_hp(&mut self, reg: &DefRegistry, pct: i32) {
        if pct == 100 {
            return;
        }
        let ids: Vec<u64> = self
            .entities
            .iter()
            .filter(|e| Some(e.id) != self.player_id)
            .map(|e| e.id)
            .collect();
        for id in ids {
            if let Some(hp) = self.hp.get_mut(&id) {
                *hp = ((*hp as i64 * pct as i64) / 100).max(1) as i32;
            }
            self.sync_hp_frac(reg, id);
        }
    }

    /// Slice 10 BLACK_ROAD (Surrounded start): zombies on
    /// free passable tiles around the player.
    pub fn spawn_surrounded(&mut self, reg: &DefRegistry, count: usize) {
        let Some(pos) = self.player_pos() else {
            return;
        };
        let mut spawned = 0;
        let mut guard = 0;
        while spawned < count && guard < 2000 {
            guard += 1;
            let dx = self.rng.below(13) as i32 - 6;
            let dy = self.rng.below(13) as i32 - 6;
            if dx.abs() < 3 && dy.abs() < 3 {
                continue;
            }
            let at = [pos[0] + dx, pos[1] + dy, pos[2]];
            if self.entity_at(at).is_some() || !self.passable(reg, at) {
                continue;
            }
            if self.spawn_monster(reg, "mon_zombie", at).is_some() {
                spawned += 1;
            }
        }
    }

    /// Spawn a monster at runtime (S5): the mechanism S7's
    /// scenario/script spawns will call — game-side, exactly
    /// like the real game, where a spawn is an internal event
    /// and the wire only sees the resulting entity diff (the
    /// next flush's Delta carries it in `entity_updates`; it
    /// does NOT wait for a Snapshot). Returns the new entity
    /// id, or `None` if the type is not a Monster def or the
    /// pos is outside the scene. Sprite = the monster's
    /// string id (§2.4); overlays empty (no grounded source —
    /// the def table carries no overlay data).
    pub fn spawn_monster(
        &mut self,
        reg: &DefRegistry,
        type_id: &str,
        pos: [i32; 3],
    ) -> Option<u64> {
        let type_def = reg.id_of(Kind::Monster, type_id);
        if type_def == 0 || self.tile_at(pos).is_none() {
            return None;
        }
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        let mut e = EntityT::default();
        e.id = id;
        e.type_def = type_def;
        e.sprite_id = Some(type_id.to_string());
        e.pos = Some(v3(pos[0], pos[1], pos[2]));
        e.facing = Facing::NONE;
        e.overlays = None;
        e.hp_frac = 255;
        e.flags = 0;
        self.entities.push(e);
        let max = self.max_hp(reg, id);
        self.hp.insert(id, max);
        Some(id)
    }

    /// Deal `damage` to an entity. Returns true if it died.
    /// The player's HP floors at `PLAYER_HP_FLOOR` (no
    /// game-over state in S5); a monster at HP <= 0 dies:
    /// removed from the entity list (the differ emits
    /// `entity_removed`) and its corpse item lands on its
    /// tile — the game's own outcome: `monster::die` drops a
    /// corpse item via `mdeath::normal` (0.I-1 monster.cpp:
    /// 3096-3098), whose item type is `corpse`. The corpse
    /// joins the tile's stack list as its own stack (Parity
    /// P3, D4=A), appended last — the newest item is the
    /// uppermost, so it is what the wire's top_item pair and
    /// the item billboards show.
    pub fn damage_entity(&mut self, reg: &DefRegistry, id: u64, damage: i32) -> bool {
        if damage <= 0 || !self.hp.contains_key(&id) {
            return false;
        }
        let is_player = Some(id) == self.player_id;
        if is_player {
            // Lane P2: player damage lands on ONE body part,
            // picked from `HIT_PART_WEIGHTS` with the seeded
            // RNG (one draw per hit — the draw order stays
            // fixed per input log). The part floors at 0; the
            // aggregate pool keeps the pre-P2 no-death floor
            // (the sim has no game-over state — see
            // `PLAYER_HP_FLOOR`), and the player never dies
            // here, exactly as before.
            let part = self.pick_hit_part();
            self.player_parts[part] = (self.player_parts[part] - damage).max(0);
            // Slice 2b damage source: worn armor covering
            // the hit part can be damaged by the hit
            // (CDDA item::damage_armor_durability). The
            // sim's damage carries no type, so bash
            // resistance is the armor's own resist for
            // every player damage source (monster melee
            // and fire fields both land here) — declared.
            // No armor mitigation is applied to the player
            // damage itself (pre-existing sim model; this
            // slice adds condition, not mitigation).
            self.damage_worn_armor(reg, part, damage);
            self.refresh_player_aggregate(reg);
            return false;
        }
        let new_hp = {
            let hp = self.hp.get_mut(&id).expect("checked above");
            *hp -= damage;
            *hp
        };
        if new_hp <= 0 {
            self.kill_entity(reg, id);
            return true;
        }
        self.sync_hp_frac(reg, id);
        false
    }

    /// Worn-armor condition damage from one hit on
    /// `part` (slice 2b): CDDA's logistic chance
    /// (item.cpp `damage_armor_durability`): resist =
    /// FRAGILE ? own*0.6666 : max(10, own*1.3333);
    /// chance = 0.8/(1+exp(-(damage-resist))) divided by
    /// the covered body-part count; STURDY items are
    /// immune below their resist. One RNG draw per
    /// covering worn stack, in worn order. A damaged
    /// stack takes one damage step (1000); exceeding the
    /// ceiling destroys one unit.
    fn damage_worn_armor(&mut self, reg: &DefRegistry, part: usize, damage: i32) {
        const PART_COVERS: [&str; 6] =
            ["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"];
        let cover = PART_COVERS[part];
        for id in self.worn.clone() {
            let Some(def) = reg.def_by_id(Kind::Item, id) else {
                continue;
            };
            let Some(info) = def.item.as_ref() else {
                continue;
            };
            let covering: Vec<&crate::defs::ArmorPortion> = info
                .armor
                .iter()
                .filter(|p| p.covers.iter().any(|c| c == cover))
                .collect();
            if covering.is_empty() {
                continue;
            }
            if info.flags.iter().any(|f| f == "UNBREAKABLE") {
                continue;
            }
            // The armor's own bash resist on this part:
            // the strongest covering portion (CDDA rolls
            // per material cover; bounded to the portion
            // value the property lines print).
            let own = covering
                .iter()
                .filter_map(|p| reg.portion_protection(info, p, "bash"))
                .fold(0.0f32, f32::max);
            let fragile = info.flags.iter().any(|f| f == "FRAGILE");
            let sturdy = info.flags.iter().any(|f| f == "STURDY");
            let resist = if fragile {
                own * 0.6666
            } else {
                (own * 1.3333).max(10.0)
            };
            if sturdy && (damage as f32) < resist {
                continue;
            }
            let covered_parts: std::collections::HashSet<&str> = info
                .armor
                .iter()
                .flat_map(|p| p.covers.iter().map(String::as_str))
                .collect();
            let chance = 0.8
                / (1.0 + (-(damage as f32 - resist)).exp())
                / covered_parts.len().max(1) as f32;
            let roll = (self.rng.next_u64() % 1_000_000) as f32 / 1_000_000.0;
            if roll < chance {
                let name = Self::item_display_name(reg, id);
                if self.mod_item_damage(reg, id, crate::defs::ITEM_DAMAGE_STEP) {
                    self.log(format!("Your {name} is destroyed!"));
                } else {
                    let adj = reg.condition_adjective(def, self.item_damage(id));
                    if adj.is_empty() {
                        self.log(format!("Your {name} is damaged!"));
                    } else {
                        self.log(format!("Your {name} is {adj}!"));
                    }
                }
            }
        }
    }

    /// Pick the body part a hit on the player lands on
    /// (Lane P2): one seeded-RNG draw against
    /// `HIT_PART_WEIGHTS`.
    fn pick_hit_part(&mut self) -> usize {
        let mut roll = (self.rng.next_u64() % 100) as i32;
        for (part, w) in HIT_PART_WEIGHTS.iter().enumerate() {
            roll -= w;
            if roll < 0 {
                return part;
            }
        }
        BP_TORSO
    }

    /// Recompute the player's aggregate `hp` entry from the
    /// body parts (Lane P2): the mean of the six parts,
    /// floored at `PLAYER_HP_FLOOR` (the no-death lie, kept
    /// at the aggregate level) and capped at
    /// `PLAYER_MAX_HP`; then re-sync the wire frac. Parts
    /// themselves floor at 0 — a part can read empty in the
    /// sidebar while the avatar walks, which is the honest
    /// picture of a sim with part damage but no death state.
    pub fn refresh_player_aggregate(&mut self, reg: &DefRegistry) {
        let Some(pid) = self.player_id else {
            return;
        };
        let sum: i32 = self.player_parts.iter().sum();
        let agg = ((sum + 3) / 6).clamp(PLAYER_HP_FLOOR, PLAYER_MAX_HP);
        self.hp.insert(pid, agg);
        self.sync_hp_frac(reg, pid);
    }

    /// Total carried weight in grams (Lane P2): sum over the
    /// carried stacks of the P1 item data's `weight_g` ×
    /// count. An item whose def carries no weight counts 0
    /// (the registry's data is the authority; nothing is
    /// invented per item).
    pub fn carried_weight_g(&self, reg: &DefRegistry) -> u64 {
        // Slice 3: contents of carried containers weigh
        // too (CDDA item weight includes contained weight).
        let contents_g: u64 = self
            .carried
            .iter()
            .map(|&(id, _)| self.container_contents_weight_g(reg, id))
            .sum();
        contents_g
            + self
                .carried
                .iter()
                .map(|&(id, n)| {
                    reg.def_by_id(Kind::Item, id)
                        .and_then(|d| d.item.as_ref())
                        .and_then(|it| it.weight_g)
                        .unwrap_or(0)
                        * n as u64
                })
                .sum::<u64>()
    }

    // -----------------------------------------------------------------
    // Classic-menus slice 3: container contents + volume capacity.
    //
    // CDDA model: `Character::volume_capacity` = wielded
    // weapon's `get_total_capacity` + worn outfit's
    // (character.cpp:8883-8888); `volume_carried` =
    // capacity - `free_space` (character.cpp:8919-8922),
    // i.e. the pocket space in use. DECLARED bounded
    // deviation: the sim's carried list has no pocket
    // assignment and scenes seed containers unworn, so
    // capacity counts CONTAINER pockets of EVERY carried
    // stack (worn, wielded, or plain carried — Joey's
    // "worn/carried container volume"), and used volume
    // is the carried stacks that are neither worn nor
    // wielded nor themselves containers (those sit in
    // pockets in CDDA terms) plus the contents volume of
    // carried containers. A container's own volume never
    // counts against the space it provides.
    // -----------------------------------------------------------------

    /// Contents stacks of container kind `id` (empty slice
    /// when it holds nothing / is not a container).
    pub fn container_contents(&self, id: u32) -> &[(u32, u16)] {
        self.container_contents
            .get(&id)
            .map_or(&[], |v| v.as_slice())
    }

    /// Per-unit CONTAINER pocket capacity of item `id`
    /// (ml; 0 = not a container).
    pub fn container_capacity_ml(&self, reg: &DefRegistry, id: u32) -> u64 {
        reg.def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
            .map_or(0, |it| it.container_capacity_ml())
    }

    /// Whether item `id` is a container (CONTAINER pockets
    /// with volume in its def).
    pub fn is_container(&self, reg: &DefRegistry, id: u32) -> bool {
        self.container_capacity_ml(reg, id) > 0
    }

    /// Contents-pool capacity for container kind `id`: the
    /// per-unit pocket capacity scaled by the carried
    /// stack count (at least 1 — a ground container still
    /// holds its contents in the per-kind model).
    pub fn container_pool_capacity_ml(&self, reg: &DefRegistry, id: u32) -> u64 {
        let n = self
            .carried
            .iter()
            .find(|&&(s, _)| s == id)
            .map_or(1, |&(_, n)| n.max(1)) as u64;
        self.container_capacity_ml(reg, id) * n
    }

    /// Contents-pool weight capacity (g), same scaling.
    /// 0 = no pocket declares a weight limit (unbounded).
    pub fn container_pool_weight_capacity_g(&self, reg: &DefRegistry, id: u32) -> u64 {
        let n = self
            .carried
            .iter()
            .find(|&&(s, _)| s == id)
            .map_or(1, |&(_, n)| n.max(1)) as u64;
        reg.def_by_id(Kind::Item, id)
            .and_then(|d| d.item.as_ref())
            .map_or(0, |it| it.container_weight_capacity_g())
            * n
    }

    /// Volume (ml) of the contents of container `id`.
    pub fn container_contents_volume_ml(&self, reg: &DefRegistry, id: u32) -> u64 {
        self.container_contents(id)
            .iter()
            .map(|&(cid, n)| {
                reg.def_by_id(Kind::Item, cid)
                    .and_then(|d| d.item.as_ref())
                    .and_then(|it| it.volume_ml)
                    .unwrap_or(0)
                    * n as u64
            })
            .sum()
    }

    /// Weight (g) of the contents of container `id`
    /// (recursive through nested containers, cycle-safe:
    /// the move rules refuse cycles, the depth cap is a
    /// belt-and-braces guard).
    pub fn container_contents_weight_g(&self, reg: &DefRegistry, id: u32) -> u64 {
        fn rec(world: &World, reg: &DefRegistry, id: u32, depth: usize) -> u64 {
            if depth > 8 {
                return 0;
            }
            world
                .container_contents(id)
                .iter()
                .map(|&(cid, n)| {
                    let own = reg
                        .def_by_id(Kind::Item, cid)
                        .and_then(|d| d.item.as_ref())
                        .and_then(|it| it.weight_g)
                        .unwrap_or(0)
                        * n as u64;
                    own + rec(world, reg, cid, depth + 1)
                })
                .sum()
        }
        rec(self, reg, id, 0)
    }

    /// Add `qty` units of `item` to container `id`'s
    /// contents pool (merges by kind). Caller checks fit.
    pub fn container_add(&mut self, id: u32, item: u32, qty: u16) {
        let pool = self.container_contents.entry(id).or_default();
        if let Some(stack) = pool.iter_mut().find(|(s, _)| *s == item) {
            stack.1 = stack.1.saturating_add(qty);
        } else {
            pool.push((item, qty));
        }
    }

    /// Remove up to `qty` units of `item` from container
    /// `id`'s pool; returns how many left.
    pub fn container_remove(&mut self, id: u32, item: u32, qty: u16) -> u16 {
        let Some(pool) = self.container_contents.get_mut(&id) else {
            return 0;
        };
        let Some(i) = pool.iter().position(|(s, _)| *s == item) else {
            return 0;
        };
        let take = qty.min(pool[i].1);
        pool[i].1 -= take;
        if pool[i].1 == 0 {
            pool.remove(i);
        }
        if pool.is_empty() {
            self.container_contents.remove(&id);
        }
        take
    }

    /// Whether container `ancestor`'s contents subtree
    /// already contains kind `item` (cycle check for
    /// putting a container into a container).
    pub fn container_subtree_contains(&self, ancestor: u32, item: u32) -> bool {
        fn rec(world: &World, id: u32, item: u32, depth: usize) -> bool {
            if depth > 8 {
                return false;
            }
            world
                .container_contents(id)
                .iter()
                .any(|&(cid, _)| cid == item || rec(world, cid, item, depth + 1))
        }
        ancestor == item || rec(self, ancestor, item, 0)
    }

    /// Total volume capacity (ml): CONTAINER pockets of
    /// every carried stack (declared model above).
    pub fn volume_capacity_ml(&self, reg: &DefRegistry) -> u64 {
        // Declared hands baseline: CDDA's naked capacity
        // is 0 and pickup wields into the hands
        // (`Character::volume_capacity`, character.cpp);
        // the sim has no hands/wield-on-pickup model, so
        // a bounded 5 L hands allowance stands in for it
        // (without it every container-less scene would
        // refuse all pickup). Declared, not CDDA-exact.
        const HANDS_CAPACITY_ML: u64 = 5_000;
        HANDS_CAPACITY_ML
            + self
                .carried
                .iter()
                .map(|&(id, n)| {
                    self.container_capacity_ml(reg, id) * n as u64
                })
                .sum::<u64>()
    }

    /// Used volume (ml): pocket space in use (declared
    /// model above).
    pub fn volume_used_ml(&self, reg: &DefRegistry) -> u64 {
        let mut used = 0u64;
        for &(id, n) in &self.carried {
            used += self.container_contents_volume_ml(reg, id);
            if self.is_worn(id) || self.wielded_item() == Some(id) {
                continue;
            }
            if self.is_container(reg, id) {
                continue;
            }
            used += reg
                .def_by_id(Kind::Item, id)
                .and_then(|d| d.item.as_ref())
                .and_then(|it| it.volume_ml)
                .unwrap_or(0)
                * n as u64;
        }
        used
    }

    /// Whether adding `add_ml` of pocket volume (and
    /// `extra_capacity_ml` of new container capacity,
    /// e.g. picking up a container itself) stays within
    /// capacity. The volume-refusal predicate shared by
    /// pickup / transfer / advinv moves into inventory.
    pub fn volume_fits(&self, reg: &DefRegistry, add_ml: u64, extra_capacity_ml: u64) -> bool {
        self.volume_used_ml(reg) + add_ml
            <= self.volume_capacity_ml(reg) + extra_capacity_ml
    }

    /// Advinv auto-pickup marker (slice 8): the item has
    /// an exact-name character rule (CDDA has_rule,
    /// advanced_inv.cpp).
    pub fn auto_pickup_enabled(&self, item_name: &str) -> bool {
        self.autopickup.has_exact_character_rule(item_name)
    }

    /// Advinv `p` toggle (TOGGLE_AUTO_PICKUP): create /
    /// remove the exact-name character rule; returns the
    /// new state. One state with the manager.
    pub fn toggle_auto_pickup(&mut self, item_name: &str) -> bool {
        if self.autopickup.has_exact_character_rule(item_name) {
            self.autopickup.remove_exact_character_rule(item_name);
            false
        } else {
            self.autopickup.add_exact_character_rule(item_name);
            true
        }
    }

    /// Carrying capacity in grams (Lane P2), upstream's
    /// formula: `Creature::weight_capacity` base 13 kg for a
    /// medium creature (creature.cpp) +
    /// `Character::weight_capacity`'s Str × 4 kg
    /// (character.cpp, 0.I-1). Str 8 → 45 kg; the capture
    /// session's Str 10 → 53 kg = 116.8 lbs, matching
    /// CDDA's own sidebar line.
    pub fn weight_capacity_g(&self) -> u64 {
        13_000 + (self.player_stats.strength.max(0) as u64) * 4_000
    }

    /// The player's current speed (Lane P2): upstream's
    /// baseline 100, minus two penalties computed from real
    /// sim state — the sim's documented derivation, not a
    /// transcription of `Character::calc_speed` (whose inputs
    /// — worn encumbrance, stamina, pain — the sim does not
    /// model):
    /// - legs: (200 − (L leg + R leg HP)) / 8 → 0..25;
    /// - overweight: carried weight over capacity scales
    ///   50 × the excess ratio, capped at 50.
    /// Floored at 10. At full legs and a light load this is
    /// exactly 100 — the value every pre-P2 constant assumed
    /// — and `spend_move_points` refills the move balance by
    /// this much per elapsed second, so the derivation is
    /// load-bearing, not display-only.
    pub fn player_speed(&self, reg: &DefRegistry) -> i32 {
        let legs = self.player_parts[BP_L_LEG] + self.player_parts[BP_R_LEG];
        let leg_penalty = (2 * PLAYER_PART_MAX_HP - legs) / 8;
        let (w, cap) = (self.carried_weight_g(reg), self.weight_capacity_g());
        let over_penalty = if w > cap && cap > 0 {
            (((w - cap) * 50) / cap).min(50) as i32
        } else {
            0
        };
        (100 - leg_penalty - over_penalty).clamp(10, 100)
    }

    /// Remove a creature and drop its corpse (see
    /// `damage_entity`). No-op for the player / unknown ids.
    pub fn kill_entity(&mut self, reg: &DefRegistry, id: u64) {
        if Some(id) == self.player_id {
            return;
        }
        let Some(pos) = self.entity_pos(id) else {
            return;
        };
        self.entities.retain(|e| e.id != id);
        self.hp.remove(&id);
        // Slice 11: a dead NPC's record goes with it.
        self.npcs.npcs.retain(|n| n.entity_id != id);
        let corpse = reg.id_of(Kind::Item, "corpse");
        if corpse != 0 {
            if let Some((b, i)) = self.tile_at(pos) {
                self.blocks[b].tiles[i].add_item(corpse, 1);
                let o = &self.blocks[b].origin;
                self.mark_dirty((o.x, o.y, o.z));
            }
        }
    }

    /// Record an effect for the current turn's flush.
    pub fn push_effect(&mut self, event: EffectEventT) {
        self.effects.push(event);
    }

    /// Can a creature stand on `pos`? CDDA's own rule,
    /// `map::move_cost_ter_furn` (see rules.rs module docs):
    /// terrain cost 0 blocks, a negative furniture modifier
    /// blocks, else the sum must be > 0. Shared by the
    /// player's step and creature movement — one rule, one
    /// implementation.
    pub fn passable(&self, reg: &DefRegistry, pos: [i32; 3]) -> bool {
        if self.tile_move_cost(reg, pos) == 0 {
            return false;
        }
        // A vehicle part's tile is occupied (S6): upstream a
        // vehicle tile blocks movement unless the part is
        // passable-through (aisle/cockpit); the sim has no
        // per-part passability data, so every part blocks —
        // one rule for player and creatures alike.
        self.vehicle_part_at(pos).is_none()
    }

    /// The tile's raw movement cost in upstream's JSON cost
    /// units (standard floor = 2), under the same rule as
    /// `passable`: terrain `move_cost` 0 blocks, a negative
    /// furniture modifier blocks, else the cost is the sum.
    /// 0 = impassable (including outside the scene and
    /// unknown defs). This is the per-tile value upstream's
    /// `map::move_cost` returns (src/map.cpp:2331-2356,
    /// `move_cost_internal`: terrain cost plus the
    /// furniture contribution, blocked cases returning 0);
    /// the step-cost formula over two tiles lives in
    /// rules.rs (`step_move_points`).
    pub fn tile_move_cost(&self, reg: &DefRegistry, pos: [i32; 3]) -> i32 {
        let Some(terrain) = self.terrain_at(pos) else {
            return 0; // outside the scene
        };
        let Some(def) = reg.def_by_id(Kind::Terrain, terrain) else {
            return 0; // unknown terrain id: blocked, never a panic
        };
        let ter_cost = def.move_cost.unwrap_or(0);
        if ter_cost == 0 {
            return 0;
        }
        let furn_mod = match self.furniture_at(pos) {
            Some(0) | None => 0, // no furniture: null furniture's mod is 0
            Some(furn_id) => reg
                .def_by_id(Kind::Furniture, furn_id)
                .and_then(|d| d.move_cost)
                .unwrap_or(0),
        };
        if furn_mod >= 0 && ter_cost + furn_mod > 0 {
            ter_cost + furn_mod
        } else {
            0
        }
    }

    /// Spend `points` move points on a successful movement
    /// step (movecost time scaling; the model and its
    /// citations are in the rules.rs module docs). The
    /// balance carries across actions; each refill needed
    /// to bring it back above 0 is one elapsed calendar
    /// second, recorded in `turn_seconds` for `flush_turn`
    /// to consume. A step the balance covers outright
    /// still spans the action's own single second (the
    /// sim's 1 Input = 1 turn contract), so the result is
    /// max(refills, 1) — upstream's average timing is
    /// preserved exactly: cost-250 steps from a full
    /// balance take 2 s, then 3 s, alternating.
    pub fn spend_move_points(&mut self, reg: &DefRegistry, points: i32) {
        self.move_balance -= points;
        // Lane P2: the refill per elapsed second is the
        // player's derived speed (`player_speed`) — 100 for
        // the unmodified baseline every pre-P2 test assumed,
        // less with ruined legs or an overweight load.
        let refill = self.player_speed(reg).max(1);
        let mut seconds = 0;
        while self.move_balance <= 0 {
            self.move_balance += refill;
            seconds += 1;
        }
        self.turn_seconds = seconds.max(1);
    }

    /// Set the pending turn's length in seconds (Lane M2:
    /// reading a book and the wait/sleep picker make the
    /// confirming turn last the chosen duration; the next
    /// `flush_turn` consumes it and resets to 1).
    pub fn set_turn_seconds(&mut self, seconds: i32) {
        self.turn_seconds = seconds.max(1);
    }

    /// Apply any weather-script entries scheduled at or before
    /// the current turn. A change marks the environment dirty
    /// (an on-change EnvironmentUpdate is due).
    fn apply_script_due(&mut self) {
        let due: Vec<String> = self
            .weather_script
            .iter()
            .filter(|s| s.turn <= self.game_turn)
            .map(|s| s.weather.clone())
            .collect();
        if due.is_empty() {
            return;
        }
        self.weather_script.retain(|s| s.turn > self.game_turn);
        for name in due {
            if let Some(w) = environment::weather_preset(&name) {
                if w.preset != self.weather.preset {
                    self.weather = w;
                    self.env_dirty = true;
                }
            }
        }
    }

    /// Flush one resolved turn (S2 shape, S3 contents): the
    /// clock advances by the action's span in seconds —
    /// 1 s for almost every action, more when a movement
    /// step's movecost drove the move balance negative
    /// (`spend_move_points`; do_turn order: `calendar::turn
    /// += 1_turns` happens inside the turn) — due
    /// weather-script entries apply, visibility recomputes,
    /// and the diff against the last-sent baseline is
    /// composed into the turn's message flush (plan §2.7: a
    /// flush is a Delta plus optional LightUpdate /
    /// EnvironmentUpdate messages).
    ///
    /// The per-second processing below runs once per elapsed
    /// second, because upstream runs it once per do_turn and
    /// a do_turn IS one second: fields tick once per do_turn
    /// (`m.process_fields()`, src/do_turn.cpp:655), monsters
    /// act once per do_turn (`monmove()`, :666), and the
    /// calendar advances 1 turn (:475). A step that takes
    /// 3 s of game time therefore gives the world 3 field
    /// ticks and 3 creature rounds — the observable
    /// consequence of crossing expensive terrain. At a span
    /// of 1 s (every pre-scaling action) the loop body is
    /// exactly the old single pass.
    ///
    /// If the player is now in a different submap than at the
    /// last Snapshot (a map shift), the flush is instead a fresh
    /// Snapshot with epoch + 1. Seq advances by exactly 1 per
    /// message, in flush order.
    pub fn flush_turn(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        // No Snapshot sent yet: the first flush IS the Snapshot.
        if self.last_blocks.is_empty() {
            self.turn_seconds = 1;
            return vec![MessageT::Snapshot(Box::new(self.snapshot(reg)))];
        }
        let seconds = std::mem::replace(&mut self.turn_seconds, 1);
        for _ in 0..seconds {
            self.game_turn += 1;
            self.note_day_rollover(self.game_turn - 1, self.game_turn);
            self.apply_script_due();
            // S5 turn processing (rules.rs), in the game's own
            // do_turn order of concerns: the world's fields tick
            // first (spread/decay/drift + field damage to whoever
            // stands in them), visibility recomputes over the new
            // field state (fire light is part of the light model),
            // then creatures act (their sight reads the fresh
            // cache). The player's own action already happened in
            // `apply_key`, before this flush.
            // S9 inserts vehicle motion between the field tick
            // and the visibility recompute: upstream moves
            // vehicles inside do_turn before the map/visibility
            // refresh the client sees, and the recompute must
            // observe the post-move player position (a riding
            // player carries their viewpoint with the car).
            self.tick_fields(reg);
            self.tick_vehicles(reg);
            self.recompute_visibility(reg);
            // Slice 10 MONSTER_SPEED: creature ticks run
            // at speed% cadence (100 = exactly one pass,
            // the scene-started behaviour unchanged).
            self.monster_move_credit += self.monster_speed_pct;
            while self.monster_move_credit >= 100 {
                self.monster_move_credit -= 100;
                self.tick_creatures(reg);
            }
            // Slice 8: auto-notes discovery/notes over the
            // fresh visibility, then the safemode
            // hostile-spotted evaluation (rules.rs).
            self.evaluate_autonotes(reg);
            self.evaluate_safemode(reg);
        }
        // Map shift?
        if let (Some(cur), Some(last)) = (
            self.player_pos().map(submap_index),
            self.last_snapshot_player_submap,
        ) {
            if cur != last {
                let snap = self.build_snapshot(reg, self.seq + 1, self.epoch + 1);
                self.record_sent(&snap);
                let mut msgs = vec![MessageT::Snapshot(Box::new(snap))];
                self.drain_effects(&mut msgs);
                return msgs;
            }
        }
        self.compose_flush(reg, true)
    }

    /// Append the turn's pending Effects as one Effects
    /// message (its own seq, after the flush's other
    /// messages — plan §2.7: a flush is a Delta/Snapshot plus
    /// optional companions).
    fn drain_effects(&mut self, msgs: &mut Vec<MessageT>) {
        if self.effects.is_empty() {
            return;
        }
        self.seq += 1;
        let mut fx = EffectsT::default();
        fx.seq = self.seq;
        fx.events = Some(std::mem::take(&mut self.effects));
        msgs.push(MessageT::Effects(Box::new(fx)));
    }

    /// Fast-forward the clock by `seconds` (the T6 mechanism):
    /// step through every environment boundary in the interval
    /// — weather-script entries and the 10-minute time-only
    /// cadence — emitting one standalone EnvironmentUpdate per
    /// boundary (on-change sends reset the cadence clock, as in
    /// the per-turn path), then recompute visibility once at the
    /// end and flush the accumulated light diff. Intermediate
    /// light states are skipped by design: this is a harness
    /// fast-forward, not a per-turn simulation.
    pub fn advance_clock(&mut self, reg: &DefRegistry, seconds: i64) -> Vec<MessageT> {
        let mut msgs = Vec::new();
        if self.last_blocks.is_empty() {
            msgs.push(MessageT::Snapshot(Box::new(self.snapshot(reg))));
        }
        let clock_start = self.game_turn;
        let target = self.game_turn + seconds.max(0);
        loop {
            let next_script = self
                .weather_script
                .iter()
                .map(|s| s.turn)
                .filter(|t| *t > self.game_turn && *t <= target)
                .min();
            let next_cadence = if self.environment {
                let t = self.last_env_turn + environment::ENV_CADENCE_SECONDS;
                (t > self.game_turn && t <= target).then_some(t)
            } else {
                None
            };
            let Some(boundary) = [next_script, next_cadence].into_iter().flatten().min() else {
                break;
            };
            self.game_turn = boundary;
            self.apply_script_due();
            if self.env_due() {
                self.seq += 1;
                let env = self.environment_update(self.seq, self.epoch);
                self.last_env_turn = self.game_turn;
                self.env_dirty = false;
                msgs.push(MessageT::EnvironmentUpdate(Box::new(env)));
            }
        }
        self.game_turn = target;
        self.note_day_rollover(clock_start, target);
        self.apply_script_due();
        self.recompute_visibility(reg);
        msgs.extend(self.compose_flush(reg, false));
        msgs
    }

    /// Change the weather preset now (the sim-server/test
    /// counterpart of a script entry): marks the environment
    /// dirty and flushes the relight + the on-change
    /// EnvironmentUpdate.
    pub fn set_weather(&mut self, reg: &DefRegistry, name: &str) -> Result<Vec<MessageT>, String> {
        let w = environment::weather_preset(name)
            .ok_or_else(|| format!("unknown weather preset '{name}'"))?;
        if w.preset != self.weather.preset {
            self.weather = w;
            self.env_dirty = true;
        }
        self.recompute_visibility(reg);
        Ok(self.compose_flush(reg, false))
    }

    /// The shared diff/compose step: diff every block against
    /// the last-sent baseline (S3 recomputes visibility for the
    /// whole scene each flush, so the diff — not the dirty set —
    /// is authoritative; dawn/dusk relights in untouched submaps
    /// are caught by construction), diff entities by id, and
    /// compose the flush:
    ///
    /// - Any structural tile change (terrain/furniture/trap/
    ///   fields/displayed/items/graffiti/outside) or any entity
    ///   change -> one Delta carrying ALL tile changes (light
    ///   changes fold in as TileChanges).
    /// - Otherwise, light-only tile changes -> one LightUpdate
    ///   per affected submap (full 144-tile arrays) instead of a
    ///   Delta.
    /// - A due EnvironmentUpdate rides the Delta when one is
    ///   emitted; otherwise it is appended standalone.
    /// - `emit_empty_delta` (the per-turn path): a turn with no
    ///   changes at all still yields one empty Delta (the S2
    ///   contract — the client knows the turn happened).
    /// Slice 12: compose a Delta/Light/Env flush without
    /// advancing a turn (debug/editmap mutations).
    pub fn compose_flush_pub(&mut self, reg: &DefRegistry) -> Vec<MessageT> {
        self.compose_flush(reg, false)
    }

    fn compose_flush(&mut self, reg: &DefRegistry, emit_empty_delta: bool) -> Vec<MessageT> {
        let cur_blocks: Vec<SubmapBlockT> = self
            .blocks
            .iter()
            .enumerate()
            .map(|(bi, b)| self.build_block(reg, b, &self.vis[bi]))
            .collect();
        let last_by_origin: HashMap<(i32, i32, i32), &SubmapBlockT> = self
            .last_blocks
            .iter()
            .map(|b| {
                let o = b.origin.as_ref().expect("blocks always carry an origin");
                ((o.x, o.y, o.z), b)
            })
            .collect();

        let mut all_changes: Vec<TileChangeT> = Vec::new();
        let mut any_structural = false;
        let mut light_submaps: Vec<(i32, i32, i32)> = Vec::new();
        for cb in &cur_blocks {
            let o = cb.origin.as_ref().expect("blocks always carry an origin");
            let key = (o.x, o.y, o.z);
            let Some(lb) = last_by_origin.get(&key) else {
                continue;
            };
            let mut submap_light_only = false;
            for i in 0..TILES {
                if let Some((tc, light_only)) = diff_tile(lb, cb, i) {
                    if light_only {
                        submap_light_only = true;
                    } else {
                        any_structural = true;
                    }
                    all_changes.push(tc);
                }
            }
            if submap_light_only {
                light_submaps.push(key);
            }
        }

        // Entity diff (E1): one id->entity map for the baseline
        // and one id set for the current store, built once per
        // flush — the old code did a linear find per entity plus
        // a linear scan per removed id, so the diff was O(N^2)
        // per turn.
        // Diff the WIRE form (entities_wire), not the raw
        // store: the player's overlays derive from live
        // worn/wielded state, so an equipment change is an
        // entity update even though the store never moved.
        // The baseline below takes the same wire form —
        // record_sent already baselines from the Snapshot's
        // (wire-form) entities.
        let cur_entities = self.entities_wire(reg);
        let mut entity_updates: Vec<EntityT> = Vec::new();
        let last_by_id: HashMap<u64, &EntityT> =
            self.last_entities.iter().map(|e| (e.id, e)).collect();
        for e in &cur_entities {
            match last_by_id.get(&e.id) {
                Some(old) if *old == e => {}
                _ => entity_updates.push(e.clone()),
            }
        }
        let cur_ids: HashSet<u64> = cur_entities.iter().map(|e| e.id).collect();
        let entity_removed: Vec<u64> = self
            .last_entities
            .iter()
            .map(|old| old.id)
            .filter(|id| !cur_ids.contains(id))
            .collect();
        let entity_changed = !entity_updates.is_empty() || !entity_removed.is_empty();

        // Vehicles diff exactly like entities (S6): the store
        // is derived to wire form and compared by id against
        // the last-sent baseline; a changed vehicle rides the
        // Delta wholesale (the protocol's update semantics).
        let cur_vehicles = self.vehicles_wire();
        let mut vehicle_updates: Vec<VehicleT> = Vec::new();
        let last_veh_by_id: HashMap<u64, &VehicleT> =
            self.last_vehicles.iter().map(|v| (v.id, v)).collect();
        for v in &cur_vehicles {
            match last_veh_by_id.get(&v.id) {
                Some(old) if *old == v => {}
                _ => vehicle_updates.push(v.clone()),
            }
        }
        let cur_veh_ids: HashSet<u64> = cur_vehicles.iter().map(|v| v.id).collect();
        let vehicle_removed: Vec<u64> = self
            .last_vehicles
            .iter()
            .map(|old| old.id)
            .filter(|id| !cur_veh_ids.contains(id))
            .collect();
        let vehicle_changed = !vehicle_updates.is_empty() || !vehicle_removed.is_empty();

        let cur_emitters = self.emitters_wire(reg);
        let emitters_changed = cur_emitters != self.last_emitters;

        self.dirty.clear();
        self.last_blocks = cur_blocks;
        self.last_entities = cur_entities;
        self.last_vehicles = cur_vehicles;
        self.last_emitters = cur_emitters.clone();

        let env_due = self.env_due();
        let mut msgs: Vec<MessageT> = Vec::new();
        if any_structural
            || entity_changed
            || vehicle_changed
            || emitters_changed
            || (all_changes.is_empty() && emit_empty_delta)
        {
            self.seq += 1;
            let mut delta = DeltaT::default();
            delta.seq = self.seq;
            delta.epoch = self.epoch;
            delta.tile_changes = Some(all_changes);
            delta.entity_updates = Some(entity_updates);
            delta.entity_removed = Some(entity_removed);
            delta.vehicle_updates = Some(vehicle_updates);
            delta.vehicle_removed = Some(vehicle_removed);
            if emitters_changed {
                delta.emitters = Some(cur_emitters);
                delta.emitters_set = true;
            }
            if env_due {
                delta.environment = Some(Box::new(self.environment_update(self.seq, self.epoch)));
                self.last_env_turn = self.game_turn;
                self.env_dirty = false;
            }
            msgs.push(MessageT::Delta(Box::new(delta)));
        } else if !all_changes.is_empty() {
            // Light-only flush: one LightUpdate per affected
            // submap, full arrays from the current blocks.
            for key in &light_submaps {
                let cb = self
                    .last_blocks
                    .iter()
                    .find(|b| {
                        let o = b.origin.as_ref().expect("origin");
                        (o.x, o.y, o.z) == *key
                    })
                    .expect("light submap is in the baseline");
                self.seq += 1;
                let mut lu = LightUpdateT::default();
                lu.seq = self.seq;
                lu.epoch = self.epoch;
                lu.origin = cb.origin.clone();
                lu.lit = cb.lit.clone();
                lu.seen = cb.seen.clone();
                lu.light_frac = cb.light_frac.clone();
                lu.light_tint = cb.light_tint.clone();
                msgs.push(MessageT::LightUpdate(Box::new(lu)));
            }
            if env_due {
                self.seq += 1;
                let env = self.environment_update(self.seq, self.epoch);
                self.last_env_turn = self.game_turn;
                self.env_dirty = false;
                msgs.push(MessageT::EnvironmentUpdate(Box::new(env)));
            }
        } else if env_due {
            self.seq += 1;
            let env = self.environment_update(self.seq, self.epoch);
            self.last_env_turn = self.game_turn;
            self.env_dirty = false;
            msgs.push(MessageT::EnvironmentUpdate(Box::new(env)));
        }
        self.drain_effects(&mut msgs);
        msgs
    }

    // -----------------------------------------------------
    // Classic-menus slice 12: debug / editmap world data
    // + bounded mutations. Execution dispatch lives in
    // rules.rs (execute_debug_action et al).
    // -----------------------------------------------------

    /// True when tile memory holds `pos` (seen before or
    /// revealed) — the reveal gate's observable.
    pub fn tile_remembered(&self, pos: [i32; 3]) -> bool {
        self.memory.contains_key(&pos) || self.visible.contains(&pos)
    }

    /// CDDA `map_reveal(full)` bounded to the scene:
    /// every scene tile enters tile memory at its current
    /// terrain/furniture, and every overmap cell
    /// overlapping the scene is marked explored. Margin
    /// cells outside the scene stay unexplored (no
    /// worldgen to reveal — declared).
    pub fn debug_reveal_map(&mut self) {
        for b in &self.blocks {
            for (i, t) in b.tiles.iter().enumerate() {
                let pos = [
                    b.origin.x + (i % SUBMAP) as i32,
                    b.origin.y + (i / SUBMAP) as i32,
                    b.origin.z,
                ];
                self.memory.insert(pos, (t.terrain, t.furniture));
                self.overmap
                    .explored_override
                    .insert(crate::overmap::omt_of(pos), true);
            }
        }
    }

    /// CDDA `normalize_body` bounded to sim state: parts
    /// to max, effects cleared, focus 100, hunger/thirst/
    /// pain/weariness/rest 0, stamina full. Morale/
    /// vitamins/radiation/kcal deep state does not exist
    /// in the sim (declared in debug.rs).
    pub fn debug_normalize_body(&mut self, reg: &DefRegistry) {
        self.player_parts = [100; 6];
        self.player_effects.clear();
        self.player_vitals.focus = 100;
        self.player_vitals.hunger = 0;
        self.player_vitals.thirst = 0;
        self.player_vitals.pain = 0;
        self.player_vitals.weariness = 0;
        self.player_vitals.rest = 0;
        self.player_vitals.stamina_percent = 100;
        self.refresh_player_aggregate(reg);
    }

    /// Set the trap at `pos` (0 = none), dirty-marked —
    /// the set_terrain/set_furniture shape.
    pub fn set_trap(&mut self, pos: [i32; 3], trap: u32) -> bool {
        let Some((b, i)) = self.tile_at(pos) else { return false };
        self.blocks[b].tiles[i].trap = trap;
        let o = &self.blocks[b].origin;
        self.mark_dirty((o.x, o.y, o.z));
        true
    }

    /// Set a field's intensity at `pos` (0 removes it),
    /// dirty-marked. Intensity is bounded 0..=3 (the
    /// sim's field model).
    pub fn set_field(&mut self, pos: [i32; 3], field: u32, intensity: u8) -> bool {
        let Some((b, i)) = self.tile_at(pos) else { return false };
        let tile = &mut self.blocks[b].tiles[i];
        if intensity == 0 {
            if let Some(at) = tile.fields.iter().position(|(f, _)| *f == field) {
                tile.fields.remove(at);
                if at < tile.field_meta.len() {
                    tile.field_meta.remove(at);
                }
            }
        } else if let Some(entry) = tile.fields.iter_mut().find(|(f, _)| *f == field) {
            entry.1 = intensity.min(3);
        } else {
            tile.fields.push((field, intensity.min(3)));
            tile.field_meta.push((0, -1));
        }
        let o = &self.blocks[b].origin;
        self.mark_dirty((o.x, o.y, o.z));
        true
    }

    /// Spawn a bounded NPC (slice-11 record) at `pos`:
    /// type_def 0 + character sprite, neutral opinion,
    /// free_merchants faction (declared defaults; CDDA
    /// generates a full character). Returns entity id.
    pub fn spawn_npc_debug(&mut self, name: &str, pos: [i32; 3]) -> Option<u64> {
        if self.tile_at(pos).is_none() {
            return None;
        }
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        let mut e = EntityT::default();
        e.id = id;
        e.type_def = 0;
        e.sprite_id = Some("player_male".to_string());
        e.pos = Some(v3(pos[0], pos[1], pos[2]));
        e.facing = Facing::NONE;
        e.hp_frac = 255;
        self.entities.push(e);
        self.hp.insert(id, PLAYER_MAX_HP);
        self.npcs.npcs.push(crate::npc::Npc {
            entity_id: id,
            name: name.to_string(),
            faction: "free_merchants".to_string(),
            original_faction: "free_merchants".to_string(),
            opinion: crate::npc::NpcOpinion::default(),
            bravery: 0,
            altruism: 0,
            aggression: 0,
            intelligence: 8,
            perception: 8,
            speech: 8,
            attitude: crate::npc::NpcAttitude::Null,
            items: Vec::new(),
            mission_offer: None,
            assigned_mission: None,
            asked_to_follow_until: 0,
            home_pos: pos,
        });
        Some(id)
    }

    /// Nearest passable unoccupied tile beside the player
    /// (wishmonster / spawn NPC placement, bounded search
    /// radius 2; CDDA places at a chosen/nearby tile).
    pub fn debug_spawn_tile(&self, reg: &DefRegistry) -> Option<[i32; 3]> {
        let p = self.player_pos()?;
        for r in 1..=2i32 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dy.abs() != r {
                        continue;
                    }
                    let pos = [p[0] + dx, p[1] + dy, p[2]];
                    if self.passable(reg, pos) && self.entity_at(pos).is_none() {
                        return Some(pos);
                    }
                }
            }
        }
        None
    }

    /// The published editmap surface (editmap.rs docs):
    /// every scene tile at the cursor z within the
    /// publish window, with sprite ids + glyph fallback.
    pub fn editmap_view(&self, reg: &DefRegistry) -> crate::editmap::EditmapView {
        let edit = self.ui.edit_state();
        let cursor = edit.cursor;
        let targets = crate::editmap::target_cells(edit.shape, edit.origin, cursor);
        let player = self.player_pos();
        let mut cells = Vec::new();
        for b in &self.blocks {
            if b.origin.z != cursor[2] {
                continue;
            }
            for (i, t) in b.tiles.iter().enumerate() {
                let pos = [
                    b.origin.x + (i % SUBMAP) as i32,
                    b.origin.y + (i / SUBMAP) as i32,
                    cursor[2],
                ];
                if (pos[0] - cursor[0]).abs() > 32 || (pos[1] - cursor[1]).abs() > 24 {
                    continue;
                }
                let terrain_id = reg.string_of(Kind::Terrain, t.terrain).unwrap_or("").to_string();
                let furniture_id = if t.furniture == 0 {
                    String::new()
                } else {
                    reg.string_of(Kind::Furniture, t.furniture).unwrap_or("").to_string()
                };
                let trap_id = if t.trap == 0 {
                    String::new()
                } else {
                    reg.string_of(Kind::Trap, t.trap).unwrap_or("").to_string()
                };
                let field_ids: Vec<String> = t
                    .fields
                    .iter()
                    .filter_map(|(f, _)| reg.string_of(Kind::Field, *f).map(str::to_string))
                    .collect();
                let item_ids: Vec<String> = t
                    .items
                    .iter()
                    .filter_map(|(id, _)| reg.string_of(Kind::Item, *id).map(str::to_string))
                    .collect();
                let creature = self
                    .entities
                    .iter()
                    .find(|e| {
                        Some(e.id) != self.player_id
                            && e.pos.as_ref().is_some_and(|q| q.x == pos[0] && q.y == pos[1] && q.z == pos[2])
                    });
                let creature_id = creature
                    .and_then(|e| e.sprite_id.clone())
                    .unwrap_or_default();
                let (sprite_id, sprite_fallback) = if !creature_id.is_empty() {
                    (creature_id.clone(), None)
                } else if !furniture_id.is_empty() {
                    (
                        furniture_id.clone(),
                        reg.def_by_string(Kind::Furniture, &furniture_id)
                            .and_then(|d| d.looks_like.clone()),
                    )
                } else {
                    (
                        terrain_id.clone(),
                        reg.def_by_string(Kind::Terrain, &terrain_id)
                            .and_then(|d| d.looks_like.clone()),
                    )
                };
                let color = reg
                    .def_by_string(Kind::Terrain, &terrain_id)
                    .and_then(|d| d.color.as_deref())
                    .map(crate::ui::cdda_color)
                    .unwrap_or(crate::ui::COL_FG);
                cells.push(crate::editmap::EditmapCellView {
                    pos,
                    glyph: crate::editmap::glyph_for(&terrain_id, &furniture_id),
                    terrain_id,
                    furniture_id,
                    trap_id,
                    field_ids,
                    item_ids,
                    creature_id,
                    sprite_id,
                    sprite_fallback,
                    color,
                    in_target: targets.contains(&pos),
                    is_cursor: pos == cursor,
                    is_player: player == Some(pos),
                    remembered: self.tile_remembered(pos),
                    radiation: self.radiation.get(&pos).copied().unwrap_or(0),
                });
            }
        }
        crate::editmap::EditmapView {
            cells,
            cursor,
            origin: edit.origin,
            shape: edit.shape,
            show_all: edit.show_all,
            target_cells: targets,
        }
    }

    /// Picker rows for a debug purpose, from real state
    /// (def registry order preserved: kind by kind,
    /// string-id sorted within kind).
    pub fn debug_pick_rows(
        &self,
        reg: &DefRegistry,
        purpose: &crate::debug::PickPurpose,
    ) -> Vec<crate::debug::PickRow> {
        use crate::debug::{PickPurpose as P, PickRow};
        let def_rows = |kind: Kind, none_row: bool| -> Vec<PickRow> {
            let mut rows = Vec::new();
            if none_row {
                rows.push(PickRow::new("(none)", "remove", ""));
            }
            for d in reg.defs().iter().filter(|d| d.kind == kind as i64) {
                if d.string_id.is_empty() {
                    continue;
                }
                let label = if d.name.is_empty() { d.string_id.clone() } else { d.name.clone() };
                rows.push(PickRow::new(label, d.string_id.clone(), d.string_id.clone()));
            }
            rows
        };
        match purpose {
            P::WishItem | P::EditAddItem => def_rows(Kind::Item, false),
            P::SpawnMonster | P::EditSpawnMonster => def_rows(Kind::Monster, false),
            P::EditTerrain => def_rows(Kind::Terrain, false),
            P::EditFurniture => def_rows(Kind::Furniture, true),
            P::EditTrap => def_rows(Kind::Trap, true),
            P::EditField => {
                let cursor = self.ui.edit_state().cursor;
                let mut rows = vec![PickRow::new("-clear-", "remove all fields", "")];
                for d in reg.defs().iter().filter(|d| d.kind == Kind::Field as i64) {
                    if d.string_id.is_empty() {
                        continue;
                    }
                    let cur = self
                        .tile_at(cursor)
                        .and_then(|(b, i)| {
                            self.blocks[b].tiles[i]
                                .fields
                                .iter()
                                .find(|(f, _)| *f == d.id)
                                .map(|(_, n)| *n)
                        })
                        .unwrap_or(0);
                    let label = if d.name.is_empty() { d.string_id.clone() } else { d.name.clone() };
                    rows.push(PickRow::new(
                        label,
                        format!("{} intensity {cur}", d.string_id),
                        d.string_id.clone(),
                    ));
                }
                rows
            }
            P::EditFieldIntensity(_) => (0..=3)
                .map(|n| {
                    PickRow::new(
                        if n == 0 { "-clear-".to_string() } else { format!("{n}: intensity {n}") },
                        "",
                        n.to_string(),
                    )
                })
                .collect(),
            P::EditItems => {
                let cursor = self.ui.edit_state().cursor;
                let mut rows: Vec<PickRow> = self
                    .tile_stacks(cursor)
                    .iter()
                    .map(|(id, n)| {
                        PickRow::new(
                            format!("{} x{n}", Self::item_display_name(reg, *id)),
                            reg.string_of(Kind::Item, *id).unwrap_or(""),
                            format!("remove:{}", reg.string_of(Kind::Item, *id).unwrap_or("")),
                        )
                    })
                    .collect();
                rows.push(PickRow::new("Add item", "place one unit", "add").hotkey('a'));
                rows
            }
            P::EditCreature(id) => {
                let name = self
                    .npcs
                    .get(*id)
                    .map(|n| n.name.clone())
                    .unwrap_or_else(|| {
                        self.entities
                            .iter()
                            .find(|e| e.id == *id)
                            .and_then(|e| e.sprite_id.clone())
                            .unwrap_or_else(|| "creature".to_string())
                    });
                vec![
                    PickRow::new(format!("Set hit points ({name})"), format!("hp {}", self.current_hp(*id)), "hp").hotkey('h'),
                    PickRow::new(format!("Kill ({name})"), "die + corpse", "kill").hotkey('k'),
                ]
            }
            P::Skill => reg
                .skills()
                .iter()
                .filter(|s| s.display_category.as_deref() != Some("none"))
                .map(|s| {
                    PickRow::new(
                        s.name.clone(),
                        format!("{} level {}", s.id, self.player_skill(&s.id)),
                        s.id.clone(),
                    )
                })
                .collect(),
            P::SkillLevel(_) => (0..=20)
                .map(|n| PickRow::new(format!("Level {n}"), "", n.to_string()))
                .collect(),
            P::Trait => reg
                .mutations()
                .iter()
                .map(|m| {
                    let have = self.player_traits.iter().any(|t| t.id == m.id);
                    PickRow::new(
                        m.name.clone(),
                        format!("{}{}", m.id, if have { " (have it; Enter removes)" } else { "" }),
                        m.id.clone(),
                    )
                })
                .collect(),
            P::Bionic => reg
                .bionics()
                .iter()
                .map(|b| {
                    let have = self.player_bionics.iter().any(|x| x.id == b.id);
                    PickRow::new(
                        b.name.clone(),
                        format!("{}{}", b.id, if have { " (installed)" } else { "" }),
                        b.id.clone(),
                    )
                })
                .collect(),
            P::Weather => ["clear", "sunny", "cloudy", "rain", "storm", "lightning"]
                .iter()
                .map(|w| {
                    PickRow::new(
                        *w,
                        if self.weather.preset == *w { "current" } else { "" },
                        *w,
                    )
                })
                .collect(),
            P::TimeAdvance => [
                ("+1 minute", 60),
                ("+10 minutes", 600),
                ("+1 hour", 3600),
                ("+6 hours", 21600),
                ("+12 hours", 43200),
                ("+1 day", 86400),
            ]
            .iter()
            .map(|(label, secs)| PickRow::new(*label, format!("{secs}s"), secs.to_string()))
            .collect(),
            P::Direction => [
                ('y', "Northwest", "-1,-1"),
                ('k', "North", "0,-1"),
                ('u', "Northeast", "1,-1"),
                ('h', "West", "-1,0"),
                ('l', "East", "1,0"),
                ('b', "Southwest", "-1,1"),
                ('j', "South", "0,1"),
                ('n', "Southeast", "1,1"),
            ]
            .iter()
            .map(|(key, label, id)| PickRow::new(*label, "", *id).hotkey(*key))
            .collect(),
            P::EditWho => {
                let mut rows = vec![PickRow::new("You", self.player_name.clone(), "you")];
                for npc in &self.npcs.npcs {
                    rows.push(PickRow::new(
                        npc.name.clone(),
                        format!("NPC, {}", self.factions.display_name(&npc.faction)),
                        npc.entity_id.to_string(),
                    ));
                }
                rows
            }
            P::EditPlayerMenu(who) => self.edit_player_rows(reg, *who),
            P::StatPick => [
                ("Maximum strength", self.player_stats.strength),
                ("Maximum dexterity", self.player_stats.dexterity),
                ("Maximum intelligence", self.player_stats.intelligence),
                ("Maximum perception", self.player_stats.perception),
            ]
            .iter()
            .enumerate()
            .map(|(i, (label, cur))| {
                PickRow::new(*label, format!("currently {cur}"), i.to_string())
            })
            .collect(),
            P::HpPartPick => {
                let mut rows = vec![PickRow::new("All", "every body part", "all")];
                for (i, name) in ["Head", "Torso", "Left arm", "Right arm", "Left leg", "Right leg"]
                    .iter()
                    .enumerate()
                {
                    rows.push(PickRow::new(
                        *name,
                        format!("hp {}", self.player_parts[i]),
                        i.to_string(),
                    ));
                }
                rows
            }
            P::DamagePartPick => ["Head", "Torso", "Left arm", "Right arm", "Left leg", "Right leg"]
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    PickRow::new(*name, format!("hp {}", self.player_parts[i]), i.to_string())
                })
                .collect(),
            P::BleedPartPick => [
                ('q', "Torso", 1),
                ('w', "Head", 0),
                ('a', "Left arm", 2),
                ('s', "Right arm", 3),
                ('z', "Left leg", 4),
                ('x', "Right leg", 5),
            ]
            .iter()
            .map(|(key, label, i)| PickRow::new(*label, "", i.to_string()).hotkey(*key))
            .collect(),
            P::MonsterPick => self
                .entities
                .iter()
                .filter(|e| Some(e.id) != self.player_id && !self.npcs.is_npc(e.id))
                .map(|e| {
                    let name = e.sprite_id.clone().unwrap_or_else(|| "monster".to_string());
                    let pos = e.pos.as_ref().map(|p| format!("({}, {}, {})", p.x, p.y, p.z)).unwrap_or_default();
                    PickRow::new(name, format!("{pos} hp {}", self.current_hp(e.id)), e.id.to_string())
                })
                .collect(),
            P::MonsterMenu(id) => vec![
                PickRow::new("Set hit points", format!("hp {}", self.current_hp(*id)), "hp").hotkey('h'),
                PickRow::new("Set morale", "", "morale").hotkey('o')
                    .disabled("unavailable: no monster morale state in the sim"),
                PickRow::new("Set aggression", "", "aggression").hotkey('a')
                    .disabled("unavailable: no monster aggression state in the sim"),
                PickRow::new("Add an effect", "", "effect").hotkey('E')
                    .disabled("unavailable: no monster effect state in the sim"),
                PickRow::new("Modify ammo", "", "ammo").hotkey('A')
                    .disabled("unavailable: no monster ammo state in the sim"),
                PickRow::new("Teleport", "to a tile beside you", "teleport").hotkey('e'),
                PickRow::new("Set wander destination", "", "wander_dest").hotkey('W')
                    .disabled("unavailable: no wander-destination state in the sim"),
                PickRow::new("Set wander desire", "", "wander_desire").hotkey('w')
                    .disabled("unavailable: no wander-desire state in the sim"),
                PickRow::new("Kill", "die + corpse", "kill").hotkey('k'),
            ],
            P::FactionPick => self
                .factions
                .factions
                .iter()
                .map(|f| {
                    PickRow::new(
                        f.name.clone(),
                        format!("{} likes_u {}", f.id, f.likes_u),
                        f.id.clone(),
                    )
                })
                .collect(),
            P::VehiclePick => self
                .vehicles
                .iter()
                .map(|v| {
                    PickRow::new(
                        v.name.clone(),
                        format!("{} parts at ({}, {}, {})", v.parts.len(), v.origin[0], v.origin[1], v.origin[2]),
                        v.id.to_string(),
                    )
                })
                .collect(),
            P::ShapePick => [
                ('r', "Rectangle", "rect"),
                ('f', "Filled Rectangle", "rect_filled"),
                ('l', "Line", "line"),
                ('c', "Filled Circle", "circle"),
                ('p', "Point", "point"),
            ]
            .iter()
            .map(|(key, label, id)| PickRow::new(*label, "", *id).hotkey(*key))
            .collect(),
        }
    }

    /// CDDA `character_edit_menu` rows (bounded): real
    /// entries execute, the rest name their reason. For
    /// an NPC target only HP/teleport/kill-shaped state
    /// exists; player-only rows disable with reasons.
    fn edit_player_rows(
        &self,
        _reg: &DefRegistry,
        who: Option<u64>,
    ) -> Vec<crate::debug::PickRow> {
        use crate::debug::PickRow;
        let player = who.is_none();
        let only_player = "unavailable: bounded NPC record has no such state in the sim";
        let row = |label: &str, key: char, id: &str, ok: bool, reason: &str| {
            let r = PickRow::new(label, "", id).hotkey(key);
            if ok { r } else { r.disabled(reason) }
        };
        vec![
            row("Edit description - name, age, height or blood type", 'D', "description", false, "unavailable: no age/height/blood-type state in the sim"),
            row("Edit skills", 's', "skills", player, only_player),
            row("Edit theoretical skill knowledge", 'T', "theory", false, "unavailable: no theoretical-knowledge state in the sim"),
            row("Edit proficiencies", 'P', "proficiencies", false, "unavailable: proficiencies are display state in the sim"),
            row("Edit stats", 't', "stats", player, only_player),
            row("Edit spells", 'l', "spells", false, "unavailable: no spell state in the sim"),
            row("Grant items", 'i', "grant", player, only_player),
            row("Delete (all) items", 'd', "delete_items", player, only_player),
            row("Set radiation", 'r', "radiation", false, "unavailable: no player radiation state in the sim"),
            row("Set hit points", 'h', "hp", true, ""),
            row("Set stamina", 'S', "stamina", player, only_player),
            row("Set morale", 'o', "morale", false, "unavailable: no morale state in the sim"),
            row("Cause pain", 'p', "pain", player, only_player),
            row("Set health", 'a', "health", false, "unavailable: no health (immune) state in the sim"),
            row("Set needs", 'n', "needs", player, only_player),
            row("Normalize body stats", 'N', "normalize", player, only_player),
            row("Mutate", 'u', "mutate", player, only_player),
            row("Edit [b]ionics", 'b', "bionics", player, only_player),
            row("Teleport", 'e', "teleport", true, ""),
            row("Add an effect", 'E', "effect", player, only_player),
            row("Print temperature", 'U', "temperature", false, "unavailable: no temperature model in the sim"),
            row("Cause asthma attack", 'k', "asthma", false, "unavailable: no asthma model in the sim"),
            row("Edit missions (WARNING: Unstable!)", 'M', "missions", false, "unavailable: mission editing is not modelled in the sim"),
            row("Print vars to file", 'V', "vars_file", false, "unavailable: no vars model / file export in the sim"),
            row("Edit vars", 'v', "vars", false, "unavailable: no vars model in the sim"),
        ]
    }

    fn build_block(&self, reg: &DefRegistry, b: &BlockState, vis: &BlockVis) -> SubmapBlockT {
        let mut terrain = Vec::with_capacity(TILES);
        let mut furniture = Vec::with_capacity(TILES);
        let mut trap = Vec::with_capacity(TILES);
        let mut fields: Vec<FieldOnTileT> = Vec::new();
        let mut field_index = vec![-1i32; TILES];
        let mut displayed = vec![
            DisplayedFieldT {
                field_type: 0,
                intensity: 0
            };
            TILES
        ];
        let mut top_item = Vec::with_capacity(TILES);
        let mut item_count = Vec::with_capacity(TILES);
        let mut item_stacks: Vec<proto::ItemStackOnTileT> = Vec::new();
        let mut graffiti = Vec::with_capacity(TILES);
        for (i, t) in b.tiles.iter().enumerate() {
            terrain.push(t.terrain);
            furniture.push(t.furniture);
            trap.push(t.trap);
            // Parity P3 (D4=A): the top_item/item_count pair
            // stays populated as the pile's uppermost stack;
            // the full stack list rides the additive
            // `item_stacks` field.
            let (top, top_n) = t.top_stack().unwrap_or((0, 0));
            top_item.push(top);
            item_count.push(top_n);
            for &(id, n) in &t.items {
                let mut s = proto::ItemStackOnTileT::default();
                s.tile_index = i as u16;
                s.item = id;
                s.count = n;
                item_stacks.push(s);
            }
            graffiti.push(t.graffiti);
            if !t.fields.is_empty() {
                field_index[i] = fields.len() as i32;
                for &(type_, intensity) in &t.fields {
                    let mut f = FieldOnTileT::default();
                    f.tile_index = i as u16;
                    f.type_ = type_;
                    f.intensity = intensity;
                    fields.push(f);
                }
                let (dt, di) = displayed_field(reg, &t.fields);
                displayed[i] = DisplayedFieldT {
                    field_type: dt,
                    intensity: di,
                };
            }
        }
        let mut block = SubmapBlockT::default();
        block.origin = Some(b.origin.clone());
        block.terrain = Some(terrain);
        block.furniture = Some(furniture);
        block.trap = Some(trap);
        block.fields = Some(fields);
        block.field_index = Some(field_index);
        block.displayed_field = Some(displayed);
        block.top_item = Some(top_item);
        block.item_count = Some(item_count);
        block.item_stacks = Some(item_stacks);
        // S3: the computed visibility cache (crate::visibility).
        block.lit = Some(vis.lit.clone());
        block.seen = Some(vis.seen.clone());
        block.has_graffiti = Some(graffiti);
        block.outside = Some(vis.outside.clone());
        block.light_frac = Some(vis.frac.clone());
        block.light_tint = Some(vis.tint.clone());
        block
    }
}

/// Submap index of a tile pos: (x/12, y/12, z), euclidean so
/// negative coordinates index correctly.
pub fn submap_index(pos: [i32; 3]) -> (i32, i32, i32) {
    (
        pos[0].div_euclid(SUBMAP as i32),
        pos[1].div_euclid(SUBMAP as i32),
        pos[2],
    )
}

/// Absolute origin of the submap containing a tile pos.
pub fn submap_origin(pos: [i32; 3]) -> (i32, i32, i32) {
    let s = SUBMAP as i32;
    (pos[0].div_euclid(s) * s, pos[1].div_euclid(s) * s, pos[2])
}

/// One tile's full wire state, extracted from a `SubmapBlockT` —
/// the unit the Delta diff compares. Missing arrays read as
/// their zero values (our own blocks always carry every array;
/// `outside` is the exception, absent unless the scene emits it).
#[derive(Debug, Clone, PartialEq)]
struct TileView {
    terrain: u32,
    furniture: u32,
    trap: u32,
    fields: Vec<(u32, u8)>,
    displayed: (u32, u8),
    top_item: u32,
    item_count: u16,
    /// The tile's full item stack list (Parity P3, D4=A),
    /// reconstructed from the block's `item_stacks`; for old
    /// data without that field it falls back to the
    /// top_item/item_count pair as a one-stack list.
    items: Vec<(u32, u16)>,
    lit: LitLevel,
    seen: u8,
    graffiti: bool,
    outside: bool,
    frac: u8,
    tint: [u8; 3],
}

impl TileView {
    /// True when two views differ ONLY in the light channels
    /// (lit/seen/frac/tint) — the LightUpdate folding test.
    fn light_only_differs(&self, other: &TileView) -> bool {
        self.terrain == other.terrain
            && self.furniture == other.furniture
            && self.trap == other.trap
            && self.fields == other.fields
            && self.displayed == other.displayed
            && self.top_item == other.top_item
            && self.item_count == other.item_count
            && self.items == other.items
            && self.graffiti == other.graffiti
            && self.outside == other.outside
    }
}

fn tile_view(b: &SubmapBlockT, i: usize) -> TileView {
    fn at<T: Copy>(arr: &Option<Vec<T>>, i: usize, zero: T) -> T {
        arr.as_ref().and_then(|v| v.get(i)).copied().unwrap_or(zero)
    }
    let fields: Vec<(u32, u8)> = b
        .fields
        .as_ref()
        .map(|fs| {
            fs.iter()
                .filter(|f| f.tile_index as usize == i)
                .map(|f| (f.type_, f.intensity))
                .collect()
        })
        .unwrap_or_default();
    let displayed = b
        .displayed_field
        .as_ref()
        .and_then(|v| v.get(i))
        .map(|d| (d.field_type, d.intensity))
        .unwrap_or((0, 0));
    let tint = b
        .light_tint
        .as_ref()
        .and_then(|t| {
            let j = i * 3;
            Some([*t.get(j)?, *t.get(j + 1)?, *t.get(j + 2)?])
        })
        .unwrap_or([255, 255, 255]);
    let top_item = at(&b.top_item, i, 0);
    let item_count = at(&b.item_count, i, 0);
    let items: Vec<(u32, u16)> = match &b.item_stacks {
        Some(stacks) => stacks
            .iter()
            .filter(|s| s.tile_index as usize == i)
            .map(|s| (s.item, s.count))
            .collect(),
        None if top_item != 0 => vec![(top_item, item_count)],
        None => Vec::new(),
    };
    TileView {
        terrain: at(&b.terrain, i, 0),
        furniture: at(&b.furniture, i, 0),
        trap: at(&b.trap, i, 0),
        fields,
        displayed,
        top_item,
        item_count,
        items,
        lit: at(&b.lit, i, LitLevel::DARK),
        seen: at(&b.seen, i, 0),
        graffiti: at(&b.has_graffiti, i, false),
        outside: at(&b.outside, i, false),
        frac: at(&b.light_frac, i, 0),
        tint,
    }
}

/// Diff one tile between the last-sent block and the current
/// block; `Some((TileChange, light_only))` with the CURRENT
/// state if anything differs — `light_only` marks diffs the
/// LightUpdate folding may carry (lit/seen/frac/tint only).
fn diff_tile(last: &SubmapBlockT, cur: &SubmapBlockT, i: usize) -> Option<(TileChangeT, bool)> {
    let (lv, cv) = (tile_view(last, i), tile_view(cur, i));
    if lv == cv {
        return None;
    }
    let light_only = lv.light_only_differs(&cv);
    let o = cur.origin.as_ref().expect("blocks always carry an origin");
    let mut tc = TileChangeT::default();
    tc.pos = Some(v3(
        o.x + (i % SUBMAP) as i32,
        o.y + (i / SUBMAP) as i32,
        o.z,
    ));
    tc.terrain = cv.terrain;
    tc.furniture = cv.furniture;
    tc.trap = cv.trap;
    tc.fields = if cv.fields.is_empty() {
        None
    } else {
        Some(
            cv.fields
                .iter()
                .map(|&(type_, intensity)| {
                    let mut f = FieldOnTileT::default();
                    f.tile_index = i as u16;
                    f.type_ = type_;
                    f.intensity = intensity;
                    f
                })
                .collect(),
        )
    };
    tc.top_item = cv.top_item;
    tc.item_count = cv.item_count;
    // Parity P3 (D4=A): the change carries the tile's FULL
    // stack list after the change (present-but-empty = the
    // pile is gone), mirroring how `fields` replaces.
    tc.items = Some(
        cv.items
            .iter()
            .map(|&(item, count)| {
                let mut s = proto::ItemStackT::default();
                s.item = item;
                s.count = count;
                s
            })
            .collect(),
    );
    tc.lit = cv.lit;
    tc.seen = cv.seen;
    tc.has_graffiti = cv.graffiti;
    tc.displayed_field = Some(DisplayedFieldT {
        field_type: cv.displayed.0,
        intensity: cv.displayed.1,
    });
    tc.outside = cv.outside;
    tc.light_frac = cv.frac;
    tc.light_tint_r = cv.tint[0];
    tc.light_tint_g = cv.tint[1];
    tc.light_tint_b = cv.tint[2];
    Some((tc, light_only))
}

/// The displayed-field rule (§3.2, as in the sample house): fire
/// is displayed over other fields; otherwise the highest
/// intensity; ties keep the first entry. (0, 0) = none.
fn displayed_field(reg: &DefRegistry, fields: &[(u32, u8)]) -> (u32, u8) {
    let fire_id = reg.id_of(Kind::Field, "fd_fire");
    let mut best: Option<(u32, u8)> = None;
    for &(type_, intensity) in fields {
        best = match best {
            None => Some((type_, intensity)),
            Some((bt, bi)) => {
                let cur_is_fire = type_ == fire_id && fire_id != 0;
                let best_is_fire = bt == fire_id && fire_id != 0;
                if (cur_is_fire && !best_is_fire) || (cur_is_fire == best_is_fire && intensity > bi)
                {
                    Some((type_, intensity))
                } else {
                    best
                }
            }
        };
    }
    best.unwrap_or((0, 0))
}
